//! Greyhaven's quests (#862, #1607), authored as data: `content/greyhaven/quests/<chain>.json`,
//! one file per area or storyline. Each quest is defined once, by name, with its stable ID, giver
//! and ender, prerequisites, objectives, supplies, decision and rewards; a chain's file also holds
//! the evidence spots and load sources its objectives name and how its NPCs regard interviewers or
//! turn when confronted. The format guide is `content/greyhaven/quests/README.md`.
//!
//! Everything a quest refers to is named, not numbered: NPCs (`content/greyhaven/spawns/` and the
//! quest NPC modules), creatures (`creatures/`), items (`items/`), areas (`areas.json`), structure
//! pieces and mechanism sequences, evidence spots, load sources and other quests. Loading resolves
//! each name and refuses an unknown or ambiguous one. The objective kinds and the reward rules are
//! code (core's `quest` module); behaviour no generic objective covers is a named hook ([`hooks`]), and
//! loading refuses a hook code does not define.
//!
//! Code names a quest, NPC, evidence spot or load source by ID only where a rule needs it:
//! [`QUEST_HANDLES`], [`NPC_HANDLES`], [`SPOT_HANDLES`] and [`LOAD_HANDLES`] list each with the
//! name it must keep, and loading checks them. Tests and review scenarios look the rest up by name
//! ([`quest_named`], [`npc_named`], …).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;
use strum::VariantArray;

use super::items::Catalog;
use mmorpg_core::apprenticeship::{self, Drill};
use mmorpg_core::authoring::Entries;
use mmorpg_core::content_files;
use mmorpg_core::content_sources::{self as sources, File, Note, Sources, shape};
use mmorpg_core::{
    AidChore, AreaId, Confrontation, CreatureId, CreatureTemplate, CreatureTemplateId,
    DecisionOption, EvidenceId, EvidenceSpot, ItemId, LoadKind, LoadSpot, LoadSpotId, Npc,
    NpcAttitude, NpcDeparture, NpcId, PieceId, PlayerClass, Quest, QuestId, QuestObjective,
    QuestRewards, QuestSupply, SequenceId,
};

/// *Garrick Redbrand*, whose turn-in opens the Redbrand Depths' threshold (`cave`).
pub const GARRICK_REDBRAND_QUEST: QuestId = QuestId::new(8);
/// *Scout the Lake* and *Into Redbrand Hollow*, whose accept lines point the way (#619).
pub const SCOUT_THE_LAKE: QuestId = QuestId::new(5);
pub const INTO_REDBRAND_HOLLOW: QuestId = QuestId::new(7);

/// Farmer Osric Mill, who stewards Millbrook's raid (`raid`).
pub const OSRIC_MILL: NpcId = NpcId::new(4);
/// Fisher Brann, who stewards Westmere Lodge's night (`westmere`).
pub const FISHER: NpcId = NpcId::new(31);

/// Osric's gut-baited line and Brann's tarn lure, which the lures cast (`fenford`, `westmere`).
pub const CRAYFISH_LURE: ItemId = ItemId::new(51);
pub const TARN_LURE: ItemId = ItemId::new(53);

/// The margin stones beside Fenford's three crayfish where the lure is cast (`fenford`).
pub const LURE_STONES: [EvidenceId; 3] = [
    EvidenceId::new(32),
    EvidenceId::new(33),
    EvidenceId::new(34),
];
/// The casting stake at Westmere's beck mouth where Brann's lure raises Old Tarnjaw (`westmere`).
pub const BECK_MOUTH_STAKE: EvidenceId = EvidenceId::new(38);

/// The courier once unmasked: a reserved spawn a metre south of him, standing only while he is
/// hostile (#1019). His confrontation names it.
pub const COURIER_FOE: CreatureId = CreatureId::new(2_930);

/// The quests code names by ID, with the name each must keep.
pub const QUEST_HANDLES: [(QuestId, &str); 8] = [
    (GARRICK_REDBRAND_QUEST, "Garrick Redbrand"),
    (SCOUT_THE_LAKE, "Scout the Lake"),
    (INTO_REDBRAND_HOLLOW, "Into Redbrand Hollow"),
    (
        apprenticeship::SOLDIERS_DISCIPLINE,
        "A Soldier's Discipline",
    ),
    (apprenticeship::SILENCE_THE_HORN, "Silence the Horn"),
    (apprenticeship::BROKEN_PATROL, "The Broken Patrol"),
    (apprenticeship::STAND_YOUR_GROUND, "Stand Your Ground"),
    (apprenticeship::WARDENS_OATH, "The Warden's Oath"),
];

