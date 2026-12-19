//! Player-scoped projections: what one player may see of the zone.
//!
//! A projection carries the viewer's own exact state (including class,
//! resource, cast, cooldowns and auras), its target's target and the
//! target's cast and auras, this tick's events and the relevant units within the interest radius in
//! priority order: the viewer first, then the viewer's current target (alive
//! or corpse), then ascending `(squared XZ distance, kind, id)`, and breakable props
//! (#288) after every other unit in the same order, capped at
//! [`MAX_VISIBLE_ENTITIES`]. Canonical state never leaves the zone this way.

use std::collections::BTreeSet;

use crate::creature::Life;
use crate::entity::body_id;
use crate::interest::KeptPosition;
use crate::snapshot::CreatureAi;
use crate::unit::health_percent;
use crate::zone::saturate_i8;
use crate::{
    CreatureBehaviour, EntityKind, EntityRef, INTEREST_RADIUS_UNITS, MAX_VISIBLE_ENTITIES,
    PLAYER_HALF_EXTENTS_UNITS, PlayerId, PlayerProjection, ZoneError, ZoneEvent, ZoneId,
    ZoneSimulation,
};

/// Presentation flags of a visible unit.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EntityFlags {
    pub dead: bool,
    /// On a threat table, engaged, or recently attacking or attacked.
    pub in_combat: bool,
    /// Explicit weapon mode for projected player posture (#802), not the combat timer.
    pub weapon_drawn: bool,
    /// A player's melee weapon family (#914): its main-hand weapon's, unarmed for an empty main
    /// hand (#1884); `None` for every other unit. Presentation only: the zone resolves every
    /// strike.
    pub weapon: Option<crate::WeaponFamily>,
    /// A player whose off hand holds an item (#1884): a class look with a shield draws it only
    /// then. `false` for every other unit. Presentation only.
    pub off_hand: bool,
    /// A player's named main-hand weapon (#918), drawn with its own model; `None` otherwise.
    pub named_weapon: Option<crate::NamedWeapon>,
    /// A player's two-handed main-hand weapon (#1073): which great weapon's model and strike
    /// clip clients show; `None` otherwise. Presentation only: the family row resolves it.
    pub great_weapon: Option<crate::GreatWeapon>,
    /// A player in wolf form (#957), whom clients draw as the wolf. Presentation only.
    pub shapeshifted: bool,
    /// The load a player carries in both arms (#1077), which clients show with the loaded walk
    /// and run; `None` otherwise.
    pub load: Option<crate::LoadKind>,
    /// A player the zone holds off the ground after its last physics step (#1527): its landing
    /// state's `airborne`, so clients pose the legs as the body actually is. `false` for every
    /// other unit. Presentation only.
    pub airborne: bool,
    /// An aggressive creature: it attacks players on sight.
    pub hostile: bool,
    /// The viewer may attack it (living creatures).
    pub attackable: bool,
    /// A creature tapped by a player other than the viewer.
    pub tapped_by_other: bool,
    pub evading: bool,
    /// Its own target is the viewer.
    pub targets_viewer: bool,
    /// Remaining rewards or, for a nearby four-slot fighter, an available skin. The zone rechecks each claim.
    pub lootable: bool,
    /// A player climbing or mantling (#490), whose facing then faces the wall, or rolling (#516).
    pub traversal: crate::TraversalView,
    /// A sitting player or NPC, or a resident in bed or getting up (#619).
    pub posture: crate::PostureView,
    /// A living player's or creature's running hit reaction (#1627), which every viewer draws
    /// alike; `None` for every other unit.
    pub reaction: Option<crate::ReactionView>,
}

/// One unit in a player-visible projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntitySnapshot {
    pub kind: EntityKind,
    pub id: u32,
    /// Creature template ID, NPC ID, or for players 0 without a class and
    /// otherwise `1 + class × 2 + sex`.
    pub appearance: u32,
    pub position: [i32; 3],
    /// Presentation-only velocity, saturated to the `i8` range per axis.
    /// Canonical state keeps the exact physics velocity.
    pub velocity: [i8; 3],
    pub facing: u16,
    pub level: u8,
    /// Rounded up, so living units never show 0.
    pub health_percent: u8,
    pub flags: EntityFlags,
}

impl EntitySnapshot {
    #[must_use]
    pub const fn entity(&self) -> EntityRef {
        EntityRef::new(self.kind, self.id)
    }
}

/// A class resource as the viewer sees it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResourceView {
    pub kind: crate::ResourceKind,
    pub value: u16,
    pub max: u16,
}

/// A cast or channel in progress: `elapsed` of `total` ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CastView {
    pub ability: crate::AbilityId,
    pub elapsed: u16,
    pub total: u16,
    pub channel: bool,
}

/// An aura as players see it; see [`crate::Aura`] for `amount`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuraView {
    pub ability: crate::AbilityId,
    pub kind: crate::AuraKind,
    pub remaining: u16,
    pub amount: u16,
}

/// The viewer's target's cast and auras: empty without a visible living
/// player or creature target.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TargetDetail {
    pub cast: Option<CastView>,
    pub auras: Vec<AuraView>,
}

/// The viewer's shield guard (#156).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GuardView {
    /// The lane the guard key holds.
    pub raised: Option<crate::StrikeHeight>,
    /// The zone blocks blows in `raised` right now: a ready, grounded guard.
    pub protecting: bool,
    /// Ticks of guard-break recovery left.
    pub broken: u16,
}

