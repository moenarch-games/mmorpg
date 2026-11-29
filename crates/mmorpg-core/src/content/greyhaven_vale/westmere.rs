//! Westmere Tarn (#1019, slice 7): Fisher Brann's stories round his lodge on the tarn's eastern
//! shore.
//!
//! - **The nets**: one of Brann's nets hangs cut on its drying frame by the shore; the other is
//!   still caught on his stake in the shallows north of the jetty, bitten through. Its lead weight
//!   lies on the tarn's deep bed some fifty paces out, where a diver needs held breath and the
//!   tarn's lurkers keep.
//! - **Old Tarnjaw**: the great lurker that bit the net rises only for Brann's gut-baited lure cast
//!   at the stake where the Westmere Beck runs into the tarn ([`crate::Lure::rises`]). It comes up
//!   out of the deep water south of the stake for the caster, and sinks back out of the world if
//!   it loses its fight.
//! - **The lookout rock**: a climbable grey rock on the foothills' shoulder 16 m east of the Crown
//!   Track, where the woods give way to the Crown Foothills. Its crown is about 7 m up, so it is
//!   reached only by climbing; the sketch of the track is made there.
//! - **Dunn the angler**: he left the water at the north shore, sheltered at a cold fire up the
//!   beck's east side and lost his way higher up in the woods. He stands there, hurt, until a
//!   player leads him home to the lodge.
//! - **Drifter Ivo**: a stranger warming himself at the lodge's fire. He is wary of everyone: he
//!   tells where the net-cutters hide their stash only to a character the hunters trust (one who
//!   turned in *Southwood Hunt*) or one a party mate he trusts speaks for. The stash, under the
//!   alders on the outflow's north bank, can also be found without him.
//! - **The lodge at night**: the lodge is a third quest defence site ([`crate::RaidSite`]) that
//!   only *The Tarn's Quiet Night*'s defence raids, and only from dusk to dawn
//!   ([`crate::RaidSite::night_only`]). Redbrands stand up on the Crown Track north of the lodge
//!   and on the Westmere Road east of it and walk to the lodge's north and east walls. Netmender
//!   Gerda and Lodge Hand Orm stand by the lodge; one must stand. Survivors withdraw up the Crown
//!   Track. Afterwards the drying nets and the well's windlass are mended.
//!
//! The nets, the weight, the stake, the rock's crown, Dunn's creel and fire and the stash are
//! evidence spots in `content/greyhaven/quests.json`; the rock and the stakes are world dressing
//! in `content/greyhaven/dressing/evidence.json`, the rock's collision generated from its art.

use crate::content::CreatureSpawn;
use crate::{AidKind, AidTask, Civilian, CreatureId, Lure, Npc, NpcId, NpcRole, RaidSite};

use super::quests::{BECK_MOUTH_STAKE, FISHER, TARN_LURE};
use super::raid::{ApproachRow, raid_approaches, staged_raiders};
use super::units::templates::OLD_TARNJAW;

/// Dunn the angler, lost in the woods up the beck; Drifter Ivo at the lodge's fire; the two lodge
/// hands who stand by the lodge in its night watch.
pub const ANGLER_DUNN: NpcId = NpcId::new(66);
pub const DRIFTER_IVO: NpcId = NpcId::new(67);
pub const NETMENDER_GERDA: NpcId = NpcId::new(68);
pub const LODGE_HAND_ORM: NpcId = NpcId::new(69);

/// Old Tarnjaw: reserved in the deep water south of the beck mouth's stake until the lure raises
/// it.
pub const TARNJAW: CreatureId = CreatureId::new(2_970);
/// The lodge's raiders' spawn IDs.
pub const RAIDER_IDS: std::ops::RangeInclusive<u32> = 2_980..=2_991;

/// Westmere Lodge's hall, the lodge's first settlement structure (a raid site's objective).
pub const LODGE: u32 = *super::ids::SETTLEMENTS.start() + 28;
/// The lodge's collider footprint, `[min, max]` XZ.
const LODGE_FOOTPRINT: [[i32; 2]; 2] = [[-64_850, 3_450], [-63_950, 4_150]];
/// What a lodge hand can take, as the granary hands.
pub const HAND_HEALTH: u32 = 240;

use crate::trig::facing::{EAST, NORTH, SOUTH, WEST};

