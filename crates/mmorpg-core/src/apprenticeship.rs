//! Greyhaven's trainer-taught techniques. Permanent knowledge is keyed by catalog ID.
//! An active lesson lends its technique only to its own encounter.
//!
//! This module is Greyhaven-bound quest policy, not a generic rule (#1575): its quest, NPC and
//! creature IDs, the guard's and the raid's positions and [`TECHNIQUES`] are handles into
//! Greyhaven's quests (`content/greyhaven/quests/the-apprenticeship.json`) and spawns, and its
//! drills are the named behaviours (hooks) those quests' objectives name. Loading Greyhaven's
//! quests checks each quest and NPC handle by name, and loading its spawns checks the wounded road
//! guard stands at [`GUARD_AT`]. A second region's trainers would need these handles per zone.
use std::collections::BTreeSet;

use crate::ability::ids;
use crate::{
    AbilityId, CreatureId, EntityRef, NpcId, PlayerClass, PlayerId, QuestId, QuestObjective,
    ZoneSimulation,
};

/// One authoritative outcome in a trainer's exercise: a named behaviour quests reference as the
/// hook `apprenticeship.<name>` (#1607).
#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::VariantArray)]
#[repr(u8)]
pub enum Drill {
    BuildRage = 1,
    HeroicStrike,
    SilenceHorn,
    BreakPatrol,
    TakeBlow,
    Rally,
    Leap,
    Cleave,
}

pub const SOLDIERS_DISCIPLINE: QuestId = QuestId::new(101);
pub const SILENCE_THE_HORN: QuestId = QuestId::new(102);
pub const BROKEN_PATROL: QuestId = QuestId::new(103);
pub const STAND_YOUR_GROUND: QuestId = QuestId::new(104);
pub const WARDENS_OATH: QuestId = QuestId::new(105);

pub const YARD_MASTER: NpcId = NpcId::new(72);
pub const ROAD_GUARD: NpcId = NpcId::new(73);
pub const SPARRING_PARTNER: CreatureId = CreatureId::new(3_400);
pub const SCOUT: CreatureId = CreatureId::new(3_401);
pub const REINFORCEMENT: CreatureId = CreatureId::new(3_402);
pub const ROAD_RAIDER: CreatureId = CreatureId::new(3_403);
pub const FARM_RAIDERS: [CreatureId; 2] = [CreatureId::new(3_404), CreatureId::new(3_405)];
pub const GUARD_AT: [i32; 2] = [4_000, 2_130];
pub const RAID_AT: [i32; 2] = [4_130, 2_000];
/// Cleave's steward and foes: Fenford's carter on the south bank and the crossing's raiders, two
/// bandits from the south bank's reeds and one down the north-east bank
/// ([`crate::greyhaven_vale::fenford`] names them by these IDs).
pub const CARTER_ALDO: NpcId = NpcId::new(64);
pub const REED_BANDITS: [CreatureId; 2] = [CreatureId::new(2_960), CreatureId::new(2_961)];
pub const BANK_BANDIT: CreatureId = CreatureId::new(2_962);

