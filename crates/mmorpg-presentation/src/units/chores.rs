//! What Greyhaven's residents hold on their routines (#904): `content/greyhaven/chores.json`
//! maps each resident's routine activity (its post by day, each errand, the walks home and back)
//! to a chore, a `humanoid-equipment` item on a figure socket with the clips played while it is
//! held. Presentation only: the activity follows from the routine the zone already runs and the
//! projected motion, and nothing here feeds back into the simulation. Both clients draw the
//! held item ([`super::imported::Carry::chore`]); a missing item or clip leaves the hands empty.

use super::imported::{Hand, Held};
use mmorpg_core::{NpcId, NpcRoutine, PostureView, ZoneContent, is_night, time_of_day};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

/// The chore table as authored.
const CHORES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/chores.json"
));

/// One chore: the item held, the socket it rides and the clips played while it is held. A clip
/// left out keeps the ordinary idle or walk.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub struct Chore {
    /// The `humanoid-equipment` entry key, e.g. `equipment.tool.lantern`.
    pub item: &'static str,
    /// The figure's `humanoid-sockets` socket, e.g. `hand_r.carry` or `chest.carry`.
    pub socket: &'static str,
    /// The clip while standing.
    pub idle: Option<&'static str>,
    /// The clip while walking.
    pub walk: Option<&'static str>,
}

impl Chore {
    /// The hand whose fingers close round the item and the grip they take: a staff's shaft on a
    /// `.staff` socket, a handle otherwise; none for a load hugged to the chest.
    #[must_use]
    pub fn grip(self) -> Option<(Hand, Held)> {
        let hand = if self.socket.starts_with("hand_l.") {
            Hand::Left
        } else if self.socket.starts_with("hand_r.") {
            Hand::Right
        } else {
            return None;
        };
        let held = if self.socket.ends_with(".staff") {
            Held::Staff
        } else {
            Held::Weapon
        };
        Some((hand, held))
    }

    /// Whether the item is a `load.*` hugged to the chest (#1073): at run speed it plays the
    /// heavy run under the loaded upper body.
    #[must_use]
    pub fn load(self) -> bool {
        self.item.starts_with("equipment.load.")
    }
}

/// What a routine resident is doing now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Activity {
    /// At its post by day.
    Work,
    /// On the routine's errand of this index: walking out, staying or walking back.
    Errand(usize),
    /// Walking home at dusk or back to work at dawn.
    Commute,
    /// Home for the night.
    Home,
}

impl Activity {
    /// The activity at `time` (ticks since midnight) of a resident on `routine` working at
    /// `work`, moving or not by its projected velocity. Mirrors [`NpcRoutine::placement`]: at
    /// night it walks home or is home; by day it runs an errand within the errand's span,
    /// otherwise it walks back from home or is at work.
    #[must_use]
    pub fn of(routine: &NpcRoutine, work: [i32; 2], time: u32, moving: bool) -> Self {
        if is_night(time) {
            return if moving { Self::Commute } else { Self::Home };
        }
        if let Some(index) = routine.errands.iter().position(|errand| {
            time.checked_sub(errand.leave)
                .is_some_and(|since| since < errand.span(work))
        }) {
            return Self::Errand(index);
        }
        if moving { Self::Commute } else { Self::Work }
    }
}

/// A hunter's chores on its outing (#991): stalking, carrying its catch home and hurt.
#[derive(Debug, Default, Deserialize)]
struct Hunt {
    hunting: Option<&'static str>,
    carrying: Option<&'static str>,
    hurt: Option<&'static str>,
}

/// One resident's day: its chore at work and on each errand, by chore name.
#[derive(Debug, Deserialize)]
struct Day {
    work: Option<&'static str>,
    errands: Vec<Option<&'static str>>,
}

/// The chore table: chores by name, the walks' chore and each resident's day by NPC name.
#[derive(Debug, Deserialize)]
pub struct Chores {
    chores: BTreeMap<&'static str, Chore>,
    night: Option<&'static str>,
    /// What a hunter holds on its outing (#991), by its projected posture.
    #[serde(default)]
    hunt: Hunt,
    residents: BTreeMap<&'static str, Day>,
}

