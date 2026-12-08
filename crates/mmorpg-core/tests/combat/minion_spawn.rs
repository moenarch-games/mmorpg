//! Where a raised minion stands up (#1723): on walkable ground about its summoner's height,
//! reachable and clear, never down a ledge or behind a wall; with no such spot the raise is
//! refused, unpaid, and no minion gives way. Flat-arena cases and the Wolfrun rim where the
//! Necromancer review scenarios stand.
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::golden::t30;
use mmorpg_core::greyhaven_vale;
use mmorpg_core::{
    CanonicalMinion, EntityRef, ErrorCode, MAX_MINIONS_PER_SUMMONER, MinionId,
    RAISE_HEIGHT_BAND_UNITS, SpawnGrid, StaticCollider, ZoneCommand, ZoneContent, ZoneDefinition,
    ZoneEvent, ZoneId, ZoneSimulation,
};
use support::{arena, classes};

/// Yaw 0 faces +Z: "behind" the summoner is -Z.
const NORTH: u16 = 0;
const WEST: u16 = 49_152;
/// The ledges, deck and pillar here stand 4 m above the zone's floor.
const HIGH: i32 = 400;
/// A skeleton's half height.
const SKELETON_HALF: f32 = 80.0;
const NECROMANCER: u8 = 3;
const DRUID: u8 = 6;

/// A box collider with its top at `top`, centred at `(x, z)`.
fn slab(id: u32, [x, z]: [i32; 2], top: i32, half: [i32; 3]) -> StaticCollider {
    StaticCollider {
        id,
        position: [x, top - half[1], z],
        half_extents: half,
    }
}

/// The zone's floor at height 0 and `colliders` on it; players spawn at the origin.
fn content(colliders: Vec<StaticCollider>) -> Arc<ZoneContent> {
    let mut all = vec![slab(1, [0, 0], 0, [10_000, 50, 10_000])];
    all.extend(colliders);
    let definition = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin: [0, 0],
            columns: 32,
            spacing: 100,
        },
        all,
    )
    .unwrap();
    Arc::new(
        ZoneContent::new(
            definition,
            mmorpg_core::ZoneAreas::default(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            arena::GRAVEYARD,
        )
        .unwrap()
        .with_creature_abilities(Vec::new())
        .unwrap(),
    )
}

struct Summoner {
    zone: ZoneSimulation,
    sequence: u32,
    events: Vec<ZoneEvent>,
}

impl Summoner {
    /// A level-6 Necromancer at the spawn, or with its feet at `feet`, facing `facing`.
    fn new(content: Arc<ZoneContent>, feet: Option<[i32; 3]>, facing: u16) -> Self {
        Self::of_class(NECROMANCER, content, feet, facing)
    }

    /// A level-6 character of `class`, as [`Self::new`].
    fn of_class(
        class: u8,
        content: Arc<ZoneContent>,
        feet: Option<[i32; 3]>,
        facing: u16,
    ) -> Self {
        let mut zone = ZoneSimulation::with_content(ZoneId::new(9), content).unwrap();
        zone.add_player(1).unwrap();
        let mut zone = classes::at_level(zone, 1, 6);
        if let Some(feet) = feet {
            zone = moved(&zone, feet);
        }
        let mut summoner = Self {
            zone,
            sequence: 0,
            events: Vec::new(),
        };
        summoner.send(ZoneCommand::ChooseClass { class, sex: 1 });
        summoner.send(arena::stand(facing));
        summoner.ticks(t30(30));
        summoner
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    fn ticks(&mut self, count: u64) {
        for _ in 0..count {
            self.zone.advance_tick().unwrap();
            let events = self.zone.snapshot_for_player(1).unwrap().events;
            self.events.extend(events);
        }
    }

    /// Casts Raise Skeleton and waits out its cast and the global cooldown.
    fn raise(&mut self) {
        self.send(ZoneCommand::UseAbility {
            ability: ids::RAISE_SKELETON.get(),
            target: None,
            facing: None,
        });
        self.ticks(t30(150));
    }

    /// Casts Raise Skeleton and returns the minion the tick it rises, before it walks anywhere.
    fn rises(&mut self) -> CanonicalMinion {
        self.send(ZoneCommand::UseAbility {
            ability: ids::RAISE_SKELETON.get(),
            target: None,
            facing: None,
        });
        for _ in 0..t30(90) {
            self.ticks(1);
            if let Some(minion) = self.minions().pop() {
                return minion;
            }
        }
        panic!("no skeleton rose: {:?}", self.errors());
    }

    fn minions(&self) -> Vec<CanonicalMinion> {
        self.zone.snapshot().unwrap().minions
    }

    /// The summoner's body centre, units.
    fn position(&self) -> [f32; 3] {
        self.zone.snapshot().unwrap().players[0].position
    }

    fn errors(&self) -> Vec<ErrorCode> {
        self.events
            .iter()
            .filter_map(|event| match event {
                ZoneEvent::Error { code, .. } => Some(*code),
                _ => None,
            })
            .collect()
    }

    fn cooling(&self) -> bool {
        self.zone.snapshot().unwrap().players[0]
            .combat
            .abilities
            .cooldowns
            .iter()
            .any(|cooldown| cooldown.ability == ids::RAISE_SKELETON)
    }
}

/// The same zone with player 1's feet at `feet`, through its canonical snapshot.
fn moved(zone: &ZoneSimulation, feet: [i32; 3]) -> ZoneSimulation {
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = mmorpg_core::physics::from_units([
        feet[0],
        feet[1] + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1] + 1,
        feet[2],
    ]);
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

/// How far a minion's feet stand above (+) or below its summoner's.
fn rise(summoner: &Summoner, minion: &CanonicalMinion) -> f32 {
    let feet = summoner.position()[1] - mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1] as f32;
    minion.position[1] - SKELETON_HALF - feet
}