impl Drill {
    /// Its hook name, after `apprenticeship.`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::BuildRage => "build_rage",
            Self::HeroicStrike => "heroic_strike",
            Self::SilenceHorn => "silence_horn",
            Self::BreakPatrol => "break_patrol",
            Self::TakeBlow => "take_blow",
            Self::Rally => "rally",
            Self::Leap => "leap",
            Self::Cleave => "cleave",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BuildRage => "Build Rage with an ordinary hit on the courtyard sparring partner",
            Self::HeroicStrike => "Land Heroic Strike on the courtyard sparring partner",
            Self::SilenceHorn => "Interrupt the east gate scout's Signal Horn with Shield Bash",
            Self::BreakPatrol => {
                "Charge east from at least 8 m and drive the raider beyond 3 m from the wounded guard"
            }
            Self::TakeBlow => "Take a raider's blow at Millbrook Farm",
            Self::Rally => "Recover health with Rallying Cry in the farm fight",
            Self::Leap => "Land Heroic Leap among both farm raiders",
            Self::Cleave => "Strike two of the carter's ambushers with one Cleave",
        }
    }

    #[must_use]
    pub const fn technique(self) -> Option<AbilityId> {
        match self {
            Self::BuildRage | Self::TakeBlow => None,
            Self::HeroicStrike => Some(ids::HEROIC_STRIKE),
            Self::SilenceHorn => Some(ids::SHIELD_BASH),
            Self::BreakPatrol => Some(ids::CHARGE),
            Self::Rally => Some(ids::RALLYING_CRY),
            Self::Leap => Some(ids::HEROIC_LEAP),
            Self::Cleave => Some(ids::CLEAVE),
        }
    }

    #[must_use]
    pub const fn steward(self) -> NpcId {
        match self {
            Self::BuildRage | Self::HeroicStrike => YARD_MASTER,
            Self::SilenceHorn => NpcId::new(9),
            Self::BreakPatrol => ROAD_GUARD,
            Self::TakeBlow | Self::Rally | Self::Leap => NpcId::new(4),
            Self::Cleave => CARTER_ALDO,
        }
    }

    const fn quest(self) -> QuestId {
        match self {
            Self::BuildRage | Self::HeroicStrike => SOLDIERS_DISCIPLINE,
            Self::SilenceHorn => SILENCE_THE_HORN,
            Self::BreakPatrol => BROKEN_PATROL,
            Self::TakeBlow | Self::Rally | Self::Leap => STAND_YOUR_GROUND,
            Self::Cleave => WARDENS_OATH,
        }
    }

    fn foes(self) -> &'static [CreatureId] {
        match self {
            Self::BuildRage | Self::HeroicStrike => &[SPARRING_PARTNER],
            Self::SilenceHorn => &[SCOUT, REINFORCEMENT],
            Self::BreakPatrol => &[ROAD_RAIDER],
            Self::TakeBlow | Self::Rally | Self::Leap => &FARM_RAIDERS,
            Self::Cleave => &[REED_BANDITS[0], REED_BANDITS[1], BANK_BANDIT],
        }
    }

    pub(crate) fn target(self, unit: EntityRef) -> bool {
        matches!(unit, EntityRef::Creature(id) if self.foes().contains(&id))
    }
}

/// The IDs once supplied by the Warden's active class repertoire, frozen at migration.
/// The six bit positions identify these techniques only in the compact viewer readout.
pub const TECHNIQUES: [(AbilityId, QuestId); 6] = [
    (ids::HEROIC_STRIKE, SOLDIERS_DISCIPLINE),
    (ids::SHIELD_BASH, SILENCE_THE_HORN),
    (ids::CHARGE, BROKEN_PATROL),
    (ids::RALLYING_CRY, STAND_YOUR_GROUND),
    (ids::HEROIC_LEAP, STAND_YOUR_GROUND),
    (ids::CLEAVE, WARDENS_OATH),
];

#[must_use]
pub fn trainer(id: AbilityId) -> Option<(u8, QuestId)> {
    TECHNIQUES
        .iter()
        .enumerate()
        .find_map(|(index, &(ability, quest))| (ability == id).then_some((1 << index, quest)))
}

#[must_use]
pub fn previously_taught(class: PlayerClass, level: u8) -> BTreeSet<AbilityId> {
    if class != PlayerClass::Warden {
        return BTreeSet::new();
    }
    [
        (ids::HEROIC_STRIKE, 1),
        (ids::SHIELD_BASH, 2),
        (ids::CHARGE, 3),
        (ids::RALLYING_CRY, 4),
        (ids::HEROIC_LEAP, 4),
        (ids::CLEAVE, 6),
    ]
    .into_iter()
    .filter_map(|(id, legacy_level)| {
        (level >= legacy_level && crate::ability::learned(class, u8::MAX, id).is_some())
            .then_some(id)
    })
    .collect()
}

impl crate::Quest {
    pub fn techniques(&self) -> impl Iterator<Item = AbilityId> + '_ {
        self.objectives
            .iter()
            .filter_map(|objective| match objective {
                QuestObjective::Drill { drill } => drill.technique(),
                _ => None,
            })
    }

    #[must_use]
    pub fn open_to(&self, class: Option<PlayerClass>, level: u8) -> bool {
        self.techniques().all(|id| {
            class.is_some_and(|class| crate::ability::learned(class, level, id).is_some())
        })
    }
}

