//! Named review scenarios (#371): a fresh local world that starts the reviewer
//! in one interesting encounter, playable at once and reset to the same start.
//!
//! A scenario is development-only setup, never a rule: it reseeds the hosted
//! content's RNG and admits one ephemeral character record next to existing
//! authored creatures. Combat, AI and collision stay in `mmorpg-core`, and no
//! record reaches the page's character storage. Network hosts never see it.

use std::sync::Arc;
use strum::VariantArray;

use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterRecord, ClassChoice, PLAYER_HALF_EXTENTS_UNITS,
    PlayerClass, Sex, ZoneContent, unit::player_max_health,
};

use crate::host::{LOCAL_ZONE_ID, LocalZoneError, hosted_content};

/// Where PR #1349 found a character hanging for good beside the Wolfrun Climb's landing.
const WOLFRUN_NOTCH: [i32; 3] = [-4_664, 716, -2_025];

/// A named starting situation; its name is the page's `?scenario=` value.
#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::VariantArray)]
pub enum Scenario {
    /// A level 5 Warden 15 m north of the Southmeadow Hill Ogre (#297), facing it.
    OgreCombat,
    /// A level 6 Ranger at the eastern edge of Wolfrun Woods, facing the wolf pack among the
    /// trunks, to try Piercing and Ricochet Shot (#291).
    RangerRange,
    /// A level 8 Arcanist at the eastern edge of Wolfrun Woods, facing the wolf pack, to try
    /// Frost Breath, Lightning Beam and Chain Lightning (#292).
    ArcanistPack,
    /// A level 5 Warden on Stillwater Lake's west shore with *The Sunken Shrine* accepted,
    /// facing the lake: dive to the shrine, swim the cave past its air pocket to the altar,
    /// and meet the lurkers on the way (#274).
    SunkenShrine,
    /// A level 6 Warden before the Greyfang cave mouth with *Deeper into the Hollow* accepted,
    /// facing in: Redbrand Bandits, Crossbowmen and two shield-bearing Brutes hold the outer
    /// cavern and the inner chamber with its sealed threshold (#160).
    /// A level 6 Warden on the Redbrand quarry's south spur, a step south of the boulder trap
    /// (#299), facing it: walk north to roll it off the rim into the gateway, or Shield Bash it.
    BoulderTrap,
    /// A level 6 Warden in the Redbrand quarry, 4 m east of the spike pit (#300), facing it:
    /// walk west into the spikes, or step north or south to go round them, or back a bandit up
    /// to the pit and Shield Bash it in (#955).
    RedbrandTraps,
    RedbrandCavern,
    /// A level 6 Warden standing in the Redbrand Hollow threshold with the Garrick chain turned
    /// in: the first tick enters a private run of the depths (#404).
    RedbrandDepths,
    /// The same run with its chambers already cleared and a level 10 Warden, to review Captain
    /// Ulric Thorn and his loot prompt (#404) without replaying the dungeon.
    RedbrandThorn,
    /// A level 6 Necromancer at the eastern edge of Wolfrun Woods, facing the wolf pack, to try
    /// Shadow Bolt, Corruption, Drain Life, Bone Shield (#301) and Raise Skeleton (#295).
    NecromancerDrain,
    /// A level 6 Rogue at the eastern edge of Wolfrun Woods, facing the wolf pack, to try
    /// Sinister Strike, Poisoned Blade, Gouge and Adrenaline Rush (#302).
    RogueMelee,
    /// A level 6 Cleric at the eastern edge of Wolfrun Woods, facing the wolf pack, to try
    /// Smite, Renew, Holy Beam and Divine Shield (#303).
    ClericHoly,
    /// A level 6 Druid at the eastern edge of Wolfrun Woods, facing the wolf pack, to try
    /// Wrath, Entangling Roots, Rejuvenation and Barkskin (#304).
    DruidNature,
    /// A level 1 Cleric (in the robe whose skirt chains the traversal clips swing) a step south
    /// of a low (0.7 m) Hollowpine boulder, the mill's mid (1.5 m) loading dock or a high (2.1 m)
    /// cottage wall in the Marsh-Lake Wetlands, facing it: walk into it and jump to mantle (#500).
    MantleLow,
    MantleMid,
    MantleHigh,
    /// The same Cleric below the 10 m highland crag on the gorge's eastern rim, facing its southern
    /// face: walk into it, jump to grab it, then climb, traverse and top out (#500).
    Climb,
    /// The same Cleric 3 m south of the Eastwater watchtower's ladder, or of the rope up the
    /// sheer highland crag west of the trail's bend, facing it: walk into it, jump to grab it and
    /// climb to the top (#621).
    ClimbLadder,
    ClimbRope,
    /// A level 6 Warden with full rage at the eastern edge of Wolfrun Woods, facing a wolf, to review the
    /// sword-and-shield clips (#582): the directed Heroic Strike's nine slashes and the swing's
    /// slash toward a wolf (low) …
    WardenSlashes,
    /// … the guard lanes' raised shields …
    WardenGuards,
    /// … Charge's rush and shield impact at a wolf …
    WardenCharge,
    /// … and Cleave's sweep.
    WardenCleave,
    /// A level 6 Warden in the Redbrand quarry's gateway, facing the bandits: Shield Bash one to
    /// see it reel (#582).
    WardenStun,
    /// A level 6 Warden on his last hit point beside a Wolfrun wolf: once it kills him, release
    /// the spirit to rise at the graveyard (#582).
    WardenRespawn,
    /// A level 8 Warden a few steps west of Garrick Redbrand at the old mine's adit, facing him:
    /// his whirl winds up through its cast and spins (#582).
    RedbrandWhirl,
    /// A level 8 Warden a few steps south of the Greyfang cavern's west Redbrand Brute, facing it:
    /// its overhead smash raises, holds and slams (#582).
    RedbrandSmash,
    /// A level 1 Warden 3 m north of a Greyhaven guard, facing him: both
    /// hands close round the sword and the shield, and the guard's round his sword (#503). The
    /// other classes' grips show in `?scenario=action-lab&class=<class>`.
    Grips,
    /// A level 6 Rogue with full focus 4 m east of a Wolfrun wolf, facing it, to review the
    /// dagger clips (#603): the stance, the alternating stab and slash, Sinister Strike,
    /// Poisoned Blade, Gouge and Adrenaline Rush's flourish …
    RogueDaggers,
    /// … and 13 m from it, the Throwing Knife, Venom Flask and Blasting Bomb throws.
    RogueThrows,
    /// A level 8 Warden 5 m east of a Redbrand Hollow bandit, facing it: beaten below half
    /// health, it wraps a Crude Bandage round its forearm (#603).
    RedbrandBandage,
    /// A level 6 Ranger with full focus 13 m east of a Wolfrun wolf, facing it, to review the
    /// ranged clips (#607): shots while walking or strafing play the upper-body bow cycle over
    /// the gait …
    RangerMovingShots,
    /// … Rapid Fire's back-to-back rapid releases …
    RangerRapidFire,
    /// … and Aimed Shot's and Piercing Shot's power draw, loosed with the upper-body release.
    RangerPowerDraw,
    /// A level 8 Warden 12 m north of a Greyfang Ridge Redbrand Crossbowman, facing it: it
    /// carries its crossbow, aims, fires Crossbow Bolt and reloads (#607).
    RedbrandCrossbowman,
    /// A level 8 Arcanist with full mana 13 m east of a Wolfrun wolf, facing it, to review the
    /// caster clips (#609): Firebolt's charge and push, Fire Blast's and Chain Lightning's
    /// overhand, Frost Nova, Frost Breath's cone, Arcane Barrier's ward, Blizzard's and
    /// Lightning Beam's channels, and the staff's jab and sweep up close …
    ArcanistCasts,
    /// … a level 6 Necromancer's Shadow Bolt, Corruption's curse, Drain Life, Bone Shield and
    /// Raise Skeleton's kneel …
    NecromancerCasts,
    /// … a level 6 Cleric's Smite, Renew's and Divine Shield's touch, Holy Beam and the mace's
    /// overhand and backhand …
    ClericCasts,
    /// … a level 6 Druid's Wrath, Entangling Roots' sweep, Rejuvenation, Barkskin and Call
    /// Companion's whistle …
    DruidCasts,
    /// … and a level 6 Warden's Rallying Cry.
    WardenWarcry,
    /// A level 4 Warden on Barrowdown Lane at the hamlet's edge (#816), with *Trouble in the
    /// Woods* turned in and *Word from the Downs* accepted, facing Gwen Barrow at the Barrow
    /// Rest: play the Greyhaven region's first chain from its first errand.
    GreyhavenDowns,
    /// Two Outpost residents leave for their daytime errands in view of the player.
    VillageErrands,
    /// A level 2 Warden 6 m west of the Millbrook Badger's sett (#998), facing it: step within
    /// 3 m to start the fight, then read its guard and its claw-and-bite flurry.
    BadgerSett,
    /// A level 4 Warden 12 m west of a Highland Ram on its Crown Foothills slope (#999), facing
    /// it: walk within 7 m to meet its stamp, rush and shove.
    HighlandRam,
    /// A level 3 Warden 17 m south of a Bog Toad on the Heron Pool's rim (#1000), facing it:
    /// its spit at range, its hop up close.
    BogToad,
    /// A level 4 Warden 12 m west of a Mirefin Lurker on Eastwater Fen's wet ground (#1704),
    /// facing it: its claw rake and its bite.
    MirefinFen,
    /// A level 6 Necromancer 3 m south of a Grain Rat on Millbrook Farm's flat yard (#1704),
    /// facing it: raise a skeleton and send it at the rat.
    RaisedSkeleton,
    /// A level 10 Warden on the Greyfang cave's north approach, where the Redbrand cavern review
    /// starts, facing in: strong enough to fight through the mouth's spiders and its Redbrand camp
    /// and walk the whole authored mouth (#1307).
    GreyfangMouth,
    /// A level 8 Rogue with full focus in the Redbrand quarry's gateway, facing the camp (#949):
    /// walk east to pull its three west bandits, Gouge the one in the way, step
    /// round another's side for a flanking Sinister Strike, and switch targets when the one just
    /// flanked turns to guard its flank.
    RogueRedbrands,
    /// A level 6 Warden 14 m east of Ironback in its Southwood rock hollow (#1388), facing it:
    /// meet the territorial rare's bites and step out of its stamp's ring.
    Ironback,
    /// A level 6 Warden 14 m south of the Redbrand Deserter's northern camp on the Westwood
    /// Track (#1388), facing it at the start of his round: meet the wandering rare, or watch him
    /// walk on to his next camp.
    RedbrandDeserter,
    /// A level 6 Warden 5 m east of Timber Wolf 108 on the Vale's flat west meadow, facing it
    /// (#1539): its sword must reach the wolf's head, torso or legs, and stepping or rolling out of
    /// the bite's reach dodges it; `?hitboxes` draws the volumes.
    HurtVolumesWarden,
    /// A level 6 Ranger 12 m east of the same wolf, facing it (#1539): arrows meet its body's
    /// volumes along their flight.
    HurtVolumesRanger,
    /// A level 3 Warden in the notch beside the Wolfrun Climb's landing that PR #1349 recorded,
    /// where until #1526 a body hung airborne and no input moved it: the game menu's Reset
    /// Character (#1525) returns it to the graveyard.
    WolfrunNotch,
    /// A level 6 Warden in the Outpost training yard who enters the combat sandbox at once (#1783)
    /// against three Young Boars 8 m ahead: drawn as stick figures, the volumes the zone hits.
    SandboxBoars,
    /// The same Warden in the sandbox against a sparring standard Warden 5 m ahead (#1783).
    SandboxSpar,
    /// The fresh fighting rules (#1897): a level 6 Warden with its sword in the combat sandbox
    /// against wolves, bandits and a brute.
    FreshWarden,
    /// The same fight as a Ranger with its bow (#1897).
    FreshRanger,
    /// The same fight as an Arcanist with its wand (#1897).
    FreshArcanist,
    FreshCleric,
    FreshDruid,
    FreshNecromancer,
    FreshRogue,
}