/// The viewer's own exact unit state.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ViewerState {
    /// Present only in a zone running the four-slot combat rules.
    pub fight: Option<crate::FightBar>,
    pub training: Option<crate::training::TrainingView>,
    /// The connected isolated claim of the selected target, provided by the hosted adapter.
    pub claimed_encounter: Option<crate::ClaimedEncounterId>,
    pub copper: u32,
    pub experience: u32,
    pub experience_to_next_level: u32,
    pub health: u32,
    pub max_health: u32,
    pub level: u8,
    pub dead: bool,
    pub in_combat: bool,
    /// Explicit draw/sheathe state, independent of `in_combat`.
    pub weapon_drawn: bool,
    pub target: Option<EntityRef>,
    pub class: Option<crate::ClassChoice>,
    /// Present exactly when the viewer has a class.
    pub resource: Option<ResourceView>,
    pub cast: Option<CastView>,
    pub global_cooldown: u16,
    /// The length the running global cooldown began with, haste included (#884, #885).
    pub global_cooldown_total: u16,
    /// Ticks until Reset Character may be used again (#1588); 0 when it is ready.
    pub reset_cooldown: u16,
    /// What the viewer's hit reaction holds now (#1627, Atlas 5.2.i1627-3): its actions' ticks
    /// left and whether its movement too; `None` while it acts freely.
    pub hold: Option<crate::ActionHold>,
    /// Inclusive melee damage range, the equipment bonus included.
    pub damage: [u16; 2],
    pub guard: GuardView,
    /// A living Warden's melee stance toward its target (#155).
    pub stance: Option<crate::MeleeStance>,
    /// A pending sword → Shield Bash follow-up (#157).
    pub combo: Option<crate::ComboPhase>,
    /// Ticks of breath left, [`crate::water::BREATH_MAX_TICKS`] when full (#274).
    pub breath: u16,
    /// Waystones the viewer unlocked (#145).
    pub waystones: crate::WaystoneSet,
    /// Named areas the viewer discovered (#916), for the exploration map (#983).
    pub discoveries: std::collections::BTreeSet<crate::AreaId>,
    /// Rare enemies the viewer recorded in its journal (#1388), on the same sheet.
    pub rares: std::collections::BTreeSet<u32>,
    /// The limited vendor offers (#1589) the viewer or, for a global limit, anyone bought from
    /// this refill period, in `(npc, offer)` order, on the same sheet; an offer without one is
    /// full.
    pub vendor_limits: Vec<crate::VendorLimitView>,
    /// The harm a Divine Reckoning would draw on against the viewer's target (#936): 0 without
    /// a creature target or stored harm.
    pub reckoning: u16,
    /// The viewer's weapon masteries (#915): the sword's and the spear's level and practice
    /// toward the next.
    pub mastery: crate::WeaponMastery,
    /// The viewer's walk drive, time off the ground and buffered jump (#1763): its movement
    /// predictor restarts from them, so a prediction mid-ramp or mid-jump stays exact.
    pub footing: crate::Footing,
    /// The viewer's exact body velocity in subunits per tick (#1763): its entity record's is
    /// rounded, and the predictor restarts from this one.
    pub velocity: [i32; 3],
}

/// What a sheet's content was built from (#1056): two equal stamps mean equal sheet bytes.
/// Built from revision stamps, which are unique per value, so a stamp
/// never repeats for different content, whichever character or zone it came from.
pub type SheetStamp = [u64; 4];

/// The stamps of the sheets a publisher may hold on to between ticks (#1056): the bag, the
/// quest sheet, the world sheet and the waystone sheet. `None` marks a sheet built every
/// time (the world sheet while the raid signal shows). The loot, ability, party and boss
/// loot sheets follow per-tick combat state and are always built.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SheetStamps {
    /// Bag, equipment and inventory revision.
    pub bag: Option<SheetStamp>,
    /// Quest log, the bag it counts and the depths record, and whether it is night.
    pub quests: Option<SheetStamp>,
    /// The zone-wide doors, pieces and spent veins of [`crate::ZoneSimulation`]'s tick.
    pub world: Option<SheetStamp>,
    /// Unlocked waystones, discovered areas, recorded rares and the zone's purchase counts
    /// (#1589).
    pub waystones: Option<SheetStamp>,
}

/// Deterministic work one projection did beyond its interest query (#1056).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProjectionWork {
    /// Unit positions this projection read from the zone (#1877): the units of each
    /// neighbouring cell whose positions no earlier projection had read since they could last
    /// change, and every NPC in those cells that no earlier projection of the round had read
    /// (#1883). A publication round's viewers share the cells'
    /// positions, so over the round this follows the units near viewers, not units times
    /// viewers.
    pub positions_read: usize,
    /// Relevant units put in full priority order (#1871): at most the priority cap, however
    /// many stand inside the interest radius. The others are only split off.
    pub units_ranked: usize,
    /// Entity records built: the relevant units within the priority cap, never every
    /// candidate, and in a shared round ([`PublicationRound`], #1883) only those no earlier
    /// projection of the round had built.
    pub entity_records_built: usize,
    /// Stamped sheets (bag, quests, world, waystones) built because the held stamp differed.
    pub sheets_built: usize,
    /// Looks listed for the appearance sheet (#1371): one per projected player with a class,
    /// read from the entity records already built, never the zone population.
    pub looks_listed: usize,
    /// Public fighter poses built after the interest and priority caps.
    pub fight_poses_built: usize,
}

/// What the projections of one publication round share (#1883): every unit's record, its look
/// and each NPC's place, built for the first viewer that shows them and reused for the others.
/// Only what depends on the viewer (whether the unit targets it, is hostile to it, was tapped
/// by another or has left its world) is decided per viewer, so each projection is the one a
/// round of its own gives.
///
/// The kept values hold for an unchanged zone. A round notices a tick, a moved body or a
/// changed creature by itself and starts over; a publisher that changes the zone in another
/// way between two projections (a command, an admission) calls [`Self::clear`] first.
#[derive(Debug, Default)]
pub struct PublicationRound {
    /// The tick, the physics world's revision and the creature store's revision the kept
    /// values were built at.
    key: Option<[u64; 3]>,
    records: std::collections::BTreeMap<EntityRef, Option<UnitRecord>>,
    /// The projected XZ of the units whose place is read live (NPCs), `None` while hidden.
    places: std::collections::BTreeMap<EntityRef, Option<[i32; 2]>>,
}

impl PublicationRound {
    /// Forgets every kept value: the zone changed.
    pub fn clear(&mut self) {
        self.key = None;
        self.records.clear();
        self.places.clear();
    }

    /// Starts over unless the kept values were built at `key`.
    fn settle(&mut self, key: [u64; 3]) {
        if self.key != Some(key) {
            self.clear();
            self.key = Some(key);
        }
    }
}

/// A unit's record as every viewer of a round shares it (#1883).
#[derive(Clone, Debug, Eq, PartialEq)]
struct UnitRecord {
    /// The record with every viewer-dependent flag unset.
    snapshot: EntitySnapshot,
    /// Whom the unit targets ([`ZoneSimulation::target_of`]).
    target: Option<EntityRef>,
    seen: Seen,
}

/// What a viewer's own flags on a [`UnitRecord`] are decided from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Seen {
    /// A player: whether it lives, and its look once it has a class.
    Player {
        alive: bool,
        look: Option<crate::AppearanceView>,
    },
    /// A creature: who tapped it, and whether it is a corpse with rewards left.
    Creature {
        tapped_by: Option<PlayerId>,
        spoils: bool,
    },
    Npc,
    Minion,
}

