//! Unit tables of zone content: creature templates, creature spawns and NPCs.
//! They are plain data; [`super::ZoneContent::new`] validates them once.

use crate::{CreatureId, CreatureTemplateId, NpcId};

/// Longest template or NPC name in bytes.
pub const MAX_UNIT_NAME_BYTES: usize = 64;
/// Upper bounds per content revision.
pub const MAX_CREATURE_TEMPLATES: usize = 256;
pub const MAX_CREATURE_SPAWNS: usize = 1_024;
pub const MAX_NPCS: usize = 256;
/// Largest wander radius around a spawn point (20 m).
pub const MAX_WANDER_RADIUS_UNITS: i32 = 2_000;
/// Largest creature half-extent on any axis (5 m).
pub const MAX_CREATURE_HALF_EXTENT_UNITS: i32 = 500;
/// A creature at least 1.4 m across (this half-width) is large (#297): it holds its ground while
/// idle and shoves smaller units it walks into.
pub const LARGE_CREATURE_HALF_WIDTH_UNITS: i32 = 70;

/// Creatures of one family assist each other.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum CreatureFamily {
    Wolf,
    Boar,
    Vermin,
    Marauder,
    Mirefin,
    Redbrand,
    /// Breakable props (#288): crates, barrels and fences. They never assist.
    Prop,
    /// Large creatures (#297): big bodies that body-block, shove smaller units and stomp.
    Ogre,
    /// The deep woods' bears (#889).
    Bear,
    /// The caves' spiders (#889).
    Spider,
    /// The marsh's ambushers (#889): they lie still until a player comes close.
    Lurker,
    /// The forest lynx (#989): an ambusher that stalks in and pounces from a few metres out.
    Lynx,
    /// The marsh adder (#990): an ambusher that coils, hisses and strikes at close range.
    Adder,
    /// The Greyfang cave bat (#995): it hangs at its roost and flies, diving at its target.
    Bat,
    /// The Fenwater river crayfish (#996): an armoured bank ambusher whose shell and claws
    /// turn blows at its front; it raises a claw slowly and pinches.
    Crayfish,
    /// The Southwood stag (#997): neutral but territorial, it grazes until a player comes too
    /// close, then lowers its antlers and charges.
    Stag,
    /// The Millbrook badger (#998): neutral, it keeps to its sett and hunkers low behind its
    /// guard; a player who crowds the sett or strikes it meets a claw-and-bite flurry.
    Badger,
    /// The Crown Foothills' highland ram (#999): neutral but territorial on its slope, it
    /// lowers its head and stamps, then rushes and butts, shoving what it strikes.
    Ram,
    /// The Heron Pool's bog toad (#1000): it spits a glob at range and hops onto a player who
    /// closes in.
    Toad,
}

impl CreatureFamily {
    /// Stable lower-case name for exports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Wolf => "wolf",
            Self::Boar => "boar",
            Self::Vermin => "vermin",
            Self::Marauder => "marauder",
            Self::Mirefin => "mirefin",
            Self::Redbrand => "redbrand",
            Self::Prop => "prop",
            Self::Ogre => "ogre",
            Self::Bear => "bear",
            Self::Spider => "spider",
            Self::Lurker => "lurker",
            Self::Lynx => "lynx",
            Self::Adder => "adder",
            Self::Bat => "bat",
            Self::Crayfish => "crayfish",
            Self::Stag => "stag",
            Self::Badger => "badger",
            Self::Ram => "ram",
            Self::Toad => "toad",
        }
    }

    /// Ambushers (#889) start fights only at [`crate::AMBUSH_RADIUS_UNITS`].
    #[must_use]
    pub const fn ambushes(self) -> bool {
        matches!(
            self,
            Self::Lurker | Self::Lynx | Self::Adder | Self::Bat | Self::Crayfish
        )
    }

    /// Pouncers (#989) begin their attack from [`crate::POUNCE_LEAP_UNITS`] beyond their reach,
    /// close in at a stalk, and leap the gap on the attack's lunge.
    #[must_use]
    pub const fn pounces(self) -> bool {
        matches!(self, Self::Lynx)
    }

    /// Territorial families (#997) are neutral, but a living player who comes within
    /// [`Self::territory_units`] of an idle one is a threat it engages.
    #[must_use]
    pub const fn territorial(self) -> bool {
        matches!(self, Self::Stag | Self::Badger | Self::Ram)
    }

    /// Families whose landed blow shoves its target [`crate::RAM_SHOVE_UNITS`] along the
    /// attacker's facing (#999), as a forced move the world resolves: the ram's butt.
    #[must_use]
    pub const fn shoves_on_contact(self) -> bool {
        matches!(self, Self::Ram)
    }

    /// How close (units) a player may come to an idle territorial creature before it engages:
    /// a stag's [`crate::TERRITORY_RADIUS_UNITS`] (#997), a badger's
    /// [`crate::SETT_RADIUS_UNITS`] (#998).
    #[must_use]
    pub const fn territory_units(self) -> i32 {
        match self {
            Self::Badger => crate::SETT_RADIUS_UNITS,
            _ => crate::TERRITORY_RADIUS_UNITS,
        }
    }

    /// Families whose guard drops while they attack (#998): the badger hunkers behind its
    /// guard between flurries, but rises out of it to claw and bite and stays open through
    /// the flurry's recovery.
    #[must_use]
    pub const fn guard_drops_to_attack(self) -> bool {
        matches!(self, Self::Badger)
    }

    /// Fliers (#995) are weightless: they hold their own height, roost above the ground and
    /// dive at their target ([`crate::flight`]).
    #[must_use]
    pub const fn flies(self) -> bool {
        matches!(self, Self::Bat)
    }

    /// Aquatic families swim in deep water and trail submerged players (#274).
    #[must_use]
    pub const fn swims(self) -> bool {
        matches!(self, Self::Mirefin)
    }
}