impl Chores {
    /// The authored table, parsed once, with the days of the migrated settlements' people
    /// (#1655), which their settlement files resolve
    /// ([`mmorpg_greyhaven::greyhaven_vale::settlement_model`]).
    ///
    /// # Panics
    /// When `content/greyhaven/chores.json` does not parse, or gives a settlement person a row
    /// too: two equally authoritative days for one resident.
    #[must_use]
    pub fn get() -> &'static Self {
        static CHORES_TABLE: OnceLock<Chores> = OnceLock::new();
        CHORES_TABLE.get_or_init(|| {
            let mut table: Self =
                serde_json::from_str(CHORES).expect("chores.json is resident-chores-v1");
            for person in mmorpg_greyhaven::greyhaven_vale::settlement_model::committed().people() {
                let day = Day {
                    work: person.work.as_ref().map(|chore| chore.value.as_str()),
                    errands: person.errand_chores(),
                };
                let name = person.name.as_str();
                assert!(
                    table.residents.insert(name, day).is_none(),
                    "chores.json gives {name} a row, but its settlement file sets its day"
                );
            }
            // Isendale's people (#2118): their site files set their days.
            for person in mmorpg_greyhaven::isendale::chores() {
                let name: &'static str = person.name.leak();
                let day = Day {
                    work: person.work.map(|chore| &*chore.leak()),
                    errands: person
                        .errands
                        .into_iter()
                        .map(|errand| errand.map(|chore| &*chore.leak()))
                        .collect(),
                };
                assert!(
                    table.residents.insert(name, day).is_none(),
                    "chores.json gives {name} a row, but its site file sets its day"
                );
            }
            table
        })
    }

    /// What a player carrying `load` holds (#1077): the table's chore of that `load.*` item, so
    /// it plays the loaded walk and, at run speed, the heavy run with the loaded upper body.
    #[must_use]
    pub fn load(&self, load: mmorpg_core::LoadKind) -> Option<Chore> {
        self.chores
            .values()
            .copied()
            .find(|chore| chore.item == load.item())
    }

    /// The chore the resident named `name` holds while doing `activity`, if any.
    #[must_use]
    pub fn of(&self, name: &str, activity: Activity) -> Option<Chore> {
        let day = self.residents.get(name)?;
        let chore = match activity {
            Activity::Work => day.work,
            Activity::Errand(index) => day.errands.get(index).copied().flatten(),
            Activity::Commute => self.night,
            Activity::Home => None,
        }?;
        self.chores.get(chore).copied()
    }

    /// What a hunter in `posture` holds on its outing (#991), or `None` off it: the posture
    /// then leaves the routine's chore in place.
    #[must_use]
    pub fn hunting(&self, posture: PostureView) -> Option<Option<Chore>> {
        let chore = match posture {
            PostureView::Hunting => self.hunt.hunting,
            PostureView::Carrying => self.hunt.carrying,
            PostureView::Hurt => self.hunt.hurt,
            // A merchant pushing its handcart (#992) keeps both hands on the shafts.
            PostureView::Hauling => return Some(None),
            PostureView::Free
            | PostureView::Sitting
            | PostureView::Asleep
            | PostureView::Waking => return None,
        };
        Some(chore.and_then(|chore| self.chores.get(chore).copied()))
    }

    /// Every chore of the authored table, for a client that loads the items ahead, without the
    /// settlements' days (#1919): those [`Chores::get`] resolves from the zone's terrain, which a
    /// client listing the items ahead (the selection screen's equipment tables) must not build
    /// before the world-build worker seeds it.
    ///
    /// # Panics
    /// When `content/greyhaven/chores.json` does not parse.
    pub fn authored_items() -> impl Iterator<Item = &'static Chore> {
        static AUTHORED: OnceLock<Chores> = OnceLock::new();
        AUTHORED
            .get_or_init(|| {
                serde_json::from_str(CHORES).expect("chores.json is resident-chores-v1")
            })
            .chores
            .values()
    }

    /// The chore NPC `npc` of `content` holds at zone `tick`, moving or not: none for an NPC
    /// without a routine or a day in the table.
    #[must_use]
    pub fn resident(
        &self,
        content: &ZoneContent,
        npc: NpcId,
        tick: u64,
        moving: bool,
    ) -> Option<Chore> {
        let definition = content.npc(npc)?;
        let routine = content.routine(npc)?;
        let activity = Activity::of(routine, definition.position, time_of_day(tick), moving);
        self.of(&definition.name, activity)
    }
}