/// A projected player's public cosmetic appearance (#1371). Only the look travels: never
/// account, inventory or other private state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlayerLook {
    pub player: PlayerId,
    pub look: crate::AppearanceView,
}

/// A projection addressed to `viewer_id`. Entities are in priority order: the
/// viewer first, a nearby loot claim under four-slot rules, its visible target, then ascending
/// `(squared XZ distance, kind, id)`, at most [`MAX_VISIBLE_ENTITIES`] records.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZoneSnapshot {
    pub content_revision: u64,
    pub acknowledged_sequence: u32,
    pub viewer_id: PlayerId,
    pub zone_id: ZoneId,
    pub tick: u64,
    pub viewer: ViewerState,
    /// The viewer's running cooldowns in ability order.
    pub cooldowns: Vec<crate::Cooldown>,
    /// The viewer's auras in slot order.
    pub auras: Vec<AuraView>,
    /// The viewer's target's own target, if any.
    pub target_of_target: Option<EntityRef>,
    /// The viewer's target's cast and auras.
    pub target_detail: TargetDetail,
    /// The bag's revision, travelling with the bag sheet; 0 before a client received one.
    pub inventory_revision: u64,
    /// The complete self bag. A zone always projects it; a client lacks it only until its
    /// first bag sheet arrives (the protocol sends sheets on change, #544).
    pub inventory: Option<crate::Inventory>,
    /// Equipment, present exactly with the bag under the same revision; its
    /// stat totals are [`crate::Equipment::totals`].
    pub equipment: Option<crate::Equipment>,
    /// Quest log, turned-in quests and NPC markers; like the bag, absent only on a client
    /// that has not received its sheet yet.
    pub quests: Option<crate::QuestSheet>,
    /// Complete eligible corpse sheet. Four-slot fighters keep their ally target.
    pub loot: Option<crate::LootView>,
    /// Feedback the viewer received this tick.
    pub events: Vec<ZoneEvent>,
    /// Chat lines the viewer heard this tick, in delivery order.
    pub chat: Vec<crate::ChatLine>,
    pub entities: Vec<EntitySnapshot>,
    /// Visible fighters in entity priority order.
    pub fight_poses: Vec<crate::FightPose>,
    pub foe_poses: Vec<crate::FoePose>,
    /// Every content door's state, in door-ID order (#158).
    pub doors: Vec<crate::DoorView>,
    /// Projectiles within the interest radius, nearest first (#286).
    pub projectiles: Vec<crate::ProjectileView>,
    /// Pieces of broken props within the interest radius, nearest first (#288).
    pub debris: Vec<crate::DebrisView>,
    /// Loads set down within the interest radius (#1077), nearest first, at most
    /// [`crate::MAX_VISIBLE_LOADS`].
    pub loads: Vec<crate::LoadView>,
    /// Destructible pieces that are not intact, in ID order (#305).
    pub pieces: Vec<crate::PieceView>,
    /// The content ore veins spent at this tick, in content order (#917).
    pub depleted_veins: Vec<u32>,
    /// Every content seal's glyphs and opening, in content order (#1019).
    pub seals: Vec<crate::SealView>,
    /// Every content ward's exposure, in content order (#1019).
    pub wards: Vec<crate::WardView>,
    /// Summoned terrain near the viewer, nearest first (#293).
    pub summoned: Vec<crate::SummonedView>,
    /// Fired pressure traps near the viewer, nearest first (#300); blades and spikes come from
    /// content and the tick alone.
    pub traps: Vec<crate::TrapView>,
    /// The night raid's signals while the viewer is near its target (#530).
    pub raid: Option<crate::RaidView>,
    /// The viewer's copy of the boss loot pool, when it is eligible for this kill (#404).
    pub depths_loot: Option<crate::DepthsLootView>,
    /// The viewer's party standing, once the directory has sent one (#404).
    pub party: Option<crate::PartyState>,
    /// The looks of the projected players with a class, the viewer's among them, in player ID
    /// order (#1371). The protocol sends them as a sheet, so a look travels when it changes or
    /// comes into view, not every tick.
    pub looks: Vec<PlayerLook>,
}

impl ZoneSimulation {
    pub fn snapshot_for_player(&self, player_id: PlayerId) -> Result<ZoneSnapshot, ZoneError> {
        Ok(self.project_for_player(player_id)?.snapshot)
    }

    /// Queries the same authoritative projection as `snapshot_for_player`, with
    /// operation counts for workload analysis. Does not mutate canonical state.
    pub fn project_for_player(&self, player_id: PlayerId) -> Result<PlayerProjection, ZoneError> {
        self.project_for_publish(player_id, &SheetStamps::default())
    }

    /// The feedback a player received this tick, unfiltered: its events and the chat lines it
    /// heard. A publisher that does not project every tick (a durable host publishes only the
    /// ticks that end a commit batch, #1449) keeps them for the next projection, which filters
    /// events by what it shows. `None` for an unknown player.
    #[must_use]
    pub fn player_feedback(
        &self,
        player_id: PlayerId,
    ) -> Option<(&[ZoneEvent], &[crate::ChatLine])> {
        self.players
            .get(&player_id)
            .map(|player| (player.events.as_slice(), player.chat.as_slice()))
    }

    /// The projection a publisher sends (#1056): [`Self::project_for_player`], except that a
    /// sheet whose current stamp equals the one in `held` is left out (an empty bag, quest,
    /// world or waystone field) because the publisher still holds its encoding. The returned
    /// [`PlayerProjection::sheets`] names what each sheet was built from, and
    /// [`PlayerProjection::held`] echoes `held`, so the encoder can tell a left-out sheet from
    /// an empty one. Does not mutate canonical state.
    pub fn project_for_publish(
        &self,
        player_id: PlayerId,
        held: &SheetStamps,
    ) -> Result<PlayerProjection, ZoneError> {
        self.project_with(None, player_id, held)
    }

    /// [`Self::project_for_publish`] for one viewer of a publication round (#1883): the units'
    /// records, looks and NPC places `round` already holds are reused, and the ones this
    /// projection builds are kept for the round's next viewers. The projection is the one
    /// [`Self::project_for_publish`] gives. Does not mutate canonical state.
    pub fn project_in_round(
        &self,
        round: &mut PublicationRound,
        player_id: PlayerId,
        held: &SheetStamps,
    ) -> Result<PlayerProjection, ZoneError> {
        self.project_with(Some(round), player_id, held)
    }

