//! Greyhaven's trainer-taught techniques. Permanent knowledge is keyed by catalog ID.
//! An active lesson lends its technique only to its own encounter.
use std::collections::BTreeSet;

use crate::ability::ids;
use crate::{AbilityId, CreatureId, EntityRef, NpcId, PlayerClass, PlayerId, QuestId, QuestObjective, ZoneSimulation};

/// One authoritative outcome in a trainer's exercise, authored in the quest catalog.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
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

pub const YARD_MASTER: NpcId = NpcId::new(72);
pub const ROAD_GUARD: NpcId = NpcId::new(73);
pub const SPARRING_PARTNER: CreatureId = CreatureId::new(3100);
pub const SCOUT: CreatureId = CreatureId::new(3101);
pub const REINFORCEMENT: CreatureId = CreatureId::new(3102);
pub const ROAD_RAIDER: CreatureId = CreatureId::new(3103);
pub const FARM_RAIDERS: [CreatureId; 2] = [CreatureId::new(3104), CreatureId::new(3105)];
pub const GUARD_AT: [i32; 2] = [4_000, 2_000];
pub const RAID_AT: [i32; 2] = [4_130, 2_000];

impl Drill {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BuildRage => "Build Rage with an ordinary hit on the courtyard sparring partner",
            Self::HeroicStrike => "Land Heroic Strike on the courtyard sparring partner",
            Self::SilenceHorn => "Interrupt the east gate scout's Signal Horn with Shield Bash",
            Self::BreakPatrol => "Charge east from at least 8 m and drive the raider beyond 3 m from the wounded guard",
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
            Self::Cleave => crate::greyhaven_vale::fenford::CARTER_ALDO,
        }
    }

    fn foes(self) -> &'static [CreatureId] {
        match self {
            Self::BuildRage | Self::HeroicStrike => &[SPARRING_PARTNER],
            Self::SilenceHorn => &[SCOUT, REINFORCEMENT],
            Self::BreakPatrol => &[ROAD_RAIDER],
            Self::TakeBlow | Self::Rally | Self::Leap => &FARM_RAIDERS,
            Self::Cleave => &[
                crate::greyhaven_vale::fenford::REED_BANDITS[0],
                crate::greyhaven_vale::fenford::REED_BANDITS[1],
                crate::greyhaven_vale::fenford::BANK_BANDIT,
            ],
        }
    }

    fn target(self, unit: EntityRef) -> bool {
        matches!(unit, EntityRef::Creature(id) if self.foes().contains(&id))
    }
}

/// The IDs once supplied by the Warden's active class repertoire, frozen at migration.
/// The six bit positions identify these techniques only in the compact viewer readout.
pub const TECHNIQUES: [(AbilityId, QuestId); 6] = [
    (ids::HEROIC_STRIKE, QuestId::new(87)),
    (ids::SHIELD_BASH, QuestId::new(88)),
    (ids::CHARGE, QuestId::new(89)),
    (ids::RALLYING_CRY, QuestId::new(90)),
    (ids::HEROIC_LEAP, QuestId::new(90)),
    (ids::CLEAVE, QuestId::new(91)),
];

#[must_use]
pub fn trainer(id: AbilityId) -> Option<(u8, QuestId)> {
    TECHNIQUES.iter().enumerate().find_map(|(index, &(ability, quest))|
        (ability == id).then_some((1 << index, quest)))
}

#[must_use]
pub fn previously_taught(class: PlayerClass, level: u8) -> BTreeSet<AbilityId> {
    TECHNIQUES.iter().filter_map(|&(id, _)| crate::ability::learned(class, level, id).map(|_| id)).collect()
}

impl crate::Quest {
    pub fn techniques(&self) -> impl Iterator<Item = AbilityId> + '_ {
        self.objectives.iter().filter_map(|objective| match objective {
            QuestObjective::Drill { drill } => drill.technique(),
            _ => None,
        })
    }

    #[must_use]
    pub fn open_to(&self, class: Option<PlayerClass>, level: u8) -> bool {
        self.techniques().all(|id| class.is_some_and(|class| crate::ability::learned(class, level, id).is_some()))
    }
}