#[test]
fn a_skeleton_raised_with_its_back_to_a_ledge_rises_on_the_ledge() {
    // A plateau 4 m high whose south edge lies 0.5 m behind the summoner. Straight behind, the
    // formation slot hangs in the air.
    let plateau = slab(2, [0, 2_000], HIGH, [3_000, 50, 2_050]);
    let mut summoner = Summoner::new(content(vec![plateau]), Some([0, HIGH, 0]), NORTH);
    let skeleton = &summoner.rises();
    assert!(
        rise(&summoner, skeleton).abs() < 10.0,
        "on the plateau, not below it: {:?}",
        skeleton.position
    );
    assert!(skeleton.position[2] > -50.0, "{:?}", skeleton.position);

    // Its formation slot still hangs in the air: it walks toward the slot and holds at the
    // edge (#1753) instead of stepping off.
    summoner.ticks(t30(180));
    let minions = summoner.minions();
    let [skeleton] = minions.as_slice() else {
        panic!("one skeleton: {minions:?}");
    };
    let at = skeleton.position;
    assert!(rise(&summoner, skeleton).abs() < 10.0, "still on the plateau: {at:?}");
    assert!(at[2] > -50.0 && at[2] < 0.0, "at the edge behind its summoner: {at:?}");
}

#[test]
fn a_companion_called_at_a_ledge_keeps_to_the_ledge() {
    // The same plateau for a Druid's wolf (#1753): it rises beside its owner and never follows
    // its slot down.
    let plateau = slab(2, [0, 2_000], HIGH, [3_000, 50, 2_050]);
    let mut summoner = Summoner::of_class(
        DRUID,
        content(vec![plateau]),
        Some([0, HIGH, 0]),
        NORTH,
    );
    summoner.send(ZoneCommand::UseAbility {
        ability: ids::CALL_COMPANION.get(),
        target: None,
        facing: None,
    });
    summoner.ticks(t30(300));
    let minions = summoner.minions();
    let [wolf] = minions.as_slice() else {
        panic!("one companion: {minions:?} {:?}", summoner.errors());
    };
    let feet = summoner.position()[1] - mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1] as f32;
    let half = mmorpg_core::COMPANION_HALF_EXTENTS_UNITS[1] as f32;
    let at = wolf.position;
    assert!((at[1] - half - feet).abs() < 10.0, "on the plateau: {at:?}");
    assert!(at[2] > -50.0, "{at:?}");
}

#[test]
fn a_skeleton_raised_with_its_back_to_a_wall_rises_on_the_summoners_side() {
    // Flat ground and a 3 m tall wall 1 m behind the summoner, 6 m wide.
    let wall = slab(2, [0, -100], 300, [300, 150, 20]);
    let mut summoner = Summoner::new(content(vec![wall]), None, NORTH);
    let skeleton = summoner.rises();
    let at = skeleton.position;
    assert!(at[2] > -80.0, "not behind the wall: {at:?}");
    assert!(rise(&summoner, &skeleton).abs() < 10.0, "{at:?}");
}