/// What a breakable prop is (#288).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum PropKind {
    Crate,
    Barrel,
    /// Explodes like Fire Blast when broken, so barrels chain-react.
    ExplosiveBarrel,
    Fence,
    /// A movable crate (#58): knockbacks and blasts slide it; it breaks like a crate.
    HeavyCrate,
    /// A movable sphere (#299): units roll it by walking into it, knockbacks and blasts send it
    /// fast, and it hurts what it rolls into at speed. It cannot be broken.
    Boulder,
    /// A permanent scarecrow used for combat practice.
    TrainingDummy,
}

impl PropKind {
    /// Whether gameplay impulses move it (#58).
    #[must_use]
    pub const fn movable(self) -> bool {
        matches!(self, Self::HeavyCrate | Self::Boulder)
    }

    /// Whether it rolls as a free sphere instead of sliding upright (#299).
    #[must_use]
    pub const fn rolls(self) -> bool {
        matches!(self, Self::Boulder)
    }

    /// The kind whose pieces it breaks into.
    #[must_use]
    pub const fn debris(self) -> Self {
        match self {
            Self::HeavyCrate => Self::Crate,
            other => other,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Crate => "crate",
            Self::Barrel => "barrel",
            Self::ExplosiveBarrel => "explosive_barrel",
            Self::Fence => "fence",
            Self::HeavyCrate => "heavy_crate",
            Self::Boulder => "boulder",
            Self::TrainingDummy => "training_dummy",
        }
    }

    /// Stable wire and fingerprint code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Crate => 0,
            Self::Barrel => 1,
            Self::ExplosiveBarrel => 2,
            Self::Fence => 3,
            Self::HeavyCrate => 4,
            Self::Boulder => 5,
            Self::TrainingDummy => 6,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Crate),
            1 => Some(Self::Barrel),
            2 => Some(Self::ExplosiveBarrel),
            3 => Some(Self::Fence),
            4 => Some(Self::HeavyCrate),
            5 => Some(Self::Boulder),
            6 => Some(Self::TrainingDummy),
            _ => None,
        }
    }
}

/// Whether a creature starts fights.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum CreatureBehaviour {
    /// Engages the nearest living player within its aggro radius.
    Aggressive,
    /// Engages only when attacked.
    Neutral,
    /// A breakable prop (#288): a targetable unit with a little health that never moves or
    /// fights, gives no experience or loot, and breaks into debris.
    Prop(PropKind),
}

impl CreatureBehaviour {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Aggressive => "aggressive",
            Self::Neutral => "neutral",
            Self::Prop(_) => "prop",
        }
    }

    /// The prop kind of a breakable.
    #[must_use]
    pub const fn prop(self) -> Option<PropKind> {
        match self {
            Self::Prop(kind) => Some(kind),
            Self::Aggressive | Self::Neutral => None,
        }
    }
}