impl ZoneSimulation {
    fn open_drill(&self, player: PlayerId, quest: QuestId) -> Option<Drill> {
        let p = self.players.get(&player)?;
        let definition = self.content.quest(quest)?;
        let progress = crate::quest::progress(definition, p.quests.entry(quest)?, &p.inventory, *p.depths);
        let (objective, _) = definition.objectives.iter().zip(progress).find(|(objective, count)| *count < objective.required())?;
        match objective {
            QuestObjective::Drill { drill } => Some(*drill),
            _ => None,
        }
    }

    fn in_exercise(&self, id: PlayerId, drill: Drill) -> bool {
        let Ok(at) = self.player_position(id) else { return false };
        if drill == Drill::Cleave {
            return self.crossing_run(drill.steward()).is_some_and(|run| run.rests_until == 0)
                && self.npc_feet(drill.steward()).is_some_and(|pos| crate::reach::within_xz([at.x, at.z], pos, 1600));
        }
        let Some(spawn) = self.content.creature_spawn(drill.foes()[0]) else { return false };
        self.creatures.get(&spawn.id).is_some_and(|creature| creature.is_alive())
            && crate::reach::within_xz([at.x, at.z], spawn.position, 1600)
    }

    /// The projection and both cast paths ask the same authority for a technique's status.
    pub(crate) fn technique_access(&self, player: PlayerId, ability: AbilityId) -> Access {
        let Some((_, quest)) = trainer(ability) else { return Access::Known };
        if self.content.log_quest(quest).is_none() || self.players.get(&player).is_some_and(|p| p.quests.taught.contains(&ability)) {
            return Access::Known;
        }
        if let Some(drill) = self.open_drill(player, quest)
            && drill.technique() == Some(ability)
            && self.in_exercise(player, drill) {
            return Access::Exercise(drill);
        }
        Access::Locked
    }

    pub(crate) fn try_drill(&mut self, player: PlayerId, drill: Drill) {
        let Some(quest) = self.players.get(&player).and_then(|p| p.quests.entries.iter().find_map(|entry|
            (self.open_drill(player, entry.quest) == Some(drill)).then_some(entry.quest))) else { return };
        let Some(index) = self.content.quest(quest).and_then(|q| q.objectives.iter().position(|o| *o == (QuestObjective::Drill { drill }))) else { return };
        self.advance_objective(player, quest, index);
    }

    pub(crate) fn begin_drill(&mut self, drill: Drill) -> Result<bool, crate::ZoneError> {
        if drill == Drill::Cleave {
            return Ok(self.begin_crossing(drill.steward()));
        }
        for &foe in drill.foes() {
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
            Self::Exercise(drill) => drill.target(target),
            Self::Locked => false,
        }
    }
}

pub(crate) fn spawns() -> impl Iterator<Item = crate::CreatureSpawn> {
    use crate::greyhaven_vale::units::templates::REDBRAND_BANDIT;
    use crate::CreatureTemplateId;
    [
        (SPARRING_PARTNER,CreatureTemplateId::new(40),[-300, 1270], 1),
        (SCOUT,CreatureTemplateId::new(41),[3650, 3250], 2),
        (REINFORCEMENT,CreatureTemplateId::new(41),[5250, 4850], 2),
        (ROAD_RAIDER,CreatureTemplateId::new(42),RAID_AT, 3),
        (FARM_RAIDERS[0],REDBRAND_BANDIT,[6440, 3420], 4),
        (FARM_RAIDERS[1],REDBRAND_BANDIT,[6680, 3420], 4),
    ].into_iter().map(|(id, template, position, level)| crate::CreatureSpawn {
        id, template, position, facing: crate::trig::facing::WEST, wander_radius: 0, levels: Some([level, level])
    })
}

pub(crate) fn reserved(content: &crate::ZoneContent, id: CreatureId) -> bool {
    (SPARRING_PARTNER..=FARM_RAIDERS[1]).contains(&id) && content.npc(YARD_MASTER).is_some()
}