/// The quest NPCs code names by ID, with the name each must keep.
pub const NPC_HANDLES: [(NpcId, &str); 4] = [
    (OSRIC_MILL, "Farmer Osric Mill"),
    (FISHER, "Fisher Brann"),
    (apprenticeship::YARD_MASTER, "Sergeant Ada Greywatch"),
    (apprenticeship::ROAD_GUARD, "Wounded Road Guard"),
];

/// The evidence spots code names by ID, with the name each must keep.
pub const SPOT_HANDLES: [(EvidenceId, &str); 4] = [
    (LURE_STONES[0], "the casting stake by the first crayfish"),
    (LURE_STONES[1], "the casting stake by the second crayfish"),
    (LURE_STONES[2], "the casting stake by the third crayfish"),
    (BECK_MOUTH_STAKE, "the casting stake at the beck's mouth"),
];

/// The load sources code names by ID (constructions' timber and wheel, Fenford's tests'
/// spring), with the name each must keep.
pub const LOAD_HANDLES: [(LoadSpotId, &str); 5] = [
    (
        super::millbrook_defence::TIMBER_PILE,
        "timber from Millbrook's pile",
    ),
    (
        super::hamlet_stories::HAMLET_TIMBER,
        "timber from the hamlet barn",
    ),
    (super::fenford::CRATED_WHEEL, "the crated brake wheel"),
    (super::fenford::SPRING_JUG, "a jug from the alder spring"),
    (super::fenford::LANE_HURDLES, "hurdles at the lane's foot"),
];

/// The confrontation foes' spawns (#1019): reserved off the world until their NPC turns.
pub(super) fn spawns() -> Vec<mmorpg_core::CreatureSpawn> {
    vec![mmorpg_core::CreatureSpawn {
        id: COURIER_FOE,
        template: super::units::templates::REDBRAND_COURIER,
        position: [3_650, 2_200],
        facing: 49_152,
        wander_radius: 0,
        levels: None,
    }]
}

/// The named behaviours a quest's `hook` objective can name, with the objective each is: the
/// apprenticeship's drills (`apprenticeship.<drill>`) and the character's durable victory over
/// Captain Thorn in the Redbrand Depths (`redbrand_depths.defeat_thorn`).
#[must_use]
pub fn hooks() -> Vec<(String, QuestObjective)> {
    std::iter::once((
        "redbrand_depths.defeat_thorn".to_owned(),
        QuestObjective::DefeatThorn,
    ))
    .chain(Drill::VARIANTS.iter().map(|&drill| {
        (
            format!("apprenticeship.{}", drill.name()),
            QuestObjective::Drill { drill },
        )
    }))
    .collect()
}

