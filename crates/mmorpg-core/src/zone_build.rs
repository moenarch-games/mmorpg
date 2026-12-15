//! A zone built a part at a time (#1919). Building Greyhaven's zone took 260–630 ms in one
//! browser task; a host that must not block (the browser's page) builds it in parts instead:
//! the authored colliders a slice per [`ZoneBuild::step`], then the rest of the static world
//! with its response lanes, and finishes it fresh, restored from a snapshot or carried onto new
//! content. Every constructor of a zone goes through this build at once, so a zone built in
//! steps is the zone built at once: the same bodies added to the same world in the same order.

use std::sync::Arc;

use crate::physics::World;
use crate::world_carry::CarryReport;
use crate::{CanonicalZoneSnapshot, ZoneContent, ZoneError, ZoneId, ZoneSimulation};

/// A zone under construction; see the module documentation.
pub struct ZoneBuild {
    zone_id: ZoneId,
    content: Arc<ZoneContent>,
    world_seed: u64,
    stage: Stage,
}

enum Stage {
    /// Adding the authored colliders, the next one in content order.
    Authored { world: Box<World>, next: usize },
    /// The static world stands, NPC bodies and response lanes included; `queries` once its
    /// physics query tree is built too.
    Standing {
        zone: Box<ZoneSimulation>,
        queries: bool,
    },
    /// A step failed; the build cannot finish.
    Failed,
}

impl ZoneBuild {
    /// A build of zone `zone_id` over `content` for a world drawn with `world_seed`; see
    /// [`ZoneSimulation::with_world_seed`]. Builds nothing yet.
    ///
    /// # Errors
    ///
    /// When the physics backend refuses the world's settings.
    pub fn new(
        zone_id: ZoneId,
        content: Arc<ZoneContent>,
        world_seed: u64,
    ) -> Result<Self, ZoneError> {
        let world = crate::zone::authored_world(&content)?;
        Ok(Self {
            zone_id,
            content,
            world_seed,
            stage: Stage::Authored {
                world: Box::new(world),
                next: 0,
            },
        })
    }

    /// Builds the next part: up to `colliders` authored colliders; once all are in, the rest of
    /// the static world and its response lanes; then the world's physics query tree, which the
    /// first spawn or restored body would build otherwise. Returns whether the static world
    /// stands with it, after which only finishing is left.
    ///
    /// # Errors
    ///
    /// When the content's collision is invalid, as building the zone at once would fail.
    pub fn step(&mut self, colliders: usize) -> Result<bool, ZoneError> {
        let (world, next) = match &mut self.stage {
            Stage::Authored { world, next } => (world, next),
            Stage::Standing { zone, queries } => {
                if !*queries {
                    zone.world.prepare_queries();
                    *queries = true;
                }
                return Ok(true);
            }
            Stage::Failed => return Err(ZoneError::new("the zone build failed")),
        };
        let all = self.content.definition().colliders().len();
        if *next < all {
            let end = next.saturating_add(colliders.max(1)).min(all);
            let added = crate::zone::add_authored(world, &self.content, *next..end);
            *next = end;
            if let Err(error) = added {
                self.stage = Stage::Failed;
                return Err(error);
            }
            return Ok(false);
        }
        let Stage::Authored { world, .. } = std::mem::replace(&mut self.stage, Stage::Failed)
        else {
            unreachable!("matched above");
        };
        let zone = ZoneSimulation::around_authored(
            self.zone_id,
            Arc::clone(&self.content),
            self.world_seed,
            false,
            *world,
        )?;
        self.stage = Stage::Standing {
            zone: Box::new(zone),
            queries: false,
        };
        Ok(false)
    }

    /// The standing static world, built now as far as it is not yet.
    fn standing(mut self) -> Result<ZoneSimulation, ZoneError> {
        while !self.step(usize::MAX)? {}
        match self.stage {
            Stage::Standing { zone, .. } => Ok(*zone),
            Stage::Authored { .. } | Stage::Failed => unreachable!("a finished build stands"),
        }
    }

    /// The fresh zone at tick 0, every creature at its spawn point: what
    /// [`ZoneSimulation::with_world_seed`] builds.
    ///
    /// # Errors
    ///
    /// As [`ZoneSimulation::with_world_seed`].
    pub fn fresh(self) -> Result<ZoneSimulation, ZoneError> {
        let mut zone = self.standing()?;
        zone.spawn_all()?;
        Ok(zone)
    }

    /// The zone `snapshot` recorded, as [`ZoneSimulation::from_snapshot`] restores it. The build
    /// must be of the snapshot's zone and world seed.
    ///
    /// # Errors
    ///
    /// As [`ZoneSimulation::from_snapshot`], and when the build is of another zone or seed.
    pub fn restore(self, snapshot: CanonicalZoneSnapshot) -> Result<ZoneSimulation, ZoneError> {
        self.check_identity(snapshot.zone_id, snapshot.world_seed)?;
        ZoneSimulation::check_restorable(&snapshot, &self.content)?;
        ZoneSimulation::restore_onto(self.standing()?, snapshot)
    }

    /// `previous`, a stopped world of other content, carried onto this build's content, as
    /// [`ZoneSimulation::carried_from`] carries it. The build must be of its zone and world seed.
    ///
    /// # Errors
    ///
    /// As [`ZoneSimulation::carried_from`], and when the build is of another zone or seed.
    pub fn carry(
        self,
        previous: &CanonicalZoneSnapshot,
    ) -> Result<(ZoneSimulation, CarryReport), ZoneError> {
        self.check_identity(previous.zone_id, previous.world_seed)?;
        ZoneSimulation::check_carriable(previous)?;
        ZoneSimulation::carry_onto(self.standing()?, previous)
    }

    fn check_identity(&self, zone_id: ZoneId, world_seed: u64) -> Result<(), ZoneError> {
        if zone_id == self.zone_id && world_seed == self.world_seed {
            Ok(())
        } else {
            Err(ZoneError::new(
                "a zone build finishes only its own zone and world seed",
            ))
        }
    }
}