impl ZoneSimulation {
    pub(crate) fn open_drill(&self, player: PlayerId, quest: QuestId) -> Option<Drill> {
        let p = self.players.get(&player)?;
        let definition = self.content.quest(quest)?;
        let progress =
            crate::quest::progress(definition, p.quests.entry(quest)?, &p.inventory, *p.depths);
        let (objective, _) = definition
            .objectives
            .iter()
            .zip(progress)
            .find(|(objective, count)| *count < objective.required())?;
        match objective {
            QuestObjective::Drill { drill } => Some(*drill),
            _ => None,
        }
    }

    fn in_exercise(&self, id: PlayerId, drill: Drill) -> bool {
        self.at_exercise(id, drill)
            && drill.foes().iter().any(|id| {
                self.creatures
                    .get(id)
                    .is_some_and(|creature| creature.is_alive())
            })
    }

    fn at_exercise(&self, id: PlayerId, drill: Drill) -> bool {
        let Ok(at) = self.player_position(id) else {
            return false;
        };
        if drill == Drill::Cleave {
            return self
                .crossing_run(drill.steward())
                .is_some_and(|run| run.rests_until == 0)
                && self
                    .npc_feet(drill.steward())
                    .is_some_and(|pos| crate::reach::within_xz([at.x, at.z], pos, 1600));
        }
        let Some(spawn) = self.content.creature_spawn(drill.foes()[0]) else {
            return false;
        };
        crate::reach::within_xz([at.x, at.z], spawn.position, 1600)
    }

    /// The projection and both cast paths ask the same authority for a technique's status.
    pub(crate) fn technique_access(&self, player: PlayerId, ability: AbilityId) -> Access {
        let Some((_, quest)) = trainer(ability) else {
            return Access::Known;
        };
        if self.content.log_quest(quest).is_none()
            || self
                .players
                .get(&player)
                .is_some_and(|p| p.quests.taught.contains(&ability))
        {
            return Access::Known;
        }
        if let Some(drill) = self.open_drill(player, quest)
            && drill.technique() == Some(ability)
            && self.in_exercise(player, drill)
        {
            return Access::Exercise(drill);
        }
        Access::Locked
    }

    /// A valid Rallying Cry keeps its remaining pulses during the farm exercise, even after
    /// the first effective pulse advances the objective to Heroic Leap.
    pub(crate) fn rally_can_heal(&self, player: PlayerId) -> bool {
        self.technique_access(player, ids::RALLYING_CRY) != Access::Locked
            || (self
                .players
                .get(&player)
                .is_some_and(|p| p.quests.entry(STAND_YOUR_GROUND).is_some())
                && self.in_exercise(player, Drill::Rally))
    }

    pub(crate) fn trainer_view(&self, player: PlayerId, checked: &mut usize) -> [u8; 2] {
        let mut masks = [0; 2];
        if self
            .players
            .get(&player)
            .and_then(|p| p.class)
            .is_some_and(|choice| choice.class == PlayerClass::Warden)
        {
            for (index, &(ability, _)) in TECHNIQUES.iter().enumerate() {
                *checked += 1;
                match self.technique_access(player, ability) {
                    Access::Known => {}
                    Access::Locked => masks[0] |= 1 << index,
                    Access::Exercise(_) => masks[1] |= 1 << index,
                }
            }
        }
        masks
    }

    /// The courtyard partner is a practice opponent, not a hostile creature (#1584). It fights
    /// only recruits still in the lesson on its exercise ground. A recruit whose drills against
    /// it are done, or who walks off that ground, drops off its threat table; with nobody left
    /// it stands down and walks back to its post the ordinary way, and the recruit's combat
    /// lingers out as after any fight. Real hostile creatures keep their leash and threat rules.
    pub(crate) fn release_sparring(&mut self) {
        // One lookup a tick, and its threat table only while the partner lives (`sparring-release`).
        self.tick_work.sparring_lookups += 1;
        let Some(partner) = self.creatures.get(&SPARRING_PARTNER) else {
            return;
        };
        if !partner.is_alive() {
            return;
        }
        self.tick_work.sparring_threat_scanned += partner.threat.len();
        let ended: Vec<EntityRef> = partner
            .threat
            .iter()
            .map(|entry| entry.entity)
            .filter(|&unit| !self.sparring(unit))
            .collect();
        if ended.is_empty() {
            return;
        }
        if let Some(partner) = self.creatures.get_mut(&SPARRING_PARTNER) {
            for unit in ended {
                crate::creature::forget_departed(&mut partner.threat, &mut partner.cast, unit);
            }
        }
    }