/// `(id, name, level, feet XZ, facing)`: Dunn facing down the slope toward the tarn, Ivo at the fire
/// facing the lodge, Gerda by the lodge's south-west corner and Orm by its south door.
#[rustfmt::skip]
const PEOPLE: [(NpcId, &str, u8, [i32; 2], u16); 4] = [
    (ANGLER_DUNN, "Angler Dunn", 2, [-77_600, -22_000], SOUTH),
    (DRIFTER_IVO, "Drifter Ivo", 4, [-66_900, 6_200], EAST),
    (NETMENDER_GERDA, "Netmender Gerda", 2, [-65_000, 4_300], NORTH),
    (LODGE_HAND_ORM, "Lodge Hand Orm", 2, [-64_200, 5_300], NORTH),
];

/// Dunn, Ivo and the lodge hands: residents without routines.
#[must_use]
pub fn npcs() -> Vec<Npc> {
    PEOPLE
        .iter()
        .map(|&(id, name, level, position, facing)| Npc {
            id,
            name: name.to_owned(),
            role: NpcRole::Resident,
            level,
            position,
            facing,
        })
        .collect()
}

#[rustfmt::skip]
const APPROACHES: [ApproachRow; 2] = [
    // North: in a clearing by the Crown Track's first rise, out of the lodge's sight, then down
    // the slope to the lodge's north wall.
    (2_980, [-59_600, -400], [120, 0], WEST, &[[-61_500, 0], [-63_500, 2_600], [-64_400, 3_350]], [110, 0], &[[-61_500, 0]]),
    // East: on the Westmere Road east of the lodge, then west along it to the lodge's east
    // wall.
    (2_986, [-60_000, 9_100], [0, 120], WEST, &[[-61_000, 6_500], [-63_850, 3_800]], [0, 110], &[[-61_000, 6_500]]),
];

/// From the lodge up the slope and the Crown Track, last point the track's bend into the woods
/// where survivors gather before they leave.
#[rustfmt::skip]
const RETREAT: [[i32; 2]; 3] = [
    [-61_500, 0],
    [-60_000, -4_000],
    [-64_000, -13_000],
];

/// The reserved raiders' content spawns at their staging slots, and Old Tarnjaw in the deep water
/// 21 m south of the beck mouth's stake.
pub(super) fn spawns() -> Vec<CreatureSpawn> {
    staged_raiders(&APPROACHES)
        .into_iter()
        .chain([CreatureSpawn {
            id: TARNJAW,
            template: OLD_TARNJAW,
            position: [-80_200, -200],
            facing: NORTH,
            wander_radius: 0,
            levels: Some([4, 4]),
        }])
        .collect()
}

/// Brann's lure cast at the beck mouth's stake turns Old Tarnjaw toward it and raises it.
#[must_use]
pub fn lures() -> Vec<Lure> {
    vec![Lure {
        spot: BECK_MOUTH_STAKE,
        item: TARN_LURE,
        template: OLD_TARNJAW,
        rises: Some(TARNJAW),
    }]
}

/// The lodge as a night-only quest defence site: Brann starts its watch after dusk, the lodge hands
/// stand by it, and a defence leaves the drying nets and the well's windlass to mend.
#[must_use]
pub fn site() -> RaidSite {
    RaidSite {
        name: "Westmere Lodge".to_owned(),
        objective: LODGE,
        footprint: LODGE_FOOTPRINT,
        approaches: raid_approaches(&APPROACHES),
        retreat: RETREAT.to_vec(),
        camp_spread: [0, 100],
        aid: vec![
            AidTask {
                kind: AidKind::MendBreach,
                at: [-69_950, 4_000],
            },
            AidTask {
                kind: AidKind::MendBreach,
                at: [-65_500, 6_700],
            },
        ],
        // No night raid comes here, so nothing is forewarned or braced: the tracks and the
        // lookout are only ever the night raid target's.
        tracks: RETREAT[0],
        lookout: NETMENDER_GERDA,
        braces: Vec::new(),
        civilians: PEOPLE[2..]
            .iter()
            .map(|&(npc, _, _, at, _)| Civilian {
                npc,
                at,
                health: HAND_HEALTH,
            })
            .collect(),
        steward: Some(FISHER),
        night_only: true,
    }
}