impl Scenario {
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|scenario| scenario.name() == name)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::OgreCombat => "ogre-combat",
            Self::RangerRange => "ranger-range",
            Self::ArcanistPack => "arcanist-pack",
            Self::SunkenShrine => "sunken-shrine",
            Self::BoulderTrap => "boulder-trap",
            Self::RedbrandTraps => "redbrand-traps",
            Self::RedbrandCavern => "redbrand-cavern",
            Self::RedbrandDepths => "redbrand-depths",
            Self::RedbrandThorn => "redbrand-thorn",
            Self::NecromancerDrain => "necromancer-drain",
            Self::RogueMelee => "rogue-melee",
            Self::ClericHoly => "cleric-holy",
            Self::DruidNature => "druid-nature",
            Self::MantleLow => "mantle-low",
            Self::MantleMid => "mantle-mid",
            Self::MantleHigh => "mantle-high",
            Self::Climb => "climb",
            Self::ClimbLadder => "climb-ladder",
            Self::ClimbRope => "climb-rope",
            Self::WardenSlashes => "warden-slashes",
            Self::WardenGuards => "warden-guards",
            Self::WardenCharge => "warden-charge",
            Self::WardenCleave => "warden-cleave",
            Self::WardenStun => "warden-stun",
            Self::WardenRespawn => "warden-respawn",
            Self::RedbrandWhirl => "redbrand-whirl",
            Self::RedbrandSmash => "redbrand-smash",
            Self::Grips => "grips",
            Self::RogueDaggers => "rogue-daggers",
            Self::RogueThrows => "rogue-throws",
            Self::RedbrandBandage => "redbrand-bandage",
            Self::RangerMovingShots => "ranger-moving-shots",
            Self::RangerRapidFire => "ranger-rapid-fire",
            Self::RangerPowerDraw => "ranger-power-draw",
            Self::RedbrandCrossbowman => "redbrand-crossbowman",
            Self::ArcanistCasts => "arcanist-casts",
            Self::NecromancerCasts => "necromancer-casts",
            Self::ClericCasts => "cleric-casts",
            Self::DruidCasts => "druid-casts",
            Self::WardenWarcry => "warden-warcry",
            Self::GreyhavenDowns => "greyhaven-downs",
            Self::VillageErrands => "village-errands",
            Self::BadgerSett => "badger-sett",
            Self::HighlandRam => "highland-ram",
            Self::BogToad => "bog-toad",
            Self::MirefinFen => "mirefin-fen",
            Self::RaisedSkeleton => "raised-skeleton",
            Self::GreyfangMouth => "greyfang-mouth",
            Self::RogueRedbrands => "rogue-redbrands",
            Self::Ironback => "ironback",
            Self::RedbrandDeserter => "redbrand-deserter",
            Self::HurtVolumesWarden => "hurt-volumes-warden",
            Self::HurtVolumesRanger => "hurt-volumes-ranger",
            Self::WolfrunNotch => "wolfrun-notch",
            Self::SandboxBoars => "sandbox-boars",
            Self::SandboxSpar => "sandbox-spar",
            Self::FreshWarden => "fresh-warden",
            Self::FreshRanger => "fresh-ranger",
            Self::FreshArcanist => "fresh-arcanist",
            Self::FreshCleric => "fresh-cleric",
            Self::FreshDruid => "fresh-druid",
            Self::FreshNecromancer => "fresh-necromancer",
            Self::FreshRogue => "fresh-rogue",
        }
    }

    const fn class(self) -> ClassChoice {
        match self {
            Self::FreshWarden => ClassChoice {
                class: PlayerClass::Warden,
                sex: Sex::Female,
            },
            Self::FreshRanger => ClassChoice {
                class: PlayerClass::Ranger,
                sex: Sex::Female,
            },
            Self::FreshArcanist => ClassChoice {
                class: PlayerClass::Arcanist,
                sex: Sex::Female,
            },
            Self::OgreCombat
            | Self::SunkenShrine
            | Self::BoulderTrap
            | Self::RedbrandTraps
            | Self::RedbrandCavern
            | Self::RedbrandDepths
            | Self::RedbrandThorn
            | Self::VillageErrands
            | Self::GreyhavenDowns
            | Self::BadgerSett
            | Self::HighlandRam
            | Self::BogToad
            | Self::MirefinFen
            | Self::GreyfangMouth
            | Self::Ironback
            | Self::RedbrandDeserter
            | Self::SandboxBoars
            | Self::SandboxSpar
            | Self::WolfrunNotch => ClassChoice {
                class: PlayerClass::Warden,
                sex: Sex::Female,
            },
            // The sword clips were reviewed on the male figure (asset-tooling #447).
            Self::WardenSlashes
            | Self::WardenGuards
            | Self::WardenCharge
            | Self::WardenCleave
            | Self::WardenStun
            | Self::WardenRespawn
            | Self::RedbrandWhirl
            | Self::RedbrandSmash
            | Self::RedbrandBandage
            | Self::RedbrandCrossbowman
            | Self::HurtVolumesWarden
            | Self::WardenWarcry
            | Self::Grips => ClassChoice {
                class: PlayerClass::Warden,
                sex: Sex::Male,
            },
            // The caster clips were reviewed on the male figure (asset-tooling #420).
            Self::ArcanistCasts => ClassChoice {
                class: PlayerClass::Arcanist,
                sex: Sex::Male,
            },
            Self::NecromancerCasts => ClassChoice {
                class: PlayerClass::Necromancer,
                sex: Sex::Male,
            },
            Self::ClericCasts => ClassChoice {
                class: PlayerClass::Cleric,
                sex: Sex::Male,
            },
            Self::DruidCasts => ClassChoice {
                class: PlayerClass::Druid,
                sex: Sex::Male,
            },
            // The dagger clips were reviewed on the male figure (asset-tooling #418).
            Self::RogueDaggers | Self::RogueThrows | Self::RogueRedbrands => ClassChoice {
                class: PlayerClass::Rogue,
                sex: Sex::Male,
            },
            // The ranged clips were reviewed on the male figure (asset-tooling #419).
            Self::RangerRange
            | Self::RangerMovingShots
            | Self::RangerRapidFire
            | Self::RangerPowerDraw
            | Self::HurtVolumesRanger => ClassChoice {
                class: PlayerClass::Ranger,
                sex: Sex::Male,
            },
            Self::ArcanistPack => ClassChoice {
                class: PlayerClass::Arcanist,
                sex: Sex::Female,
            },
            Self::FreshNecromancer | Self::NecromancerDrain | Self::RaisedSkeleton => ClassChoice {
                class: PlayerClass::Necromancer,
                sex: Sex::Male,
            },
            Self::FreshRogue | Self::RogueMelee => ClassChoice {
                class: PlayerClass::Rogue,
                sex: Sex::Female,
            },
            Self::FreshCleric
            | Self::ClericHoly
            | Self::MantleLow
            | Self::MantleMid
            | Self::MantleHigh
            | Self::Climb
            | Self::ClimbLadder
            | Self::ClimbRope => ClassChoice {
                class: PlayerClass::Cleric,
                sex: Sex::Male,
            },
            Self::FreshDruid | Self::DruidNature => ClassChoice {
                class: PlayerClass::Druid,
                sex: Sex::Female,
            },
        }
    }

    /// The ogre is level 5, so the Warden is too.
    const fn level(self) -> u8 {
        match self {
            Self::OgreCombat | Self::SunkenShrine => 5,
            // The boss review: enough health to survive reading the fight (#404).
            Self::RedbrandThorn | Self::GreyfangMouth => 10,
            // Bone Shield, Adrenaline Rush and Divine Shield and Barkskin unlock at level 6.
            Self::RangerRange
            | Self::BoulderTrap
            | Self::RedbrandTraps
            | Self::RedbrandCavern
            | Self::RedbrandDepths
            | Self::NecromancerDrain
            | Self::RogueMelee
            | Self::ClericHoly
            | Self::DruidNature
            // The rares (#1388) are level 5 elites.
            | Self::HurtVolumesWarden
            | Self::HurtVolumesRanger
            | Self::Ironback
            | Self::SandboxBoars
            | Self::SandboxSpar
            | Self::FreshWarden
            | Self::FreshRanger
            | Self::FreshArcanist
            | Self::FreshCleric
            | Self::FreshDruid
            | Self::FreshNecromancer
            | Self::FreshRogue
            | Self::RedbrandDeserter => 6,
            // Cleave unlocks at level 6.
            Self::WardenSlashes
            | Self::WardenGuards
            | Self::WardenCharge
            | Self::WardenCleave
            | Self::WardenStun
            | Self::WardenRespawn => 6,
            // Adrenaline Rush and Blasting Bomb unlock at level 6, as does Rapid Fire.
            Self::RogueDaggers
            | Self::RogueThrows
            | Self::RangerMovingShots
            | Self::RangerRapidFire
            | Self::RangerPowerDraw
            | Self::NecromancerCasts
            | Self::RaisedSkeleton
            | Self::ClericCasts
            | Self::DruidCasts
            | Self::WardenWarcry => 6,
            // Lightning Beam unlocks at level 8; a Warden that high outlasts a Redbrand special.
            Self::ArcanistPack
            | Self::ArcanistCasts
            | Self::RedbrandWhirl
            | Self::RedbrandSmash
            | Self::RedbrandBandage
            | Self::RedbrandCrossbowman
            | Self::RogueRedbrands => 8,
            // The Downs' Field Marauders are level 2–3.
            Self::VillageErrands | Self::GreyhavenDowns => 4,
            // The wildlife reviews (#998-#1000): about the creature's own level.
            Self::BadgerSett => 2,
            Self::BogToad | Self::WolfrunNotch => 3,
            Self::HighlandRam | Self::MirefinFen => 4,
            Self::MantleLow
            | Self::MantleMid
            | Self::MantleHigh
            | Self::Climb
            | Self::ClimbLadder
            | Self::ClimbRope
            | Self::Grips => 1,
        }
    }

    /// Ground XZ position in units and facing (+Z is yaw 0).
    pub const fn location(self) -> ([i32; 2], u16) {
        match self {
            // The ogre stands at (7 450, 18 150), outside its 10 m aggro radius.
            Self::OgreCombat => ([7_450, 16_650], 0),
            // On the woods' rim above the basin (#423); the nearest wolves stand about 15 m
            // west, beyond aggro range; facing west.
            Self::RangerRange => ([-5_000, -4_800], 49_152),
            // Beside the ranger range, nearer the pack's middle; facing west.
            // The Necromancer, the Rogue, the Cleric and the Druid review from the same spot.
            Self::ArcanistPack
            | Self::NecromancerDrain
            | Self::RogueMelee
            | Self::ClericHoly
            | Self::DruidNature
            | Self::WardenGuards => ([-5_000, -2_800], 49_152),
            // 4 m east of Timber Wolf 104's spawn, in swing and Cleave reach once it closes;
            // facing west at it.
            Self::WardenSlashes | Self::WardenCleave | Self::WardenRespawn | Self::RogueDaggers => {
                ([-5_800, -3_600], 49_152)
            }
            // 13 m east of the same wolf, within Charge's 15 m and the throws' range; facing west
            // at it.
            Self::WardenCharge
            | Self::RogueThrows
            | Self::RangerMovingShots
            | Self::RangerRapidFire
            | Self::RangerPowerDraw
            | Self::ArcanistCasts
            | Self::NecromancerCasts
            | Self::ClericCasts
            | Self::DruidCasts
            | Self::WardenWarcry => ([-4_900, -3_600], 49_152),
            // 12 m north of Redbrand Crossbowman 600 at (-1 350, -17 250); facing south at it.
            Self::RedbrandCrossbowman => ([-1_350, -16_050], 32_768),
            // In the quarry's gateway, 12 m west of the camp's nearest bandits; facing east.
            Self::WardenStun => ([-2_900, -11_300], 16_384),
            // 5 m east of Redbrand Bandit 401 at (-1 600, -10 300); facing west at it.
            Self::RedbrandBandage => ([-1_100, -10_300], 49_152),
            // 5 m west of Garrick at the old mine's adit; facing east.
            Self::RedbrandWhirl => ([1_050, -11_100], 16_384),
            // 4 m south of the west Brute (650); facing north toward it.
            Self::RedbrandSmash => ([6_100, -13_300], 32_768),
            // 3 m north of Greyhaven Guard 6 at (-500, -800), who faces north; facing south.
            Self::Grips => ([-500, -1_100], 0),
            // On the relocated lake's east shore; facing west across the water.
            Self::SunkenShrine => ([-6_200, -5_300], 49_152),
            // On the authored north approach; face south through the concealed mouth (#644).
            // On the quarry's south spur, just south of the boulder trap, facing north over the
            // gateway (#299, #1195).
            Self::BoulderTrap => ([-2_350, -9_810], 32_768),
            // Just east of the camp's spike pit, facing west into it (#300).
            Self::RedbrandTraps => ([-1_150, -11_550], 49_152),
            Self::RedbrandCavern | Self::GreyfangMouth => ([6_400, -15_600], 0),
            // In the threshold strip's corner, facing the barred doorway to the east; the door's
            // Brute is three metres off and has not struck yet.
            Self::RedbrandDepths | Self::RedbrandThorn => ([7_890, -13_620], 16_384),
            // 1.5 m south of the ledge, facing north.
            Self::MantleLow => ([-14_530, -890], 32_768),
            Self::MantleMid => ([8_250, 2_250], 32_768),
            Self::MantleHigh => ([36_800, 13_150], 32_768),
            // 3.7 m south of the crag's buttress (#1195); facing north.
            Self::Climb => ([6_800, -29_300], 32_768),
            // 3 m south of the watchtower's ladder and of the crag's rope (#1195); facing north.
            Self::ClimbLadder => ([16_700, -5_500], 32_768),
            Self::ClimbRope => ([-12_950, -34_980], 32_768),
            // On Barrowdown Lane at the hamlet's north edge; facing south down it to the inn.
            Self::VillageErrands => ([-1_600, 2_000], 0),
            Self::GreyhavenDowns => ([54_700, 65_000], 0),
            // 6 m west of Millbrook Badger 3200 at (9 860, 8 880), outside its 3 m sett; facing east.
            Self::BadgerSett => ([9_260, 8_880], 16_384),
            // 12 m west of Highland Ram 3220 at (-86 000, -52 000), outside its 7 m; facing east.
            Self::HighlandRam => ([-87_200, -52_000], 16_384),
            // On the Heron Pool's level rim 17.6 m south of Bog Toad 3240 at (54 124, 14 880);
            // facing north at it.
            Self::BogToad => ([54_124, 13_120], 0),
            // 12 m west of Mirefin Lurker 800 at (14 850, -7 100); facing east at it.
            Self::MirefinFen => ([13_650, -7_100], 16_384),
            // 3 m south of Grain Rat 203 at (6 900, 4 700); facing north at it.
            Self::RaisedSkeleton => ([6_900, 4_400], 0),
            // On the quarry gateway's floor along its north side, 14 m west-south-west of Redbrand
            // Bandit 401 at (-1 600, -10 300), the first bandit a Rogue walking east comes near;
            // its neighbours 403 and 411 stand within its assist radius and no other bandit does.
            // Facing east.
            Self::RogueRedbrands => ([-2_900, -10_850], 16_384),
            // 14 m east of Ironback 3300 at (-70 000, 66 000) in its hollow; facing west.
            Self::Ironback => ([-68_600, 66_000], 49_152),
            // 14 m south of the Deserter 3301 at his northern camp (-46 700, 56 000); facing north.
            Self::RedbrandDeserter => ([-46_700, 57_400], 32_768),
            // 5 m and 12 m east of Timber Wolf 108 at (-8 450, 450) on the flat west meadow; facing
            // west at it (#1539).
            Self::HurtVolumesWarden => ([-7_950, 450], 49_152),
            Self::HurtVolumesRanger => ([-7_250, 450], 49_152),
            // Beyond the Wolfrun Climb landing's north edge; [`Scenario::record`] sets its height.
            Self::WolfrunNotch => ([WOLFRUN_NOTCH[0], WOLFRUN_NOTCH[2]], 0),
            // In the Outpost training yard, east of its dummies, facing them.
            Self::SandboxBoars
            | Self::SandboxSpar
            | Self::FreshWarden
            | Self::FreshRanger
            | Self::FreshArcanist
            | Self::FreshCleric
            | Self::FreshDruid
            | Self::FreshNecromancer
            | Self::FreshRogue => ([-350, 200], 49_152),
        }
    }

    /// The combat sandbox fight the scenario enters at once (#1783), if it is a sandbox review.
    #[must_use]
    pub fn sandbox_fight(self) -> Option<crate::sandbox::Fight> {
        use crate::sandbox::{Behaviour, Fight, OpponentDto, PartnerDto};
        match self {
            Self::SandboxBoars => {
                let boar = mmorpg_core::sandbox::opponent_templates()
                    .into_iter()
                    .find(|(_, name, _)| name == "Young Boar")?
                    .0;
                Some(Fight {
                    opponents: vec![OpponentDto {
                        template: boar.get(),
                        level: 3,
                        count: 3,
                        distance: 800,
                        bearing: 0,
                    }],
                    partner: None,
                    fresh: false,
                    authored: false,
                    main_hand: None,
                    off_hand: None,
                    bot: None,
                })
            }
            Self::SandboxSpar => Some(Fight {
                opponents: Vec::new(),
                partner: Some(PartnerDto {
                    class_name: "warden".to_owned(),
                    level: 6,
                    gear: "standard".to_owned(),
                    main_hand: None,
                    off_hand: None,
                    skill: None,
                    behaviour: Behaviour::Spar,
                    distance: 500,
                    bearing: 0,
                }),
                fresh: false,
                authored: false,
                main_hand: None,
                off_hand: None,
                bot: None,
            }),
            // Wolves ahead, bandits to the right, a brute to the left: the fresh rules' first fight.
            Self::FreshWarden
            | Self::FreshRanger
            | Self::FreshArcanist
            | Self::FreshCleric
            | Self::FreshDruid
            | Self::FreshNecromancer
            | Self::FreshRogue => {
                let templates = mmorpg_core::sandbox::opponent_templates();
                let group = |name: &str, count: u8, distance: u16, bearing: i16| {
                    templates
                        .iter()
                        .find(|(_, template, _)| template == name)
                        .map(|&(id, _, [low, high])| OpponentDto {
                            template: id.get(),
                            level: 4_u8.clamp(low, high),
                            count,
                            distance,
                            bearing,
                        })
                };
                Some(Fight {
                    opponents: vec![
                        group("Timber Wolf", 3, 1_000, 0)?,
                        group("Redbrand Bandit", 2, 1_400, 40)?,
                        group("Redbrand Brute", 1, 1_600, -40)?,
                    ],
                    ..Fight::training()
                })
            }
            _ => None,
        }
    }

    /// The hosted content with its RNG seed mixed with `seed`; seed 0 is the
    /// authored world's own seed.
    #[must_use]
    pub fn content(self, seed: u64) -> Arc<ZoneContent> {
        let content = hosted_content();
        let reseeded = content.rng_seed() ^ seed;
        let mut world = ZoneContent::clone(&content).with_rng_seed(reseeded);
        if self == Self::VillageErrands {
            // Keep the actual routes, items and work posts. Only the departure
            // times change, so the review need not wait for mid-morning.
            let mut routines = world.routines().to_vec();
            for (id, delay) in [(18, 3), (19, 6)] {
                let routine = routines
                    .iter_mut()
                    .find(|r| r.npc.get() == id)
                    .expect("Outpost resident");
                routine.errands[0].leave =
                    mmorpg_core::ZONE_START_TIME + delay * u32::from(mmorpg_core::TICK_HZ);
            }
            let closed = world
                .npcs()
                .iter()
                .filter(|n| world.closed_at_night(n.id))
                .map(|n| n.id)
                .collect();
            world = world
                .with_routines(routines, closed)
                .expect("Outpost review errands");
        }
        Arc::new(world)
    }

    /// The ephemeral character's record: a freshly created character of the
    /// scenario's class, with its starter gear, raised to the scenario level
    /// at full health and placed at the scenario location. It is built in a
    /// throwaway zone, so the scenario world's RNG is untouched.
    pub fn record(self, content: &Arc<ZoneContent>) -> Result<CharacterRecord, LocalZoneError> {
        let mut record = fresh_record(
            content,
            self.class(),
            self.level(),
            &format!("scenario-{}", self.name()),
            self.location(),
        )?;
        if self == Self::SunkenShrine {
            use mmorpg_core::greyhaven_vale::quests::{SCOUT_THE_LAKE, quest_named};
            // The chain through *Scout the Lake* turned in; the shrine quest accepted.
            record.quests = mmorpg_core::QuestLog {
                taught: Default::default(),
                entries: vec![mmorpg_core::QuestEntry {
                    quest: quest_named("The Sunken Shrine"),
                    progress: [0; mmorpg_core::MAX_QUEST_OBJECTIVES],
                }],
                completed: (1..=SCOUT_THE_LAKE.get())
                    .map(mmorpg_core::QuestId::new)
                    .collect(),
                outcomes: Default::default(),
            };
        }
        if matches!(self, Self::RedbrandDepths | Self::RedbrandThorn) {
            use mmorpg_core::greyhaven_vale::quests::GARRICK_REDBRAND_QUEST;
            record.quests = mmorpg_core::QuestLog {
                taught: Default::default(),
                entries: Vec::new(),
                completed: (1..=GARRICK_REDBRAND_QUEST.get())
                    .map(mmorpg_core::QuestId::new)
                    .collect(),
                outcomes: Default::default(),
            };
        }
        if self == Self::RedbrandCavern {
            use mmorpg_core::greyhaven_vale::quests::quest_named;
            // The Garrick chain through *Return to Greyhaven* turned in; quest 11 accepted.
            record.quests = mmorpg_core::QuestLog {
                taught: Default::default(),
                entries: vec![mmorpg_core::QuestEntry {
                    quest: quest_named("Deeper into the Hollow"),
                    progress: [0; mmorpg_core::MAX_QUEST_OBJECTIVES],
                }],
                completed: (1..=quest_named("Return to Greyhaven").get())
                    .map(mmorpg_core::QuestId::new)
                    .collect(),
                outcomes: Default::default(),
            };
        }
        if self == Self::GreyhavenDowns {
            use mmorpg_core::greyhaven_vale::quests::quest_named;
            // *The Wolfrun Cart* turned in; the errand to Barrowdown accepted.
            record.quests = mmorpg_core::QuestLog {
                taught: Default::default(),
                entries: vec![mmorpg_core::QuestEntry {
                    quest: quest_named("Word from the Downs"),
                    progress: [0; mmorpg_core::MAX_QUEST_OBJECTIVES],
                }],
                completed: [quest_named("The Wolfrun Cart")].into(),
                outcomes: Default::default(),
            };
        }
        record.quests.taught =
            mmorpg_core::apprenticeship::previously_taught(self.class().class, self.level());
        if self.class().class == PlayerClass::Warden && self.level() >= 6 {
            // Full rage, so every Warden ability can be tried at once (#582).
            record.resource = PlayerClass::Warden.resource().max(self.level());
        }
        if matches!(
            self,
            Self::RogueDaggers | Self::RogueThrows | Self::RogueRedbrands
        ) {
            // Full focus, so every Rogue ability can be tried at once (#603).
            record.resource = PlayerClass::Rogue.resource().max(self.level());
        }
        if matches!(
            self,
            Self::RangerMovingShots | Self::RangerRapidFire | Self::RangerPowerDraw
        ) {
            // Full focus, so every Ranger shot can be tried at once (#607).
            record.resource = PlayerClass::Ranger.resource().max(self.level());
        }
        if matches!(
            self,
            Self::ArcanistCasts | Self::NecromancerCasts | Self::ClericCasts | Self::DruidCasts
        ) {
            // A full pool, so every caster ability can be tried at once (#609).
            record.resource = self.class().class.resource().max(self.level());
        }
        if self == Self::WolfrunNotch {
            // In the notch itself, above the ground the terrain gives.
            record.location.position = WOLFRUN_NOTCH;
        }
        if self == Self::WardenRespawn {
            // One hit from the wolf kills; releasing the spirit rises at the graveyard.
            record.health = 1;
        }
        Ok(record)
    }
}