/// One file per chain; the stem names it.
const FILES: [(&str, &str); 13] = content_files!("greyhaven/quests":
    "barrowdown", "fenford", "greyfang-watch", "hildas-cart", "lises-fold", "millbrook-farm",
    "southwood-hunt", "the-apprenticeship", "the-greyhaven-chain", "the-hamlets",
    "the-marshals-tasks", "the-sunken-shrine", "westmere-tarn",
);

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(rename = "note")]
    _note: Note,
    /// By name.
    quests: Entries<QuestSource>,
    /// The evidence spots the chain's objectives name (#1019), by name.
    #[serde(default)]
    evidence: Entries<EvidenceSource>,
    /// The load sources the chain's deliveries and constructions name (#1077), by name.
    #[serde(default)]
    loads: Entries<LoadSource>,
    /// How NPCs regard interviewers (#1019), by NPC name.
    #[serde(default)]
    attitudes: Entries<AttitudeSource>,
    /// NPCs who turn hostile when shown an item or fought over a decision (#1019), by NPC name.
    #[serde(default)]
    confrontations: Entries<ConfrontationSource>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct QuestSource {
    /// The stable wire and save identity; never renumber one.
    id: u32,
    #[serde(default, rename = "note")]
    _note: Note,
    /// NPC names.
    giver: String,
    ender: String,
    /// The quest to turn in first.
    #[serde(default)]
    prerequisite: Option<String>,
    /// Further quests to turn in first (#1019).
    #[serde(default)]
    requires: Vec<String>,
    text: String,
    objectives: Vec<ObjectiveSource>,
    /// What the giver hands over on accepting (#1019).
    #[serde(default)]
    supplies: Vec<SupplySource>,
    /// A decide objective's options (#1019): a label, or a label with what it costs or brings.
    #[serde(default)]
    decision: Vec<OptionSource>,
    rewards: RewardsSource,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct SupplySource {
    item: String,
    /// Class names; every class when absent.
    #[serde(default)]
    classes: Vec<String>,
}

/// A decision option (#1019): free as a plain label, or with its copper, its turn-in reward, the
/// item the NPC hands over, a fight or the NPC who leaves the character's world after it.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
enum OptionSource {
    Free(String),
    Full(FullOptionSource),
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct FullOptionSource {
    label: String,
    #[serde(default)]
    copper: u32,
    #[serde(default)]
    reward: u32,
    /// An item name.
    #[serde(default)]
    hands: Option<String>,
    #[serde(default)]
    fight: bool,
    /// The NPC who leaves the character's world once it turns the quest in with this option.
    #[serde(default)]
    departs: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RewardsSource {
    experience: u32,
    copper: u32,
    /// Item names, one of which the player picks.
    #[serde(default)]
    choices: Vec<String>,
}

/// An objective, by kind; every field names what it refers to.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
enum ObjectiveSource {
    Kill {
        creature: String,
        count: u8,
    },
    Collect {
        item: String,
        count: u8,
        /// The creature that drops it.
        from: String,
    },
    Talk {
        npc: String,
    },
    Explore {
        area: String,
    },
    Retrieve {
        item: String,
        area: String,
    },
    Inspect {
        spot: String,
    },
    UseItem {
        item: String,
        npc: String,
    },
    Escort {
        npc: String,
        area: String,
    },
    Interview {
        npc: String,
    },
    DefeatWithLoan {
        creature: String,
        count: u8,
    },
    Crush {
        creature: String,
        count: u8,
    },
    Demolish {
        piece: String,
    },
    DeliverLoad {
        load: String,
        npc: String,
    },
    Build {
        piece: String,
    },
    Defend {
        npc: String,
    },
    Aid {
        chore: ChoreSource,
        count: u8,
    },
    /// A hidden find (#1019) is a transcription of an item from a hidden spot.
    #[serde(alias = "find")]
    Transcribe {
        spot: String,
        item: String,
    },
    Unseal {
        piece: String,
    },
    Decide {
        npc: String,
    },
    Herd {
        npc: String,
    },
    Watch {
        npc: String,
    },
    Lay {
        spot: String,
        item: String,
    },
    EscortTo {
        npc: String,
        to: String,
    },
    Recruit {
        npc: String,
    },
    WorkInOrder {
        sequence: String,
        count: u8,
    },
    Sight {
        npc: String,
    },
    Ambush {
        npc: String,
    },
    Crossing {
        npc: String,
    },
    Outflank {
        creature: String,
        count: u8,
    },
    Lead {
        npc: String,
        spot: String,
    },
    /// Behaviour no generic objective covers, by its name in [`hooks`].
    Hook(Hook),
}

/// A hook's name ([`hooks`]).
#[derive(Deserialize)]
#[serde(transparent)]
struct Hook(String);

#[cfg(test)]
impl schemars::JsonSchema for Hook {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Hook".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let names: Vec<String> = hooks().into_iter().map(|(name, _)| name).collect();
        schemars::json_schema!({
            "description": "A named behaviour of the quest code.",
            "enum": names,
        })
    }
}

/// An aid objective's chore (#1019).
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
enum ChoreSource {
    Mend,
    Tend,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct EvidenceSource {
    id: u32,
    at: [i32; 3],
    reach: i32,
    /// A hidden spot's landmark directions (#1019).
    #[serde(default)]
    directions: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct LoadSource {
    id: u32,
    kind: String,
    at: [i32; 3],
    reach: i32,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct AttitudeSource {
    /// Class names, as in `warden`.
    distrusts: Vec<String>,
    /// Distrusts a staff shown in the main hand (#1019).
    #[serde(default)]
    arcane: bool,
    /// Distrusts every stranger, whatever the class (#1019).
    #[serde(default)]
    wary: bool,
    sponsor: bool,
    /// The quest whose turn-in vouches for a distrusted interviewer.
    #[serde(default)]
    recommendation: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ConfrontationSource {
    /// The item whose showing turns them; absent for an NPC only a decision's fight option turns
    /// (#1019).
    #[serde(default)]
    shown: Option<String>,
    /// The reserved creature spawn that stands in for them once hostile.
    foe: u32,
}

/// Everything the quest files define.
pub(crate) struct Parsed {
    pub quests: Vec<Quest>,
    pub evidence: Vec<EvidenceSpot>,
    pub loads: Vec<LoadSpot>,
    attitudes: Vec<NpcAttitude>,
    confrontations: Vec<Confrontation>,
    departures: Vec<NpcDeparture>,
}

fn classes(names: Vec<String>) -> Result<Vec<PlayerClass>, String> {
    names
        .into_iter()
        .map(|name| PlayerClass::from_name(&name).ok_or_else(|| format!("unknown class {name}")))
        .collect()
}

/// The zone a set of quest files belongs to: what their names resolve against.
pub(crate) struct Zone<'a> {
    pub templates: &'a [CreatureTemplate],
    pub npcs: &'a [Npc],
    pub catalog: &'a Catalog,
    pub areas: &'a mmorpg_core::ZoneAreas,
    pub pieces: Vec<mmorpg_core::StructurePiece>,
    pub sequences: Vec<mmorpg_core::MechanismSequence>,
    /// The named behaviours its `hook` objectives can name.
    pub hooks: Vec<(String, QuestObjective)>,
    /// Where a terrain candidate stands an evidence spot instead of its row (#1598).
    pub evidence_at: fn(&str) -> Option<[i32; 3]>,
}

/// What quest names resolve against.
struct Names<'a> {
    zone: Zone<'a>,
    quests: BTreeMap<String, QuestId>,
    spots: BTreeMap<String, EvidenceId>,
    loads: BTreeMap<String, LoadSpotId>,
}

impl Names<'_> {
    fn npc(&self, name: &str) -> Result<NpcId, String> {
        let mut named = self.zone.npcs.iter().filter(|npc| npc.name == name);
        match (named.next(), named.next()) {
            (Some(npc), None) => Ok(npc.id),
            _ => Err(format!("no single NPC is named {name:?}")),
        }
    }

    fn creature(&self, name: &str) -> Result<CreatureTemplateId, String> {
        self.zone
            .templates
            .iter()
            .find(|template| template.name == name)
            .map(|template| template.id)
            .ok_or_else(|| format!("unknown creature {name:?}"))
    }

    fn item(&self, name: &str) -> Result<ItemId, String> {
        self.zone.catalog.named(name)
    }

    fn area(&self, name: &str) -> Result<AreaId, String> {
        self.zone
            .areas
            .areas()
            .iter()
            .find(|area| area.name() == name)
            .map(mmorpg_core::Area::id)
            .ok_or_else(|| format!("unknown area {name:?}"))
    }

    fn piece(&self, name: &str) -> Result<PieceId, String> {
        self.zone
            .pieces
            .iter()
            .find(|piece| piece.name == name)
            .map(|piece| piece.id)
            .ok_or_else(|| format!("unknown structure piece {name:?}"))
    }

    fn sequence(&self, name: &str) -> Result<SequenceId, String> {
        self.zone
            .sequences
            .iter()
            .find(|sequence| sequence.name == name)
            .map(|sequence| sequence.id)
            .ok_or_else(|| format!("unknown sequence {name:?}"))
    }

    fn quest(&self, name: &str) -> Result<QuestId, String> {
        self.quests
            .get(name)
            .copied()
            .ok_or_else(|| format!("unknown quest {name:?}"))
    }

    fn spot(&self, name: &str) -> Result<EvidenceId, String> {
        self.spots
            .get(name)
            .copied()
            .ok_or_else(|| format!("unknown evidence spot {name:?}"))
    }

    fn load(&self, name: &str) -> Result<LoadSpotId, String> {
        self.loads
            .get(name)
            .copied()
            .ok_or_else(|| format!("unknown load source {name:?}"))
    }

    fn hook(&self, name: &str) -> Result<QuestObjective, String> {
        self.zone
            .hooks
            .iter()
            .find(|(hook, _)| hook == name)
            .map(|&(_, objective)| objective)
            .ok_or_else(|| format!("unknown hook {name:?}"))
    }

    #[allow(clippy::too_many_lines)]
    fn objective(&self, source: ObjectiveSource) -> Result<QuestObjective, String> {
        use ObjectiveSource as O;
        use QuestObjective as Q;
        Ok(match source {
            O::Kill { creature, count } => Q::Kill {
                template: self.creature(&creature)?,
                count,
            },
            O::Collect { item, count, from } => Q::Collect {
                item: self.item(&item)?,
                count,
                source: self.creature(&from)?,
            },
            O::Talk { npc } => Q::Talk {
                npc: self.npc(&npc)?,
            },
            O::Explore { area } => Q::Explore {
                area: self.area(&area)?,
            },
            O::Retrieve { item, area } => Q::Retrieve {
                item: self.item(&item)?,
                area: self.area(&area)?,
            },
            O::Inspect { spot } => Q::Inspect {
                spot: self.spot(&spot)?,
            },
            O::UseItem { item, npc } => Q::UseItem {
                item: self.item(&item)?,
                npc: self.npc(&npc)?,
            },
            O::Escort { npc, area } => Q::Escort {
                npc: self.npc(&npc)?,
                area: self.area(&area)?,
            },
            O::Interview { npc } => Q::Interview {
                npc: self.npc(&npc)?,
            },
            O::DefeatWithLoan { creature, count } => Q::DefeatWithLoan {
                template: self.creature(&creature)?,
                count,
            },
            O::Crush { creature, count } => Q::Crush {
                template: self.creature(&creature)?,
                count,
            },
            O::Demolish { piece } => Q::Demolish {
                piece: self.piece(&piece)?,
            },
            O::DeliverLoad { load, npc } => Q::DeliverLoad {
                source: self.load(&load)?,
                npc: self.npc(&npc)?,
            },
            O::Build { piece } => Q::Build {
                piece: self.piece(&piece)?,
            },
            O::Defend { npc } => Q::Defend {
                npc: self.npc(&npc)?,
            },
            O::Aid { chore, count } => Q::Aid {
                chore: match chore {
                    ChoreSource::Mend => AidChore::Mend,
                    ChoreSource::Tend => AidChore::Tend,
                },
                count,
            },
            O::Transcribe { spot, item } => Q::Transcribe {
                spot: self.spot(&spot)?,
                item: self.item(&item)?,
            },
            O::Unseal { piece } => Q::Unseal {
                piece: self.piece(&piece)?,
            },
            O::Decide { npc } => Q::Decide {
                npc: self.npc(&npc)?,
            },
            O::Herd { npc } => Q::Herd {
                npc: self.npc(&npc)?,
            },
            O::Watch { npc } => Q::Watch {
                npc: self.npc(&npc)?,
            },
            O::Lay { spot, item } => Q::Lay {
                spot: self.spot(&spot)?,
                item: self.item(&item)?,
            },
            O::EscortTo { npc, to } => Q::EscortTo {
                npc: self.npc(&npc)?,
                to: self.npc(&to)?,
            },
            O::Recruit { npc } => Q::Recruit {
                npc: self.npc(&npc)?,
            },
            O::WorkInOrder { sequence, count } => Q::WorkInOrder {
                sequence: self.sequence(&sequence)?,
                count,
            },
            O::Sight { npc } => Q::Sight {
                npc: self.npc(&npc)?,
            },
            O::Ambush { npc } => Q::Ambush {
                npc: self.npc(&npc)?,
            },
            O::Crossing { npc } => Q::Crossing {
                npc: self.npc(&npc)?,
            },
            O::Outflank { creature, count } => Q::Outflank {
                template: self.creature(&creature)?,
                count,
            },
            O::Lead { npc, spot } => Q::Lead {
                npc: self.npc(&npc)?,
                spot: self.spot(&spot)?,
            },
            O::Hook(Hook(name)) => self.hook(&name)?,
        })
    }
}

/// Parses every chain file, then resolves the names they use.
fn parse(files: &[(&'static str, &str)], zone: Zone) -> Result<Parsed, String> {
    let mut sources = Vec::new();
    for &(stem, text) in files {
        let file = format!("quests/{stem}.json");
        let source: Source =
            serde_json::from_str(text).map_err(|error| format!("{file}: {error}"))?;
        sources::version(source.version).map_err(|error| format!("{file}: {error}"))?;
        sources.push((file, source));
    }

    // Every quest, evidence spot and load source is named once and numbered once.
    let mut names = Names {
        zone,
        quests: BTreeMap::new(),
        spots: BTreeMap::new(),
        loads: BTreeMap::new(),
    };
    let mut quest_ids = BTreeMap::new();
    let mut spot_ids = BTreeMap::new();
    let mut load_ids = BTreeMap::new();
    for (file, source) in &sources {
        for (name, quest) in &source.quests.0 {
            claim(
                file,
                "quest",
                name,
                quest.id,
                QuestId::new,
                &mut names.quests,
                &mut quest_ids,
            )?;
        }
        for (name, spot) in &source.evidence.0 {
            claim(
                file,
                "evidence spot",
                name,
                spot.id,
                EvidenceId::new,
                &mut names.spots,
                &mut spot_ids,
            )?;
        }
        for (name, load) in &source.loads.0 {
            claim(
                file,
                "load source",
                name,
                load.id,
                LoadSpotId::new,
                &mut names.loads,
                &mut load_ids,
            )?;
        }
    }

    let mut parsed = Parsed {
        quests: Vec::new(),
        evidence: Vec::new(),
        loads: Vec::new(),
        attitudes: Vec::new(),
        confrontations: Vec::new(),
        departures: Vec::new(),
    };
    for (file, source) in sources {
        for (name, quest) in source.quests.0 {
            let (resolved, departures) = names
                .resolve(&name, quest)
                .map_err(|error| format!("{file}: {name:?}: {error}"))?;
            parsed.quests.push(resolved);
            parsed.departures.extend(departures);
        }
        for (name, spot) in source.evidence.0 {
            // A terrain candidate may re-place the spot (#1598).
            let at = (names.zone.evidence_at)(&name).unwrap_or(spot.at);
            parsed.evidence.push(EvidenceSpot {
                id: EvidenceId::new(spot.id),
                name,
                at,
                reach: spot.reach,
                directions: spot.directions,
            });
        }
        for (name, spot) in source.loads.0 {
            parsed.loads.push(LoadSpot {
                id: LoadSpotId::new(spot.id),
                kind: LoadKind::from_name(&spot.kind)
                    .ok_or_else(|| format!("{file}: {name:?}: unknown load kind {}", spot.kind))?,
                name,
                at: spot.at,
                reach: spot.reach,
            });
        }
        for (npc, attitude) in source.attitudes.0 {
            let resolve = || -> Result<NpcAttitude, String> {
                Ok(NpcAttitude {
                    npc: names.npc(&npc)?,
                    distrusts: classes(attitude.distrusts)?,
                    arcane: attitude.arcane,
                    wary: attitude.wary,
                    sponsor: attitude.sponsor,
                    recommendation: attitude
                        .recommendation
                        .as_deref()
                        .map(|quest| names.quest(quest))
                        .transpose()?,
                })
            };
            parsed
                .attitudes
                .push(resolve().map_err(|error| format!("{file}: attitude of {npc:?}: {error}"))?);
        }
        for (npc, confrontation) in source.confrontations.0 {
            let resolve = || -> Result<Confrontation, String> {
                Ok(Confrontation {
                    npc: names.npc(&npc)?,
                    evidence: confrontation
                        .shown
                        .as_deref()
                        .map(|item| names.item(item))
                        .transpose()?,
                    foe: CreatureId::new(confrontation.foe),
                })
            };
            parsed.confrontations.push(
                resolve().map_err(|error| format!("{file}: confrontation of {npc:?}: {error}"))?,
            );
        }
    }
    parsed.quests.sort_by_key(|quest| quest.id);
    parsed.evidence.sort_by_key(|spot| spot.id);
    parsed.loads.sort_by_key(|spot| spot.id);
    Ok(parsed)
}

/// Greyhaven's `files`, their names resolved against its content, with every quest, NPC, spot
/// and load its code refers to.
fn parse_greyhaven(
    files: &[(&'static str, &str)],
    templates: &[CreatureTemplate],
    npcs: &[Npc],
    catalog: &Catalog,
) -> Result<Parsed, String> {
    let zone = Zone {
        templates,
        npcs,
        catalog,
        areas: super::areas(),
        pieces: super::structure_pieces(),
        sequences: super::barrowdown::sequences(),
        hooks: hooks(),
        evidence_at: super::world_changes::evidence_at,
    };
    let parsed = parse(files, zone)?;
    check_handles(&parsed, npcs)?;
    Ok(parsed)
}

/// Records `name` as `id`, refusing a name or an ID a second time.
fn claim<Id>(
    file: &str,
    what: &str,
    name: &str,
    id: u32,
    new: fn(u32) -> Id,
    by_name: &mut BTreeMap<String, Id>,
    by_id: &mut BTreeMap<u32, String>,
) -> Result<(), String> {
    if by_name.insert(name.to_owned(), new(id)).is_some() {
        return Err(format!("{file}: a second {what} is named {name:?}"));
    }
    if let Some(other) = by_id.insert(id, name.to_owned()) {
        return Err(format!(
            "{file}: {what} {name:?} reuses {other:?}'s ID {id}"
        ));
    }
    Ok(())
}

impl Names<'_> {
    /// `quest` resolved, with the departures its decision options name.
    fn resolve(
        &self,
        name: &str,
        quest: QuestSource,
    ) -> Result<(Quest, Vec<NpcDeparture>), String> {
        let id = QuestId::new(quest.id);
        let mut departures = Vec::new();
        let mut decision = Vec::new();
        for (index, option) in quest.decision.into_iter().enumerate() {
            decision.push(match option {
                OptionSource::Free(label) => DecisionOption::free(label),
                OptionSource::Full(option) => {
                    if let Some(npc) = &option.departs {
                        departures.push(NpcDeparture {
                            npc: self.npc(npc)?,
                            quest: id,
                            outcome: u8::try_from(index + 1)
                                .map_err(|_| "too many decision options".to_owned())?,
                        });
                    }
                    DecisionOption {
                        label: option.label,
                        copper: option.copper,
                        reward: option.reward,
                        hands: option
                            .hands
                            .as_deref()
                            .map(|item| self.item(item))
                            .transpose()?,
                        fight: option.fight,
                    }
                }
            });
        }
        let quest = Quest {
            id,
            name: name.to_owned(),
            text: quest.text,
            giver: self.npc(&quest.giver)?,
            ender: self.npc(&quest.ender)?,
            prerequisite: quest
                .prerequisite
                .as_deref()
                .map(|quest| self.quest(quest))
                .transpose()?,
            objectives: quest
                .objectives
                .into_iter()
                .map(|objective| self.objective(objective))
                .collect::<Result<_, _>>()?,
            rewards: QuestRewards {
                experience: quest.rewards.experience,
                copper: quest.rewards.copper,
                choices: quest
                    .rewards
                    .choices
                    .iter()
                    .map(|item| self.item(item))
                    .collect::<Result<_, _>>()?,
            },
            supplies: quest
                .supplies
                .into_iter()
                .map(|supply| {
                    Ok(QuestSupply {
                        item: self.item(&supply.item)?,
                        classes: classes(supply.classes)?,
                    })
                })
                .collect::<Result<_, String>>()?,
            requires: quest
                .requires
                .iter()
                .map(|quest| self.quest(quest))
                .collect::<Result<_, _>>()?,
            decision,
        };
        Ok((quest, departures))
    }
}

/// Every handle names the quest, NPC or evidence spot it means.
fn check_handles(parsed: &Parsed, npcs: &[Npc]) -> Result<(), String> {
    for (id, name) in QUEST_HANDLES {
        if !parsed
            .quests
            .iter()
            .any(|quest| quest.id == id && quest.name == name)
        {
            return Err(format!("quest handle {} must be {name:?}", id.get()));
        }
    }
    for (id, name) in NPC_HANDLES {
        if !npcs.iter().any(|npc| npc.id == id && npc.name == name) {
            return Err(format!("NPC handle {} must be {name:?}", id.get()));
        }
    }
    for (id, name) in SPOT_HANDLES {
        if !parsed
            .evidence
            .iter()
            .any(|spot| spot.id == id && spot.name == name)
        {
            return Err(format!("evidence handle {} must be {name:?}", id.get()));
        }
    }
    for (id, name) in LOAD_HANDLES {
        if !parsed
            .loads
            .iter()
            .any(|spot| spot.id == id && spot.name == name)
        {
            return Err(format!("load handle {} must be {name:?}", id.get()));
        }
    }
    Ok(())
}

/// The quest files the loaders read (#1591).
pub(crate) fn files() -> Vec<File> {
    files_in("greyhaven/quests", &FILES)
}

/// A zone's quest files under `dir`, one per chain.
pub(crate) fn files_in(dir: &str, files: &[(&'static str, &'static str)]) -> Vec<File> {
    File::dir(dir, "quests", files, shape::<Source>)
}

/// The quests of another zone's chain `files` under `dir`, their names resolved in `zone`.
pub(crate) fn load_in(
    sources: Sources,
    dir: &str,
    files: &[(&'static str, &'static str)],
    zone: Zone,
) -> Result<Parsed, String> {
    parse(&sources.dir(dir, files), zone)
}

/// The quests of `sources`, their names resolved against `templates`, `npcs` and `catalog`.
pub(crate) fn load(
    sources: Sources,
    templates: &[CreatureTemplate],
    npcs: &[Npc],
    catalog: &Catalog,
) -> Result<Parsed, String> {
    parse_greyhaven(
        &sources.dir("greyhaven/quests", &FILES),
        templates,
        npcs,
        catalog,
    )
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    let mut schema = schemars::schema_for!(Source).to_value();
    // The schema cannot read serde aliases: `find` is `transcribe` under its other name.
    let variants = schema
        .pointer_mut("/$defs/ObjectiveSource/oneOf")
        .and_then(serde_json::Value::as_array_mut)
        .expect("objectives are one of their variants");
    let mut find = variants
        .iter()
        .find(|variant| variant.pointer("/properties/transcribe").is_some())
        .expect("a transcribe objective")
        .clone();
    let properties = find["properties"].as_object_mut().expect("properties");
    let fields = properties.remove("transcribe").expect("transcribe");
    properties.insert("find".to_owned(), fields);
    find["required"] = serde_json::json!(["find"]);
    variants.push(find);
    vec![(
        "quests",
        schemars::Schema::try_from(schema).expect("still a schema"),
    )]
}

static PARSED: LazyLock<Parsed> = LazyLock::new(|| {
    load(
        sources::active(),
        &super::units::creature_templates(),
        &super::units::npcs(),
        super::items::committed(),
    )
    .unwrap_or_else(|error| panic!("content/greyhaven/{error}"))
});

/// Every quest, ordered by ID; the zone validates them when it binds them.
#[must_use]
pub fn quests() -> Vec<Quest> {
    PARSED.quests.clone()
}

/// The evidence the quests' objectives name (#1019), ordered by ID; the world dressing draws each
/// piece at its spot.
#[must_use]
pub fn evidence() -> Vec<EvidenceSpot> {
    PARSED.evidence.clone()
}

/// The load sources the quests' deliveries name (#1077), ordered by ID.
#[must_use]
pub fn loads() -> Vec<LoadSpot> {
    PARSED.loads.clone()
}

/// How the quests' NPCs regard interviewers (#1019).
#[must_use]
pub fn attitudes() -> Vec<NpcAttitude> {
    PARSED.attitudes.clone()
}

/// The NPCs who turn hostile when shown an item or fought over a decision (#1019).
#[must_use]
pub fn confrontations() -> Vec<Confrontation> {
    PARSED.confrontations.clone()
}

/// The NPCs who leave a character's world after its quest decision (#1019), as the decision
/// options' `departs` name them.
#[must_use]
pub fn departures() -> Vec<NpcDeparture> {
    PARSED.departures.clone()
}

/// The quest named `name`, for tests and review scenarios; code keeps a checked handle instead.
///
/// # Panics
///
/// When no quest has that name.
#[must_use]
pub fn quest_named(name: &str) -> QuestId {
    PARSED
        .quests
        .iter()
        .find(|quest| quest.name == name)
        .unwrap_or_else(|| panic!("no quest is named {name:?}"))
        .id
}

/// The evidence spot named `name`, for tests and review scenarios.
///
/// # Panics
///
/// When no spot has that name.
#[must_use]
pub fn spot_named(name: &str) -> EvidenceId {
    PARSED
        .evidence
        .iter()
        .find(|spot| spot.name == name)
        .unwrap_or_else(|| panic!("no evidence spot is named {name:?}"))
        .id
}

/// The load source named `name`, for tests and review scenarios.
///
/// # Panics
///
/// When no load source has that name.
#[must_use]
pub fn load_named(name: &str) -> LoadSpotId {
    PARSED
        .loads
        .iter()
        .find(|spot| spot.name == name)
        .unwrap_or_else(|| panic!("no load source is named {name:?}"))
        .id
}

/// The NPC named `name`, as quests resolve it, for tests and review scenarios.
///
/// # Panics
///
/// When no single NPC has that name.
#[must_use]
pub fn npc_named(name: &str) -> NpcId {
    let npcs = super::units::npcs();
    let mut named = npcs.iter().filter(|npc| npc.name == name);
    match (named.next(), named.next()) {
        (Some(npc), None) => npc.id,
        _ => panic!("no single NPC is named {name:?}"),
    }
}

/// The item named `name`, as quests resolve it, for tests and review scenarios.
///
/// # Panics
///
/// When no item has that name.
#[must_use]
pub fn item_named(name: &str) -> ItemId {
    super::items::committed()
        .named(name)
        .unwrap_or_else(|error| panic!("{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hook_is_a_distinct_name() {
        let hooks = hooks();
        let mut names: Vec<&str> = hooks.iter().map(|(name, _)| name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), hooks.len());
    }

    fn edited(stem: &str, from: &str, to: &str) -> Result<Parsed, String> {
        let files: Vec<(&str, String)> = FILES
            .iter()
            .map(|&(name, text)| {
                let text = if name == stem {
                    assert!(text.contains(from), "{stem} holds {from:?}");
                    text.replacen(from, to, 1)
                } else {
                    text.to_owned()
                };
                (name, text)
            })
            .collect();
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(name, text)| (*name, text.as_str()))
            .collect();
        parse_greyhaven(
            &files,
            &super::super::units::creature_templates(),
            &super::super::units::npcs(),
            super::super::items::committed(),
        )
    }

    #[test]
    fn an_unknown_name_is_refused_with_its_file_and_quest() {
        let error = edited(
            "hildas-cart",
            "\"npc\": \"Farmer Osric Mill\"",
            "\"npc\": \"Farmer Osric Mil\"",
        )
        .err()
        .unwrap();
        assert!(
            error.starts_with("quests/hildas-cart.json: \"The Tanner's Ledger\": "),
            "{error}"
        );
        assert!(
            error.contains("no single NPC is named \"Farmer Osric Mil\""),
            "{error}"
        );
        let error = edited(
            "the-apprenticeship",
            "apprenticeship.cleave",
            "apprenticeship.whirl",
        )
        .err()
        .unwrap();
        assert!(
            error.contains("unknown hook \"apprenticeship.whirl\""),
            "{error}"
        );
    }

    #[test]
    fn a_reused_quest_id_or_a_renamed_handle_is_refused() {
        let error = edited("hildas-cart", "\"id\": 34,", "\"id\": 33,")
            .err()
            .unwrap();
        assert!(
            error.contains("reuses \"Cut Sacks, Red Rags\"'s ID 33"),
            "{error}"
        );
        let error = edited(
            "the-greyhaven-chain",
            "\"Scout the Lake\": {",
            "\"Scout the Mere\": {",
        )
        .err()
        .unwrap();
        assert!(
            error.contains("unknown quest \"Scout the Lake\"") || error.contains("quest handle 5"),
            "{error}"
        );
    }
}