    /// The projection, sharing with `round` when there is one.
    fn project_with(
        &self,
        mut round: Option<&mut PublicationRound>,
        player_id: PlayerId,
        held: &SheetStamps,
    ) -> Result<PlayerProjection, ZoneError> {
        let viewer = self
            .players
            .get(&player_id)
            .ok_or_else(|| ZoneError::new("unknown player"))?;
        let center = self.player_position(player_id)?;
        let threatened = self.threatened_players();

        let radius = u64::from(INTEREST_RADIUS_UNITS.unsigned_abs());
        let radius_squared = radius * radius;
        // The ranking below is a total order, so the candidates need none of their own (#1871):
        // they are taken cell by cell.
        let (buckets, mut stats) = self.interest.buckets_around(center.x, center.z);
        let self_entity = EntityRef::Player(player_id);
        // Each cell's positions are read once and kept beside it for every viewer whose
        // neighbourhood holds the cell, until a position can have changed (#1877).
        let key = [self.world.revision(), self.creatures.revision()];
        if let Some(round) = round.as_deref_mut() {
            round.settle([self.tick, key[0], key[1]]);
        }
        let mut positions_read = 0;
        // The cheap position test runs first; records are built only for the units that
        // survive the radius and the priority cap (#1056).
        let mut relevant = Vec::with_capacity(stats.candidates_tested);
        for bucket in buckets.into_iter().flatten() {
            let (kept, read) = self
                .interest
                .kept_positions(bucket, key, |unit| self.position_to_keep(unit))?;
            positions_read += read;
            for (&candidate, &kept) in self.interest.units(bucket).iter().zip(kept.iter()) {
                // A kept position is the one a fresh read gives, or the key is wrong.
                #[cfg(debug_assertions)]
                assert_eq!(
                    kept,
                    self.position_to_keep(candidate)?,
                    "the kept position of {candidate:?} is stale"
                );
                let [x, z] = match kept {
                    KeptPosition::At(at) => at,
                    KeptPosition::Hidden => continue,
                    // Read once a round, then shared by its viewers (#1883).
                    KeptPosition::Live => {
                        let place = match round.as_deref_mut() {
                            Some(round) => match round.places.get(&candidate) {
                                Some(&place) => place,
                                None => {
                                    positions_read += 1;
                                    let place = self.entity_xz(candidate)?;
                                    round.places.insert(candidate, place);
                                    place
                                }
                            },
                            None => {
                                positions_read += 1;
                                self.entity_xz(candidate)?
                            }
                        };
                        #[cfg(debug_assertions)]
                        assert_eq!(
                            place,
                            self.entity_xz(candidate)?,
                            "the round's place of {candidate:?} is stale"
                        );
                        match place {
                            Some(at) => at,
                            None => continue,
                        }
                    }
                };
                // Exact for every unit inside the radius: a distance too far for `u64`
                // saturates above it and is left out like any other.
                let dx = (i64::from(x) - i64::from(center.x)).unsigned_abs();
                let dz = (i64::from(z) - i64::from(center.z)).unsigned_abs();
                let distance_squared = dx.saturating_mul(dx).saturating_add(dz.saturating_mul(dz));
                if distance_squared <= radius_squared {
                    let class = if candidate == self_entity {
                        0
                    } else if viewer.target == Some(candidate) {
                        1
                    } else if self.is_prop(candidate) {
                        // Props (#288) yield every slot to players, creatures and NPCs.
                        3
                    } else {
                        2
                    };
                    relevant.push(rank_key(class, distance_squared, candidate));
                }
            }
        }
        stats.relevant = relevant.len();
        // Relevance policy: the viewer, its target, then the nearest units.
        // Kind and ID are unique together, so this is a total order, held in one integer per
        // unit ([`rank_key`], #1889). Only the units within the priority cap are put in that
        // order: a crowd beyond it is split off first, unordered, which leaves the same first
        // `MAX_VISIBLE_ENTITIES` (#1871).
        if relevant.len() > MAX_VISIBLE_ENTITIES {
            relevant.select_nth_unstable(MAX_VISIBLE_ENTITIES);
            relevant.truncate(MAX_VISIBLE_ENTITIES);
        }
        relevant.sort_unstable();
        let units_ranked = relevant.len();
        let mut entities = Vec::with_capacity(relevant.len());
        // The looks of the projected players with a class, in the records' order.
        let mut looks: Vec<PlayerLook> = Vec::new();
        let mut entity_records_built = 0;
        for candidate in relevant.into_iter().map(ranked_unit) {
            // A unit's record is built for the round's first viewer that shows it (#1883); a
            // projection on its own builds it and keeps nothing.
            let alone;
            let record = match round.as_deref_mut() {
                Some(round) => match round.records.entry(candidate) {
                    std::collections::btree_map::Entry::Occupied(kept) => kept.into_mut(),
                    std::collections::btree_map::Entry::Vacant(empty) => {
                        entity_records_built += 1;
                        empty.insert(self.unit_record(candidate, &threatened)?)
                    }
                }
                .as_ref(),
                None => {
                    entity_records_built += 1;
                    alone = self.unit_record(candidate, &threatened)?;
                    alone.as_ref()
                }
            };
            #[cfg(debug_assertions)]
            assert_eq!(
                record,
                self.unit_record(candidate, &threatened)?.as_ref(),
                "the round's record of {candidate:?} is stale"
            );
            let Some(record) = record else {
                continue;
            };
            if let Some(entity) = self.seen_by(record, candidate, player_id) {
                if let Seen::Player {
                    look: Some(look), ..
                } = record.seen
                {
                    looks.push(PlayerLook {
                        player: entity.id,
                        look,
                    });
                }
                entities.push(entity);
            }
        }
        // A corpse is an interaction, never a combat target. Reserve the second
        // entity for the sheet so even a crowded datagram includes its owner.
        let loot = if self.content.fight_rules().is_some() {
            let at = [center.x, center.y, center.z];
            let mut nearest = None;
            for (index, entity) in entities.iter_mut().enumerate() {
                let EntityRef::Creature(id) = entity.entity() else {
                    continue;
                };
                if !entity.flags.dead || entity.flags.tapped_by_other {
                    continue;
                }
                let in_reach =
                    crate::reach::within_sphere(at, entity.position, crate::LOOT_REACH_UNITS);
                let claim = if in_reach && entity.flags.lootable {
                    self.loot_view_for(player_id, id)?
                } else {
                    None
                };
                if let Some(view) = claim {
                    let distance: i64 = at
                        .into_iter()
                        .zip(entity.position)
                        .map(|(a, b)| (i64::from(a) - i64::from(b)).pow(2))
                        .sum();
                    let key = (distance, id);
                    if nearest.is_none_or(|(best, _, _)| key < best) {
                        nearest = Some((key, index, view));
                    }
                } else if in_reach {
                    // In this mode a corpse without a reward sheet can still be harvested.
                    entity.flags.lootable = !self.gathering.skinned.contains(&id)
                        && self
                            .creatures
                            .get(&id)
                            .is_some_and(|c| c.corpse_open_to(player_id))
                        && self
                            .content
                            .creature_template(crate::CreatureTemplateId::new(entity.appearance))
                            .is_some_and(|t| !crate::skin_yield(t.family).is_empty());
                }
            }
            nearest.map(|(_, index, view)| {
                entities[1..=index].rotate_right(1);
                view
            })
        } else if let Some(EntityRef::Creature(id)) = viewer.target {
            self.loot_view_for(player_id, id)?
        } else {
            None
        };
        let fight_poses = self.fight_poses(&entities);
        let foe_poses = self.foe_poses(&entities);
        let mut work = ProjectionWork {
            positions_read,
            units_ranked,
            entity_records_built,
            sheets_built: 0,
            looks_listed: 0,
            fight_poses_built: fight_poses.len() + foe_poses.len(),
        };
        // The face detail (#1372) of the viewer and its nearest players only, in priority order.
        for look in looks.iter_mut().skip(crate::MAX_FACE_DETAILS) {
            look.look.detail = crate::FaceDetail::DEFAULT;
        }
        looks.sort_unstable_by_key(|look| look.player);
        work.looks_listed = looks.len();

        // Sheets (#1056): each is built only when its stamp differs from the held one.
        let (views, views_stamp) = self.zone_views();
        let raid = self.raid_view(player_id, [center.x, center.z]);
        let night = crate::is_night(crate::time_of_day(self.tick));
        let sheets = SheetStamps {
            bag: Some([
                viewer.inventory.revision(),
                viewer.equipment.revision(),
                viewer.inventory_revision,
                0,
            ]),
            quests: Some([
                viewer.quests.revision(),
                viewer.inventory.revision(),
                viewer.depths.revision(),
                u64::from(night)
                    | (u64::from(viewer.level) << 1)
                    | (u64::from(viewer.class.map_or(0, |choice| choice.appearance())) << 9),
            ]),
            // The raid signal is per viewer and rare; a world sheet carrying it is always built.
            world: raid.is_none().then_some([views_stamp, 0, 0, 0]),
            waystones: Some([
                viewer.waystones.revision(),
                viewer.discoveries.revision(),
                viewer.rares.revision(),
                self.vendor_sales.revision(),
            ]),
        };
        let mut build = |current: Option<SheetStamp>, held: Option<SheetStamp>| {
            let build = current.is_none() || current != held;
            work.sheets_built += usize::from(build);
            build
        };
        let (build_bag, build_quests, build_world, build_waystones) = (
            build(sheets.bag, held.bag),
            build(sheets.quests, held.quests),
            build(sheets.world, held.world),
            build(sheets.waystones, held.waystones),
        );

        // Events naming a unit the viewer cannot see stay hidden; most ticks carry none.
        let events = viewer
            .events
            .iter()
            .copied()
            .filter(|event| {
                event.observation_refs(player_id).is_none_or(|refs| {
                    refs.into_iter().flatten().all(|entity| {
                        entities
                            .iter()
                            .any(|projected| projected.entity() == entity)
                    })
                })
            })
            .collect();
        let max_health = viewer.max_health();
        Ok(PlayerProjection {
            snapshot: ZoneSnapshot {
                content_revision: self.content.revision(),
                acknowledged_sequence: viewer.last_sequence,
                viewer_id: player_id,
                zone_id: self.zone_id,
                tick: self.tick,
                viewer: ViewerState {
                    claimed_encounter: None,
                    fight: self.fight_bar(viewer),
                    training: self
                        .training_eligible(
                            player_id,
                            crate::threat_cache::in_combat(viewer, player_id, &threatened),
                        )
                        .then(crate::training::TrainingView::default),
                    copper: viewer.copper,
                    experience: viewer.experience,
                    experience_to_next_level: crate::experience_to_next_level(viewer.level)
                        .unwrap_or(0),
                    health: viewer.health,
                    max_health,
                    level: viewer.level,
                    dead: !viewer.is_alive(),
                    in_combat: crate::threat_cache::in_combat(viewer, player_id, &threatened),
                    weapon_drawn: viewer.weapon_drawn,
                    target: viewer.target,
                    class: viewer.class,
                    resource: viewer.class.map(|choice| {
                        let kind = choice.class.resource();
                        ResourceView {
                            kind,
                            value: viewer.resource.value,
                            max: kind.max(viewer.level),
                        }
                    }),
                    cast: viewer.cast.and_then(cast_view),
                    global_cooldown: viewer.global_cooldown,
                    global_cooldown_total: viewer.global_cooldown_total,
                    reset_cooldown: viewer.reset_cooldown,
                    hold: self.hold(EntityRef::Player(player_id)),
                    damage: viewer.melee_damage(),
                    guard: GuardView {
                        raised: viewer.guard.raised,
                        protecting: self.guard_lane(player_id)?.is_some(),
                        broken: viewer.guard.broken,
                    },
                    stance: self.melee_stance(player_id, viewer.target)?,
                    combo: self.combo_phase(viewer),
                    breath: viewer.breath.remaining,
                    footing: viewer.footing,
                    velocity: self
                        .world
                        .body(crate::entity::body_id(EntityRef::Player(player_id)))
                        .map_or([0; 3], |body| {
                            let velocity = body.velocity();
                            [velocity.x, velocity.y, velocity.z]
                        }),
                    waystones: if build_waystones {
                        (*viewer.waystones).clone()
                    } else {
                        crate::WaystoneSet::EMPTY
                    },
                    discoveries: if build_waystones {
                        (*viewer.discoveries).clone()
                    } else {
                        BTreeSet::new()
                    },
                    rares: if build_waystones {
                        (*viewer.rares).clone()
                    } else {
                        BTreeSet::new()
                    },
                    vendor_limits: if build_waystones {
                        self.vendor_limit_views(player_id)
                    } else {
                        Vec::new()
                    },
                    reckoning: self.harm_against(player_id, viewer.target),
                    mastery: viewer.mastery,
                },
                cooldowns: viewer.cooldowns.clone(),
                auras: aura_views(&viewer.auras),
                target_of_target: viewer.target.and_then(|target| self.target_of(target)),
                target_detail: match viewer.target {
                    Some(target) if self.visible_to(player_id, target)? => {
                        self.target_detail(target)
                    }
                    _ => TargetDetail::default(),
                },
                inventory_revision: viewer.inventory_revision,
                inventory: build_bag.then(|| (*viewer.inventory).clone()),
                equipment: build_bag.then_some(*viewer.equipment),
                quests: build_quests.then(|| {
                    crate::quest::quest_sheet(
                        &self.content,
                        &viewer.quests,
                        &viewer.inventory,
                        *viewer.depths,
                        night,
                        viewer.class.map(|choice| choice.class),
                        viewer.level,
                    )
                }),
                loot,
                events,
                chat: viewer.chat.clone(),
                fight_poses,
                foe_poses,
                entities,
                doors: if build_world {
                    views.doors.clone()
                } else {
                    Vec::new()
                },
                projectiles: self.projectile_views([center.x, center.y, center.z]),
                debris: self.debris_views([center.x, center.y, center.z]),
                loads: self.visible_loads(
                    player_id,
                    [center.x, center.z],
                    i128::from(radius_squared),
                ),
                pieces: if build_world {
                    views.pieces.clone()
                } else {
                    Vec::new()
                },
                depleted_veins: if build_world {
                    views.depleted_veins.clone()
                } else {
                    Vec::new()
                },
                seals: if build_world {
                    views.seals.clone()
                } else {
                    Vec::new()
                },
                wards: if build_world {
                    views.wards.clone()
                } else {
                    Vec::new()
                },
                summoned: self.summoned_views([center.x, center.y, center.z]),
                traps: self.trap_views([center.x, center.y, center.z]),
                raid,
                party: self.parties.get(&player_id).cloned(),
                depths_loot: self.depths_loot_view(player_id),
                looks,
            },
            stats,
            work,
            sheets,
            held: *held,
        })
    }