#[test]
fn a_skeleton_raised_on_a_bridge_rises_on_the_deck() {
    // A 3 m wide deck 4 m above the floor, running north-south; the summoner faces west across
    // it, so the spot straight behind lies past its east edge.
    let deck = slab(2, [0, 0], HIGH, [150, 20, 3_000]);
    let mut summoner = Summoner::new(content(vec![deck]), Some([0, HIGH, 0]), WEST);
    let skeleton = summoner.rises();
    let at = skeleton.position;
    assert!(at[0].abs() < 150.0, "on the deck: {at:?}");
    assert!(rise(&summoner, &skeleton).abs() < 10.0, "{at:?}");
}

#[test]
fn a_raise_with_no_room_is_refused_unpaid_and_no_skeleton_gives_way() {
    // A full band raised on a 20 m terrace, then the summoner on a 1.2 m wide pillar as high,
    // 80 m east and out of the skeletons' gathering reach: no spot near it holds a skeleton.
    let terrace = slab(2, [0, 0], HIGH, [1_000, 50, 1_000]);
    let pillar = slab(3, [8_000, 0], HIGH, [60, 50, 60]);
    let mut summoner = Summoner::new(content(vec![terrace, pillar]), Some([0, HIGH, 0]), NORTH);
    for _ in 0..MAX_MINIONS_PER_SUMMONER {
        summoner.raise();
    }
    assert_eq!(summoner.minions().len(), MAX_MINIONS_PER_SUMMONER);
    assert!(summoner.errors().is_empty(), "{:?}", summoner.errors());
    summoner.zone = moved(&summoner.zone, [8_000, HIGH, 0]);
    summoner.ticks(t30(120));
    assert!(!summoner.cooling());
    summoner.events.clear();

    summoner.send(ZoneCommand::UseAbility {
        ability: ids::RAISE_SKELETON.get(),
        target: None,
        facing: None,
    });
    summoner.ticks(1);
    assert_eq!(summoner.errors(), [ErrorCode::NoRoom]);
    assert!(!summoner.cooling(), "nothing paid");
    assert!(
        !summoner
            .events
            .iter()
            .any(|event| matches!(event, ZoneEvent::CastStarted { .. })),
        "no cast began"
    );
    let ids: Vec<_> = summoner
        .minions()
        .iter()
        .map(|record| record.minion.id)
        .collect();
    assert_eq!(
        ids,
        (1..=4).map(MinionId::new).collect::<Vec<_>>(),
        "every skeleton still stands"
    );
    assert!(!summoner.events.iter().any(|event| matches!(
        event,
        ZoneEvent::Died {
            entity: EntityRef::Minion(_),
            ..
        }
    )));
    // On the summoner's pillar none of them was gathered.
    for record in summoner.minions() {
        assert!(record.minion.id.get() > 0);
        assert!(record.position[0] < 7_000.0, "{:?}", record.position);
    }
}

#[test]
fn skeletons_raised_at_the_wolfrun_rim_rise_on_the_rim() {
    // Where the necromancer-drain and necromancer-casts review scenarios stand, facing west
    // with the basin's drop behind.
    let content = greyhaven_vale::content();
    for [x, z] in [[-5_000, -2_800], [-4_900, -3_600]] {
        let ground = rim_ground(&content, [x, z]);
        let mut summoner = Summoner::new(Arc::clone(&content), Some([x, ground, z]), WEST);
        summoner.raise();
        summoner.ticks(t30(60));
        let minions = summoner.minions();
        assert_eq!(minions.len(), 1, "at {x}, {z}: {:?}", summoner.errors());
        let rise = rise(&summoner, &minions[0]);
        assert!(
            rise.abs() <= RAISE_HEIGHT_BAND_UNITS as f32,
            "at {x}, {z} the skeleton stands {rise} units off its summoner's feet: {:?}",
            minions[0].position
        );
    }
}

/// Where a review scenario stands a character (`mmorpg-local-host`'s `fresh_record`): on the
/// terrain, or on the basin rim's rock band covering its step.
fn rim_ground(content: &ZoneContent, [x, z]: [i32; 2]) -> i32 {
    content
        .definition()
        .terrain()
        .map_or(0, |terrain| terrain.height_at(x, z))
        .max(greyhaven_vale::landscape_rock_top([x, z]).unwrap_or(i32::MIN))
}