/// Numbers and shape shared by every creature of one kind. Health and damage
/// are given at `min_level`; each level above it adds the per-level amounts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreatureTemplate {
    pub id: CreatureTemplateId,
    pub name: String,
    pub family: CreatureFamily,
    pub behaviour: CreatureBehaviour,
    pub min_level: u8,
    pub max_level: u8,
    pub elite: bool,
    pub health: u32,
    pub health_per_level: u32,
    /// Inclusive melee damage range at `min_level`.
    pub damage: [u16; 2],
    pub damage_per_level: u16,
    pub swing_ticks: u16,
    /// Ticks from death to respawn; at least the corpse duration.
    pub respawn_ticks: u32,
    /// Collision box; its feet rest on y = 0 at the spawn point.
    pub half_extents: [i32; 3],
}

impl CreatureTemplate {
    /// Maximum health at `level`, clamped into the template's level range.
    /// Validation proves the maximum level cannot overflow.
    #[must_use]
    pub const fn max_health(&self, level: u8) -> u32 {
        let above = self.levels_above_min(level);
        self.health + self.health_per_level * above as u32
    }

    /// Inclusive melee damage range at `level`, clamped like [`Self::max_health`].
    #[must_use]
    pub const fn damage_at(&self, level: u8) -> [u16; 2] {
        let bonus = self.damage_per_level * self.levels_above_min(level) as u16;
        [self.damage[0] + bonus, self.damage[1] + bonus]
    }

    /// The prop kind of a breakable template.
    #[must_use]
    pub const fn prop(&self) -> Option<PropKind> {
        self.behaviour.prop()
    }

    /// The half-width of its upright body (the larger horizontal half extent).
    #[must_use]
    pub const fn half_width(&self) -> i32 {
        let [x, _, z] = self.half_extents;
        if x > z { x } else { z }
    }

    /// Whether it is a large creature (#297) that shoves smaller units; props never are.
    #[must_use]
    pub const fn is_large(&self) -> bool {
        self.prop().is_none() && self.half_width() >= LARGE_CREATURE_HALF_WIDTH_UNITS
    }

    /// The collision box of a unit facing `facing`: a facing nearer a quarter turn than a
    /// half turn swaps the X and Z extents, so a fence runs along its facing's side.
    #[must_use]
    pub const fn body_half_extents(&self, facing: u16) -> [i32; 3] {
        crate::trig::turn_extents(self.half_extents, crate::trig::nearest_quarter(facing))
    }

    const fn levels_above_min(&self, level: u8) -> u8 {
        let level = if level > self.max_level {
            self.max_level
        } else {
            level
        };
        level.saturating_sub(self.min_level)
    }
}

/// One creature placement. The creature it hosts has the same ID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreatureSpawn {
    pub id: CreatureId,
    pub template: CreatureTemplateId,
    /// Feet position on y = 0, XZ in units.
    pub position: [i32; 2],
    pub facing: u16,
    /// Idle creatures wander within this XZ distance of `position`.
    pub wander_radius: i32,
    /// An inclusive level range inside the template's that this spawn rolls instead (#160),
    /// e.g. the Greyfang cavern's tougher Redbrands; `None` rolls the template's whole range.
    pub levels: Option<[u8; 2]>,
}

impl CreatureSpawn {
    /// The inclusive level range this spawn rolls.
    #[must_use]
    pub fn level_range(&self, template: &CreatureTemplate) -> [u8; 2] {
        self.levels
            .unwrap_or([template.min_level, template.max_level])
    }
}

/// What an NPC does for players; later steps give each role behaviour.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum NpcRole {
    QuestGiver,
    Vendor,
    SpiritHealer,
    Guard,
    Resident,
}

impl NpcRole {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::QuestGiver => "quest_giver",
            Self::Vendor => "vendor",
            Self::SpiritHealer => "spirit_healer",
            Self::Guard => "guard",
            Self::Resident => "resident",
        }
    }
}

/// A friendly, unattackable character standing at a post. NPCs have
/// character-sized fixed bodies and no AI yet.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Npc {
    pub id: NpcId,
    pub name: String,
    pub role: NpcRole,
    pub level: u8,
    /// Feet position on y = 0, XZ in units.
    pub position: [i32; 2],
    pub facing: u16,
}