    /// What an interest cell keeps for `entity`'s position (#1877): its [`Self::entity_xz`],
    /// which for a player, a creature or a minion follows only the physics world and the
    /// creature store (the key the cell keeps it under). An NPC's placement follows the clock,
    /// raids and quests as well, so it is read live.
    fn position_to_keep(&self, entity: EntityRef) -> Result<KeptPosition, ZoneError> {
        if matches!(entity, EntityRef::Npc(_)) {
            return Ok(KeptPosition::Live);
        }
        Ok(self
            .entity_xz(entity)?
            .map_or(KeptPosition::Hidden, KeptPosition::At))
    }

    /// A unit's projected XZ position, or `None` when it is not visible: the same values
    /// [`Self::unit_record`] projects, read without building the record (#1056).
    fn entity_xz(&self, entity: EntityRef) -> Result<Option<[i32; 2]>, ZoneError> {
        Ok(match entity {
            EntityRef::Player(player_id) => {
                if !self.players.contains_key(&player_id) {
                    return Err(ZoneError::new("unknown player"));
                }
                let position = self.player_position(player_id)?;
                Some([position.x, position.z])
            }
            EntityRef::Creature(creature_id) => {
                let creature = self
                    .creatures
                    .get(&creature_id)
                    .ok_or_else(|| ZoneError::new("unknown creature"))?;
                self.creature_position(creature_id, creature)?
                    .map(|[x, _, z]| [x, z])
            }
            EntityRef::Npc(npc_id) if self.npc_hidden(npc_id) => None,
            EntityRef::Npc(npc_id) => Some(
                self.npc_feet(npc_id)
                    .ok_or_else(|| ZoneError::new("unknown npc"))?,
            ),
            EntityRef::Minion(_) => {
                let position = self
                    .world
                    .body(body_id(entity))
                    .ok_or_else(|| ZoneError::new("minion physics body is missing"))?
                    .position();
                Some([position.x, position.z])
            }
        })
    }