#[cfg(test)]
mod tests {
    use super::{Activity, Chores};
    use mmorpg_core::{DAWN, DUSK, HOUR_TICKS};

    #[test]
    fn the_authored_items_are_the_whole_tables_items() {
        // #1919: the equipment tables list them without the settlements' days.
        let authored: Vec<_> = Chores::authored_items().collect();
        let resolved: Vec<_> = Chores::get().chores.values().collect();
        assert_eq!(authored, resolved);
    }

    #[test]
    fn routine_activities_map_to_their_items_and_sockets() {
        let chores = Chores::get();
        let item = |name: &str, activity| chores.of(name, activity).map(|c| (c.item, c.socket));
        // A lantern walking home after dusk, a bucket to the well, a tankard at the inn, a
        // washing basket against the chest, a broom at work, and empty hands at home.
        assert_eq!(
            item("Weaver Lysa Reed", Activity::Commute),
            Some(("equipment.tool.lantern", "hand_r.carry"))
        );
        assert_eq!(
            item("Weaver Lysa Reed", Activity::Errand(0)),
            Some(("equipment.tool.bucket", "hand_r.carry"))
        );
        assert_eq!(
            item("Peddler Rowan", Activity::Errand(1)),
            Some(("equipment.tool.tankard", "hand_r.carry"))
        );
        assert_eq!(
            item("Washer Elin", Activity::Errand(0)),
            Some(("equipment.load.basket-large", "chest.carry"))
        );
        assert_eq!(
            chores.of("Old Maud", Activity::Work).and_then(|c| c.idle),
            Some("Sweep_Loop")
        );
        assert_eq!(item("Weaver Lysa Reed", Activity::Work), None);
        assert_eq!(item("Weaver Lysa Reed", Activity::Home), None);
        assert_eq!(item("Greyhaven Guard", Activity::Commute), None);

        // Every resident in the table is a routine NPC of a terrain zone with one entry per
        // authored errand, and every chore it names exists.
        let zones = mmorpg_greyhaven::terrain_zone::TerrainZone::ALL.map(|zone| zone.content());
        for (name, day) in &chores.residents {
            let routine = zones
                .iter()
                .find_map(|content| {
                    let npc = content.npcs().iter().find(|npc| npc.name == *name)?;
                    content.routine(npc.id)
                })
                .unwrap_or_else(|| panic!("{name} is an NPC with a routine"));
            assert_eq!(day.errands.len(), routine.errands.len(), "{name}'s errands");
            for chore in day.errands.iter().chain([&day.work]).flatten() {
                assert!(chores.chores.contains_key(chore), "{name}'s chore {chore}");
            }
        }
        assert!(
            chores
                .night
                .is_none_or(|night| chores.chores.contains_key(night))
        );

        // The routine's clock picks the activity: Lysa's well errand by day, the walk at dusk,
        // home after it and at work otherwise.
        let content = mmorpg_greyhaven::greyhaven_vale::content();
        let lysa = content
            .npcs()
            .iter()
            .find(|npc| npc.name == "Weaver Lysa Reed")
            .expect("Lysa");
        let routine = content.routine(lysa.id).expect("Lysa's routine");
        let leave = routine.errands[0].leave;
        let at = |time, moving| Activity::of(routine, lysa.position, time, moving);
        assert_eq!(at(leave + 10, true), Activity::Errand(0));
        assert_eq!(at(DUSK + 10, true), Activity::Commute);
        assert_eq!(at(DUSK + HOUR_TICKS, false), Activity::Home);
        assert_eq!(at(DAWN + 10, true), Activity::Commute);
        assert_eq!(at(leave - 10, false), Activity::Work);
    }
}