/// A freshly created character of `class` with its starter gear, raised to
/// `level` at full health and standing on the authored ground at
/// `location`. It is built in a throwaway zone, so the hosting world's RNG
/// is untouched.
pub(crate) fn fresh_record(
    content: &Arc<ZoneContent>,
    class: ClassChoice,
    level: u8,
    id: &str,
    ([x, z], facing): ([i32; 2], u16),
) -> Result<CharacterRecord, LocalZoneError> {
    let zone_error = LocalZoneError::Zone;
    let id = CharacterId::new(id.to_owned()).map_err(zone_error)?;
    let mut record = CharacterRecord::fresh(LOCAL_ZONE_ID, Arc::clone(content), class, id)
        .map_err(zone_error)?;
    // Outer-valley hills are physical (#159): stand on the authored ground, not inside it.
    // On the Redbrand quarry's wall or the basin rim's rock band (#1195), stand on its rock:
    // the band covers the terrain's step to the rim, so the terrain there lies inside it (#1580).
    let ground = content
        .definition()
        .terrain()
        .map_or(0, |terrain| terrain.height_at(x, z))
        .max(mmorpg_core::greyhaven_vale::landscape_rock_top([x, z]).unwrap_or(i32::MIN));
    record.level = level;
    record.experience = 0;
    record.location = CharacterLocation {
        zone_id: LOCAL_ZONE_ID,
        position: [x, ground + PLAYER_HALF_EXTENTS_UNITS[1], z],
        facing,
    };
    restore_health(&mut record);
    Ok(record)
}