    /// A living player's or creature's cast and auras.
    pub(crate) fn target_detail(&self, target: EntityRef) -> TargetDetail {
        let (cast, auras) = match target {
            EntityRef::Player(player_id) => match self.players.get(&player_id) {
                Some(player) if player.is_alive() => (player.cast, player.auras.as_slice()),
                _ => return TargetDetail::default(),
            },
            EntityRef::Creature(creature_id) => match self.creatures.get(&creature_id) {
                Some(creature) if creature.is_alive() => (creature.cast, creature.auras.as_slice()),
                _ => return TargetDetail::default(),
            },
            EntityRef::Npc(_) | EntityRef::Minion(_) => return TargetDetail::default(),
        };
        TargetDetail {
            cast: cast.and_then(cast_view),
            auras: aura_views(auras),
        }
    }

    /// Whom a unit targets: a player's selection, an engaged creature's
    /// threat leader, and nothing for NPCs.
    fn target_of(&self, entity: EntityRef) -> Option<EntityRef> {
        match entity {
            EntityRef::Player(player_id) => self.players.get(&player_id)?.target,
            EntityRef::Creature(creature_id) => {
                let creature = self.creatures.get(&creature_id)?;
                (creature.is_alive() && creature.ai == CreatureAi::Engaged)
                    .then(|| self.smoke_view(creature_id))
                    .flatten()
            }
            EntityRef::Minion(minion_id) => self.minions.get(&minion_id)?.target,
            EntityRef::Npc(_) => None,
        }
    }

    /// `record` as `viewer` sees the unit (#1883), or `None` when it has left the viewer's
    /// world: the shared record with the viewer's own flags set.
    fn seen_by(
        &self,
        record: &UnitRecord,
        entity: EntityRef,
        viewer: PlayerId,
    ) -> Option<EntitySnapshot> {
        let mut snapshot = record.snapshot.clone();
        let targets_viewer =
            record.target == Some(EntityRef::Player(viewer)) && entity != EntityRef::Player(viewer);
        match (entity, record.seen) {
            (EntityRef::Player(player_id), Seen::Player { alive, .. }) => {
                // The viewer is admitted (it is being projected to) and so is the record's player.
                let hostile = self.admitted_are_hostile(viewer, player_id);
                snapshot.flags.hostile = hostile;
                snapshot.flags.attackable = hostile && alive;
                snapshot.flags.targets_viewer = targets_viewer;
            }
            (EntityRef::Creature(creature_id), Seen::Creature { tapped_by, spoils }) => {
                snapshot.flags.tapped_by_other = tapped_by
                    .is_some_and(|tapper| tapper != viewer && !self.share_party(tapper, viewer));
                // A corpse with rewards is rare: only then is its loot party read.
                snapshot.flags.lootable = spoils
                    && (tapped_by == Some(viewer)
                        || self
                            .creatures
                            .get(&creature_id)
                            .is_some_and(|creature| creature.loot_party.contains(&viewer)));
                snapshot.flags.targets_viewer = targets_viewer;
            }
            // A departed NPC (#1019) is out of its viewer's world.
            (EntityRef::Npc(npc_id), _) if self.npc_departed(viewer, npc_id) => return None,
            _ => {}
        }
        Some(snapshot)
    }