    /// Whether `unit` (a recruit, or a recruit's minion) is still in the courtyard lesson.
    fn sparring(&self, unit: EntityRef) -> bool {
        let player = match unit {
            EntityRef::Player(player) => player,
            EntityRef::Minion(id) => match self.minions.get(&id) {
                Some(minion) => minion.summoner,
                None => return false,
            },
            _ => return false,
        };
        matches!(
            self.open_drill(player, SOLDIERS_DISCIPLINE),
            Some(drill @ (Drill::BuildRage | Drill::HeroicStrike)) if self.at_exercise(player, drill)
        )
    }

    pub(crate) fn try_drill(&mut self, player: PlayerId, drill: Drill) {
        if !self.at_exercise(player, drill) {
            return;
        }
        let quest = drill.quest();
        if self.open_drill(player, quest) != Some(drill) {
            return;
        }
        let Some(index) = self.content.quest(quest).and_then(|q| {
            q.objectives
                .iter()
                .position(|o| *o == (QuestObjective::Drill { drill }))
        }) else {
            return;
        };
        self.advance_objective(player, quest, index);
    }

    pub(crate) fn begin_drill(
        &mut self,
        player: PlayerId,
        drill: Drill,
    ) -> Result<bool, crate::ZoneError> {
        if drill == Drill::Cleave {
            return Ok(self.begin_crossing(drill.steward()));
        }
        // A failed horn or a displaced raider can be tried again by talking to the steward.
        // Leave another player's ongoing fight alone. A restart is a new creature life.
        let reset = match drill {
            Drill::SilenceHorn => !self.signal_partner_waits(SCOUT),
            Drill::BreakPatrol => self
                .unit_position(EntityRef::Creature(ROAD_RAIDER))
                .is_ok_and(|[x, _, z]| !crate::reach::within_xz([x, z], GUARD_AT, 220)),
            _ => false,
        } && drill.foes().iter().all(|id| {
            self.creatures.get(id).is_none_or(|creature| {
                creature
                    .threat
                    .iter()
                    .all(|threat| threat.entity == EntityRef::Player(player))
            })
        });
        for &foe in drill.foes() {
            if reset && self.creatures.get(&foe).is_some_and(|c| c.is_alive()) {
                self.stand_down(foe, self.tick)?;
            }
            if self.creatures.get(&foe).is_some_and(|c| !c.is_alive()) {
                self.spawn_creature(foe)?;
            }
        }
        Ok(true)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Known,
    Locked,
    Exercise(Drill),
}

impl Access {
    pub(crate) fn permits(self, target: EntityRef) -> bool {
        match self {
            Self::Known => true,
            Self::Exercise(Drill::SilenceHorn) => target == EntityRef::Creature(SCOUT),
            Self::Exercise(drill) => drill.target(target),
            Self::Locked => false,
        }
    }
}

pub(crate) fn spawns() -> impl Iterator<Item = crate::CreatureSpawn> {
    use crate::greyhaven_vale::units::templates::{
        HORN_SCOUT, PATROL_RAIDER, REDBRAND_BANDIT, YARD_PARTNER,
    };
    [
        (SPARRING_PARTNER, YARD_PARTNER, [-530, 920], 1),
        (SCOUT, HORN_SCOUT, [3550, 2380], 2),
        (REINFORCEMENT, HORN_SCOUT, [4200, 100], 2),
        (ROAD_RAIDER, PATROL_RAIDER, RAID_AT, 3),
        (FARM_RAIDERS[0], REDBRAND_BANDIT, [6440, 3420], 4),
        (FARM_RAIDERS[1], REDBRAND_BANDIT, [6680, 3420], 4),
    ]
    .into_iter()
    .map(|(id, template, position, level)| crate::CreatureSpawn {
        id,
        template,
        position,
        facing: crate::trig::facing::WEST,
        wander_radius: 0,
        levels: Some([level, level]),
    })
}

/// A lesson opponent waiting off the map until a recruit starts that encounter.
#[must_use]
pub fn reserved(content: &crate::ZoneContent, id: CreatureId) -> bool {
    (SPARRING_PARTNER..=FARM_RAIDERS[1]).contains(&id) && content.npc(YARD_MASTER).is_some()
}