/// Full health for the record's level and equipment.
pub(crate) fn restore_health(record: &mut CharacterRecord) {
    record.health = player_max_health(record.level) + record.equipment.totals().bonus_health();
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{CanonicalPlayerSnapshot, ZoneCommand, ZoneSimulation};

    fn players(zone: &ZoneSimulation) -> Vec<CanonicalPlayerSnapshot> {
        let mut players = zone.snapshot().unwrap().players;
        players.sort_by_key(|player| player.player_id);
        players
    }

    /// Every review scenario starts its character free (#1580): placed on the authored ground,
    /// never inside a rock, it settles grounded, a jump lifts it or grabs the climbable face it
    /// faces, and it can walk off. Low headroom and a guarded or barred facing pass: the jump
    /// need only leave the ground, and any of the facing and four directions may carry it a
    /// metre. One body per distinct start, at its scenario's level and health, shares each
    /// zone, so the check stays cheap.
    #[test]
    fn every_scenario_starts_free() {
        let content = hosted_content();
        let mut starts: Vec<(&str, CharacterRecord)> = Vec::new();
        for scenario in Scenario::VARIANTS {
            let record = scenario.record(&content).unwrap();
            let at = record.location.position;
            if !starts
                .iter()
                .any(|(_, other)| other.location.position == at)
            {
                starts.push((scenario.name(), record));
            }
        }
        let mut zone = ZoneSimulation::with_content(LOCAL_ZONE_ID, Arc::clone(&content)).unwrap();
        for id in 1..=starts.len() as u32 {
            zone.add_player(id).unwrap();
        }
        let mut state = zone.snapshot().unwrap();
        for player in &mut state.players {
            let record = &starts[(player.player_id - 1) as usize].1;
            player.position = record.location.position.map(|axis| axis as f32);
            player.facing = record.location.facing;
            player.combat.level = record.level;
            player.combat.health = record.health;
        }
        let mut settling = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
        for _ in 0..150 {
            settling.advance_tick().unwrap();
        }
        let settled = settling.snapshot().unwrap();
        let rest = players(&settling);
        // Each body's highest point, whether it held a face, and how far it ended from rest.
        let trying = |command: &dyn Fn(u16) -> ZoneCommand, ticks: usize| {
            let mut zone =
                ZoneSimulation::from_snapshot(settled.clone(), Arc::clone(&content)).unwrap();
            for (index, (_, record)) in starts.iter().enumerate() {
                let command = command(record.location.facing);
                zone.apply_command(index as u32 + 1, 1, command).unwrap();
            }
            let mut peak: Vec<f32> = rest.iter().map(|player| player.position[1]).collect();
            let mut held = vec![false; rest.len()];
            for _ in 0..ticks {
                zone.advance_tick().unwrap();
                for ((peak, held), player) in peak.iter_mut().zip(&mut held).zip(players(&zone)) {
                    *peak = peak.max(player.position[1]);
                    *held |= player.combat.traversal.holds();
                }
            }
            let moved: Vec<f32> = rest
                .iter()
                .zip(players(&zone))
                .map(|(from, to)| {
                    (0..3)
                        .map(|axis| (to.position[axis] - from.position[axis]).powi(2))
                        .sum::<f32>()
                        .sqrt()
                })
                .collect();
            (peak, held, moved)
        };
        let (peak, held, _) = trying(&|_| ZoneCommand::Jump, 40);
        let walk = |facing: u16| ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing,
        };
        let mut farthest = vec![0.0_f32; starts.len()];
        let ways: [&dyn Fn(u16) -> ZoneCommand; 5] = [
            &walk,
            &|_| walk(0),
            &|_| walk(16_384),
            &|_| walk(32_768),
            &|_| walk(49_152),
        ];
        for way in ways {
            let (.., moved) = trying(way, 60);
            for (farthest, moved) in farthest.iter_mut().zip(moved) {
                *farthest = farthest.max(moved);
            }
        }
        let mut failures = Vec::new();
        for (index, from) in rest.iter().enumerate() {
            let (name, record) = &starts[index];
            let at = record.location.position;
            if from.combat.health == 0 {
                failures.push(format!("{name} at {at:?} dies before it moves"));
            }
            if from.combat.landing.airborne {
                failures.push(format!("{name} at {at:?} rests airborne"));
            }
            if peak[index] - from.position[1] < 10.0 && !held[index] {
                failures.push(format!(
                    "{name} at {at:?}: a jump neither lifts it nor grabs"
                ));
            }
            if farthest[index] < 100.0 {
                failures.push(format!("{name} at {at:?}: no walk carries it a metre"));
            }
        }
        assert!(
            failures.is_empty(),
            "scenario starts not free:\n{}",
            failures.join("\n")
        );
    }
}