    /// A unit's record as every viewer shares it (#1883), or `None` when no one sees the unit:
    /// everything a projection shows of it except the viewer's own flags, which
    /// [`Self::seen_by`] sets from what the record keeps beside it.
    fn unit_record(
        &self,
        entity: EntityRef,
        threatened: &BTreeSet<PlayerId>,
    ) -> Result<Option<UnitRecord>, ZoneError> {
        let target = self.target_of(entity);
        let mut seen = Seen::Minion;
        let snapshot = match entity {
            EntityRef::Player(player_id) => {
                let player = self
                    .players
                    .get(&player_id)
                    .ok_or_else(|| ZoneError::new("unknown player"))?;
                let body = self
                    .world
                    .body(body_id(entity))
                    .ok_or_else(|| ZoneError::new("player physics body is missing"))?;
                let (position, velocity) = (body.position(), body.velocity_units());
                seen = Seen::Player {
                    alive: player.is_alive(),
                    look: player.class.map(|_| player.appearance.view()),
                };
                EntitySnapshot {
                    kind: EntityKind::Player,
                    id: player_id,
                    appearance: player
                        .class
                        .map_or(0, |class| u32::from(class.appearance())),
                    position: [position.x, position.y, position.z],
                    velocity: [velocity.x, velocity.y, velocity.z].map(saturate_i8),
                    facing: player.traversal.wall().unwrap_or(player.facing),
                    level: player.level,
                    health_percent: health_percent(player.health, player.max_health()),
                    flags: EntityFlags {
                        traversal: crate::TraversalView::of(player.traversal, player.roll),
                        reaction: self.reaction_view(entity),
                        posture: if player.sitting.is_sitting() {
                            crate::PostureView::Sitting
                        } else {
                            crate::PostureView::Free
                        },
                        dead: !player.is_alive(),
                        in_combat: crate::threat_cache::in_combat(player, player_id, threatened),
                        weapon_drawn: player.weapon_drawn,
                        weapon: Some(crate::melee::weapon_family(player)),
                        named_weapon: player
                            .equipment
                            .item(crate::EquipmentSlot::MainHand)
                            .and_then(crate::item_find)
                            .and_then(|find| find.named),
                        great_weapon: player
                            .equipment
                            .item(crate::EquipmentSlot::MainHand)
                            .and_then(crate::GreatWeapon::of_item),
                        off_hand: player
                            .equipment
                            .item(crate::EquipmentSlot::OffHand)
                            .is_some(),
                        shapeshifted: crate::aura::has_kind(
                            &player.auras,
                            crate::AuraKind::Shapeshift,
                        ),
                        load: self.carried_load(player_id),
                        airborne: player.landing.airborne,
                        ..EntityFlags::default()
                    },
                }
            }
            EntityRef::Creature(creature_id) => {
                let creature = self
                    .creatures
                    .get(&creature_id)
                    .ok_or_else(|| ZoneError::new("unknown creature"))?;
                let (_, template) = Self::creature_content(&self.content, creature_id)?;
                let (position, velocity) = match creature.life {
                    Life::Alive => {
                        let body = self
                            .world
                            .body(body_id(entity))
                            .ok_or_else(|| ZoneError::new("creature physics body is missing"))?;
                        let (position, velocity) = (body.position(), body.velocity_units());
                        (
                            [position.x, position.y, position.z],
                            [velocity.x, velocity.y, velocity.z].map(saturate_i8),
                        )
                    }
                    Life::Corpse { position, .. } => (position, [0; 3]),
                    Life::Despawned { .. } => return Ok(None),
                };
                let alive = creature.is_alive();
                seen = Seen::Creature {
                    tapped_by: creature.tapped_by,
                    spoils: !alive && creature.loot.is_some_and(crate::corpse_loot::has_rewards),
                };
                EntitySnapshot {
                    kind: EntityKind::Creature,
                    id: creature_id.get(),
                    appearance: template.id.get(),
                    position,
                    velocity,
                    facing: creature.facing,
                    level: creature.level,
                    health_percent: health_percent(
                        creature.health,
                        creature.max_health(&self.content, template),
                    ),
                    flags: EntityFlags {
                        dead: !alive,
                        weapon_drawn: false,
                        weapon: None,
                        named_weapon: None,
                        great_weapon: None,
                        off_hand: false,
                        shapeshifted: false,
                        airborne: false,
                        load: None,
                        in_combat: alive
                            && (creature.ai == CreatureAi::Engaged || creature.combat_timer > 0),
                        hostile: template.behaviour == CreatureBehaviour::Aggressive,
                        attackable: alive,
                        tapped_by_other: false,
                        lootable: false,
                        evading: matches!(creature.ai, CreatureAi::Evading { .. }),
                        targets_viewer: false,
                        traversal: crate::TraversalView::Free,
                        posture: crate::PostureView::Free,
                        reaction: self.reaction_view(entity),
                    },
                }
            }
            // A confronted NPC (#1019) is out of the world while its foe stands. One that departed
            // for a viewer is out of that viewer's world only ([`Self::seen_by`]).
            EntityRef::Npc(npc_id) if self.npc_hidden(npc_id) => {
                return Ok(None);
            }
            EntityRef::Npc(npc_id) => {
                seen = Seen::Npc;
                let npc = self
                    .content
                    .npc(npc_id)
                    .ok_or_else(|| ZoneError::new("unknown npc"))?;
                let placement = self
                    .npc_placement(npc_id)
                    .ok_or_else(|| ZoneError::new("unknown npc"))?;
                // A hunter on its outing (#991) shows how it went.
                let hunting = self.hunt_placement(npc_id).map(|(_, posture)| posture);
                // A merchant on its cart journey (#992) shows its cart, its fright or its wounds.
                let cart = self
                    .cart_placement(npc_id)
                    .map(|(_, posture, health)| (posture, health));
                EntitySnapshot {
                    kind: EntityKind::Npc,
                    id: npc_id.get(),
                    appearance: npc_id.get(),
                    position: [
                        placement.position[0],
                        self.content
                            .definition()
                            .ground_at(placement.position[0], placement.position[1])
                            + PLAYER_HALF_EXTENTS_UNITS[1],
                        placement.position[1],
                    ],
                    velocity: [placement.velocity[0], 0, placement.velocity[1]],
                    facing: placement.facing,
                    level: npc.level,
                    // A defence's civilian (#1019) shows what it has left, a fallen one barely
                    // alive; a guard injured in a lost raid (#531), or a civilian still lying
                    // wounded after a defence, shows its wounds.
                    health_percent: if let Some(health) = self.civilian_health(npc_id) {
                        health.max(1)
                    } else if let Some(health) = self.sheep_health(npc_id) {
                        // A sheep of a watch (#1019) shows what it has left, a fallen one barely alive.
                        health.max(1)
                    } else if self.injured_at(npc_id).is_some() {
                        crate::incidents::raid().injured_health_percent
                    } else if let Some((_, health)) = cart {
                        health
                    } else if let Some(health) = self.cart_health(npc_id) {
                        // A carter's cart crossing the ford (#1019) shows what it has left, a
                        // fallen one barely whole.
                        health.max(1)
                    } else if hunting == Some(crate::PostureView::Hurt) {
                        crate::incidents::hunt().injured_health_percent
                    } else {
                        100
                    },
                    flags: EntityFlags {
                        // A carter crossing the ford (#1019) drives his cart.
                        posture: hunting
                            .or(cart.map(|(posture, _)| posture))
                            .or_else(|| {
                                self.crossing_run(npc_id)
                                    .map(|_| crate::PostureView::Hauling)
                            })
                            .unwrap_or_else(|| self.npc_posture(npc_id)),
                        ..EntityFlags::default()
                    },
                }
            }
            // A summoned minion (#295): its summoning ability is its appearance. Minions fight
            // creatures only, so no player may attack one.
            EntityRef::Minion(minion_id) => {
                let minion = self
                    .minions
                    .get(&minion_id)
                    .ok_or_else(|| ZoneError::new("unknown minion"))?;
                let body = self
                    .world
                    .body(body_id(entity))
                    .ok_or_else(|| ZoneError::new("minion physics body is missing"))?;
                let (position, velocity) = (body.position(), body.velocity_units());
                EntitySnapshot {
                    kind: EntityKind::Minion,
                    id: minion_id.get(),
                    appearance: minion.ability.get(),
                    position: [position.x, position.y, position.z],
                    velocity: [velocity.x, velocity.y, velocity.z].map(saturate_i8),
                    facing: minion.facing,
                    level: minion.level,
                    health_percent: health_percent(minion.health, minion.max_health()),
                    flags: EntityFlags {
                        in_combat: minion.target.is_some(),
                        ..EntityFlags::default()
                    },
                }
            }
        };
        Ok(Some(UnitRecord {
            snapshot,
            target,
            seen,
        }))
    }
}

/// Bits of a [`rank_key`] below the squared distance: the unit's kind and ID.
const RANK_UNIT_BITS: u32 = 34;
/// Bits a relevant unit's squared XZ distance takes in a [`rank_key`].
const RANK_DISTANCE_BITS: u32 = 27;
// Every squared distance inside the interest radius fits its field.
const _: () = assert!(
    (INTEREST_RADIUS_UNITS as u64) * (INTEREST_RADIUS_UNITS as u64) < 1 << RANK_DISTANCE_BITS
);

/// A relevant unit's whole priority in one integer (#1889): its class (the viewer, its target,
/// a unit, a prop), then its squared XZ distance, then its kind and ID. Keys order exactly as
/// `(class, distance_squared, unit)` does, for every distance inside the interest radius, so
/// ranking compares single integers.
fn rank_key(class: u64, distance_squared: u64, unit: EntityRef) -> u64 {
    let (kind, id) = match unit {
        EntityRef::Player(id) => (0, id),
        EntityRef::Creature(id) => (1, id.get()),
        EntityRef::Npc(id) => (2, id.get()),
        EntityRef::Minion(id) => (3, id.get()),
    };
    class << (RANK_UNIT_BITS + RANK_DISTANCE_BITS)
        | distance_squared << RANK_UNIT_BITS
        | kind << 32
        | u64::from(id)
}

/// The unit a [`rank_key`] ranks.
fn ranked_unit(key: u64) -> EntityRef {
    // The low 32 bits are the ID; the two above them the kind.
    #[allow(clippy::cast_possible_truncation)]
    let id = key as u32;
    match (key >> 32) & 3 {
        0 => EntityRef::Player(id),
        1 => EntityRef::Creature(crate::CreatureId::new(id)),
        2 => EntityRef::Npc(crate::NpcId::new(id)),
        _ => EntityRef::Minion(crate::MinionId::new(id)),
    }
}

pub(crate) fn cast_view(cast: crate::CastState) -> Option<CastView> {
    let ability = crate::ability_by_id(cast.ability)?;
    Some(CastView {
        ability: cast.ability,
        elapsed: cast.elapsed,
        total: ability.cast.ticks(),
        channel: ability.cast.is_channel(),
    })
}

pub(crate) fn aura_views(auras: &[crate::Aura]) -> Vec<AuraView> {
    auras
        .iter()
        .filter_map(|aura| {
            Some(AuraView {
                ability: aura.ability,
                kind: aura.kind()?,
                remaining: aura.remaining,
                amount: aura.amount,
            })
        })
        .collect()
}

#[cfg(test)]
mod rank_tests {
    use super::*;

    /// Keys order as the records they stand for, and give their unit back.
    #[test]
    fn a_rank_key_orders_as_its_class_distance_and_unit() {
        let radius = u64::from(INTEREST_RADIUS_UNITS.unsigned_abs());
        let units = [
            EntityRef::Player(0),
            EntityRef::Player(7),
            EntityRef::Player(u32::MAX),
            EntityRef::Creature(crate::CreatureId::new(0)),
            EntityRef::Creature(crate::CreatureId::new(u32::MAX)),
            EntityRef::Npc(crate::NpcId::new(3)),
            EntityRef::Minion(crate::MinionId::new(0)),
            EntityRef::Minion(crate::MinionId::new(u32::MAX)),
        ];
        let mut records = Vec::new();
        for class in 0..4u64 {
            for distance in [0, 1, 4_096, radius * radius - 1, radius * radius] {
                for unit in units {
                    records.push((class, distance, unit));
                }
            }
        }
        for &(class, distance, unit) in &records {
            assert_eq!(ranked_unit(rank_key(class, distance, unit)), unit);
        }
        for &a in &records {
            for &b in &records {
                assert_eq!(
                    rank_key(a.0, a.1, a.2).cmp(&rank_key(b.0, b.1, b.2)),
                    a.cmp(&b),
                    "{a:?} against {b:?}"
                );
            }
        }
    }
}
