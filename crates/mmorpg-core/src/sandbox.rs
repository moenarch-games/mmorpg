//! The combat sandbox (#1783, Atlas 5.6.i1783): a private, roomy instance a trainee enters
//! alone from the Outpost training yard's dummy menu, to spawn any creature and fight it, or a
//! sparring partner, on a flat walled floor.
//!
//! A sandbox zone runs the shared zone rules: Greyhaven's creature templates, abilities and
//! timed combat, players allowed to fight each other (the partner). Its content is marked
//! [`crate::ZoneContent::is_sandbox`], so kills earn no experience, quest or mastery credit and
//! nothing drops: it cannot be farmed. The fight is data ([`Opponent`]s and the world seed), so
//! the same setup and seed always build the same fight.
//!
//! The zone only answers the sandbox controls ([`crate::training::Control::EnterSandbox`],
//! [`crate::training::Control::LeaveSandbox`]) by queuing a [`SandboxMove`] for a host that
//! opens sandboxes ([`ZoneSimulation::enable_sandbox_entry`]); the host moves the character
//! through the ordinary fenced transfer and restores the record that entered when it leaves.

use std::sync::{Arc, LazyLock};

use sim_foundation::trig;

use crate::{
    CreatureId, CreatureSpawn, CreatureTemplateId, ErrorCode, PlayerId, STANDARD_GRAVITY,
    SpawnGrid, StaticCollider, ZoneAreas, ZoneContent, ZoneDefinition, ZoneError, ZoneEvent,
    ZoneId, ZoneSimulation, training::Control,
};

/// The sandbox zone. Each host plays its own private copy; it never hands one to another host.
pub const ZONE_ID: ZoneId = ZoneId::new(910);
/// The fight floor's half width (X) and its north edge (−Z), in units.
const HALF_WIDTH: i32 = 4_000;
const NORTH: i32 = -4_000;
/// The fight floor's south edge, behind which the spawn-slot pen lies.
const SOUTH: i32 = 2_000;
/// The pen's south edge.
const PEN_SOUTH: i32 = 4_000;
const WALL_HALF_HEIGHT: i32 = 200;
const WALL_HALF_THICKNESS: i32 = 50;
/// Where the trainee stands at the start of every fight (feet XZ), facing north (−Z).
pub const START: [i32; 2] = [0, 1_000];
pub const START_FACING: u16 = 32_768;
/// Where a fallen trainee's spirit rises, beside the start.
const GRAVEYARD: [i32; 2] = [0, 1_700];
/// Player spawn slots, unused by the sandbox's arrivals, stand in the pen behind the floor.
const SPAWN_GRID: SpawnGrid = SpawnGrid {
    origin: [-1_550, 2_300],
    columns: 32,
    spacing: 100,
};
/// At most this many creatures stand in one fight.
pub const MAX_OPPONENTS: usize = 32;
/// The farthest an opponent stands from the start, in centimetres.
pub const MAX_DISTANCE: u16 = 3_000;

/// The walls closing the floor and the pen, as `(centre, half extents)` in XZ: the floor's west,
/// east and north walls, the wall between floor and pen, and the pen's south wall. Scenery draws
/// them as palisades.
#[must_use]
pub const fn walls() -> [([i32; 2], [i32; 2]); 5] {
    let side = WALL_HALF_THICKNESS;
    let middle = (NORTH + PEN_SOUTH) / 2;
    let half_depth = (PEN_SOUTH - NORTH) / 2 + 2 * side;
    [
        ([-HALF_WIDTH - side, middle], [side, half_depth]),
        ([HALF_WIDTH + side, middle], [side, half_depth]),
        ([0, NORTH - side], [HALF_WIDTH, side]),
        ([0, SOUTH + side], [HALF_WIDTH, side]),
        ([0, PEN_SOUTH + side], [HALF_WIDTH, side]),
    ]
}

fn definition() -> Result<ZoneDefinition, ZoneError> {
    let mut colliders = vec![StaticCollider {
        id: 1,
        position: [0, -50, 0],
        half_extents: [HALF_WIDTH + 500, 50, PEN_SOUTH - NORTH],
    }];
    colliders.extend(
        (2..)
            .zip(walls())
            .map(|(id, (centre, half))| StaticCollider {
                id,
                position: [centre[0], WALL_HALF_HEIGHT, centre[1]],
                half_extents: [half[0], WALL_HALF_HEIGHT, half[1]],
            }),
    );
    ZoneDefinition::with_spawn_grid(STANDARD_GRAVITY, SPAWN_GRID, colliders)
}

/// One group of opponents: `count` creatures of `template` at `level`, standing abreast
/// `distance` centimetres from the start at `bearing` degrees from the trainee's starting facing
/// (positive to its right), facing the start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Opponent {
    pub template: CreatureTemplateId,
    pub level: u8,
    pub count: u8,
    pub distance: u16,
    pub bearing: i16,
}

/// The XZ point `distance` centimetres from [`START`] at `bearing` degrees from its facing, and
/// the yaw from there back toward the start.
#[must_use]
pub fn placement(distance: u16, bearing: i16) -> ([i32; 2], u16) {
    // A character's right is its yaw less a quarter turn (`sim_movement::walk::move_offset`).
    let turn = i64::from(bearing.rem_euclid(360)) * 65_536 / 360;
    let yaw = START_FACING.wrapping_sub(u16::try_from(turn).unwrap_or(0));
    let (x, z) = trig::direction(yaw);
    let distance = i32::from(distance.min(MAX_DISTANCE));
    let at = [
        START[0] + trig::checked_scale(distance, x).unwrap_or(0),
        START[1] + trig::checked_scale(distance, z).unwrap_or(0),
    ];
    (at, yaw.wrapping_add(32_768))
}

/// Whether a body `half` units across standing with its centre at `at` (XZ) is wholly on the
/// fight floor: inside its palisades, not in them or in the spawn-slot pen behind (#1794).
#[must_use]
pub const fn on_floor(at: [i32; 2], half: i32) -> bool {
    at[0] >= -HALF_WIDTH + half
        && at[0] <= HALF_WIDTH - half
        && at[1] >= NORTH + half
        && at[1] <= SOUTH - half
}

/// Greyhaven's creature templates, each spawnable from its own minimum level up to the highest
/// player level (#1783): above its authored range it keeps its per-level growth, as far as its
/// swing damage stays in range.
fn templates() -> Vec<crate::CreatureTemplate> {
    crate::greyhaven_vale::units::creature_templates()
        .into_iter()
        .map(|mut template| {
            let top = template.max_level.max(crate::MAX_PLAYER_LEVEL);
            let levels = u16::from(top - template.min_level);
            let damage = template
                .damage_per_level
                .checked_mul(levels)
                .and_then(|bonus| template.damage[1].checked_add(bonus));
            if template.prop().is_none()
                && damage.is_some_and(|damage| damage <= crate::unit::MAX_SWING_DAMAGE)
            {
                template.max_level = top;
            }
            template
        })
        .collect()
}

/// One way to arm a sandbox fighter under the fresh rules (#1908): the items its two hands
/// hold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FightKitItems {
    /// What the kit is called: "Sword and shield", "Mace".
    pub name: &'static str,
    /// The fight weapon the main-hand item names, and whether a shield is carried beside it.
    pub weapon: crate::FightWeapon,
    pub shield: bool,
    pub main_hand: crate::ItemId,
    /// The shield item, for a kit that carries one.
    pub off_hand: Option<crate::ItemId>,
}

/// The kits the sandbox offers as shortcuts and the fight lab measures, in the approved demo's
/// order: a name, the fight weapon, and whether a shield goes with it.
const FIGHT_KITS: [(&str, &str, bool); 13] = [
    ("Sword and shield", "sword", true),
    ("Bow", "bow", false),
    ("Staff", "staff", false),
    ("Wand", "wand", false),
    ("Daggers", "daggers", false),
    ("Greatsword", "greatsword", false),
    ("Axes", "axes", false),
    ("Sword", "sword", false),
    ("Dagger", "dagger", false),
    ("Mace", "mace", false),
    ("Spear", "spear", false),
    ("Maul", "maul", false),
    ("Great axe", "greataxe", false),
];

/// The sandbox's fight kits (#1908): every fight weapon as items a fighter equips, the sword
/// with a shield and without. Each kit holds the plainest catalog item that names its fight
/// weapon (the least valuable, the lowest ID among equals: the starters where they exist) and,
/// with a shield, the plainest shield. A weapon no item names yet has no kit.
#[must_use]
pub fn fight_kits() -> Vec<FightKitItems> {
    let plainest = |fits: &dyn Fn(&crate::ItemTemplate) -> bool| {
        crate::item_catalog()
            .iter()
            .filter(|item| fits(item))
            .min_by_key(|item| {
                let copper = crate::item_value(item.id).map_or(u32::MAX, |value| value.copper);
                (copper, item.id)
            })
            .map(|item| item.id)
    };
    let shield_item = plainest(&|item| item.shield);
    FIGHT_KITS
        .iter()
        .filter_map(|&(name, weapon, shield)| {
            let weapon = crate::FightWeapon::named(weapon)?;
            let main_hand = plainest(&|item| item.fight == Some(weapon))?;
            let off_hand = if shield { Some(shield_item?) } else { None };
            Some(FightKitItems {
                name,
                weapon,
                shield,
                main_hand,
                off_hand,
            })
        })
        .collect()
}

/// The creatures a sandbox fight may spawn (Greyhaven's, #1783), as `(id, name, levels)`.
#[must_use]
pub fn opponent_templates() -> Vec<(CreatureTemplateId, String, [u8; 2])> {
    templates()
        .into_iter()
        .map(|template| {
            (
                template.id,
                template.name,
                [template.min_level, template.max_level],
            )
        })
        .collect()
}

/// The creatures of a fight: each group abreast across its bearing, one body width and a half
/// metre apart, in group order. Levels clamp into the template's spawnable range.
fn spawns(
    opponents: &[Opponent],
    templates: &[crate::CreatureTemplate],
) -> Result<Vec<CreatureSpawn>, ZoneError> {
    let mut spawns = Vec::new();
    for opponent in opponents {
        let template = templates
            .iter()
            .find(|template| template.id == opponent.template)
            .ok_or_else(|| {
                ZoneError::new(format!("no creature template {}", opponent.template.get()))
            })?;
        let level = opponent.level.clamp(template.min_level, template.max_level);
        let (centre, facing) = placement(opponent.distance, opponent.bearing);
        // Abreast: across the line from the start, perpendicular to the bearing.
        let (across_x, across_z) = trig::direction(facing.wrapping_add(16_384));
        let spacing = 2 * template.half_extents[0].max(template.half_extents[2]) + 50;
        let count = i32::from(opponent.count.max(1));
        for index in 0..count {
            if spawns.len() >= MAX_OPPONENTS {
                return Err(ZoneError::new(format!(
                    "a sandbox fight holds at most {MAX_OPPONENTS} creatures"
                )));
            }
            let offset = (2 * index - (count - 1)) * spacing / 2;
            let id = u32::try_from(spawns.len() + 1).unwrap_or(u32::MAX);
            let position = [
                centre[0] + trig::checked_scale(offset, across_x).unwrap_or(0),
                centre[1] + trig::checked_scale(offset, across_z).unwrap_or(0),
            ];
            // The pen behind the south palisade is open floor the content accepts, but walled
            // off from the fight (#1794).
            let half = template.half_extents[0].max(template.half_extents[2]);
            if !on_floor(position, half) {
                return Err(ZoneError::new(format!(
                    "{} {} stands off the fight floor",
                    template.name,
                    index + 1
                )));
            }
            spawns.push(CreatureSpawn {
                id: CreatureId::new(id),
                template: template.id,
                position,
                facing,
                wander_radius: 0,
                levels: Some([level, level]),
            });
        }
    }
    Ok(spawns)
}

/// The sandbox's content with `opponents`: validated like any zone's, so an opponent standing
/// in a wall or another body is refused.
///
/// # Errors
/// An unknown template, too many creatures or a placement the content refuses.
pub fn content(opponents: &[Opponent]) -> Result<Arc<ZoneContent>, ZoneError> {
    content_with(opponents, false)
}

/// [`content`], played by the fresh fighting rules when `fresh` (#1896, Atlas 5.2.i1896): the
/// same floor, creatures and feel, with [`crate::fight_rules`] bound, so its fighters answer
/// [`crate::ZoneCommand::Fight`], a blow that connects always lands, and the class bar is
/// built by hits. A fight names which rules it plays by, so its replay builds the same content.
///
/// # Errors
/// As [`content`].
pub fn content_with(opponents: &[Opponent], fresh: bool) -> Result<Arc<ZoneContent>, ZoneError> {
    content_with_clips(opponents, fresh, false)
}

/// An opt-in fight using the original sword combo and wolf clips. The host still owns all movement and hits.
pub fn content_with_clips(
    opponents: &[Opponent],
    fresh: bool,
    authored: bool,
) -> Result<Arc<ZoneContent>, ZoneError> {
    crate::greyhaven_vale::install();
    let templates = templates();
    let spawns = spawns(opponents, &templates)?;
    let content = ZoneContent::new(
        definition()?,
        ZoneAreas::default(),
        templates,
        spawns,
        Vec::new(),
        GRAVEYARD,
    )?
    .with_rng_seed(crate::greyhaven_vale::RNG_SEED)
    .with_player_combat(crate::PlayerCombatPolicy::FreeForAll)
    .with_sandbox()
    // The same strikes, creature abilities and shields as Greyhaven's (#1783).
    .with_timed_combat(crate::TimedCombat::ARENA)?
    .with_creature_abilities(crate::greyhaven_vale::units::creature_abilities())?
    .with_shielded(crate::greyhaven_vale::units::greyhaven_shielded())?
    // Greyhaven's movement feel, so a roll passes through a charge as it does there (#1770).
    .with_movement_feel(crate::movement_feel().walk)
    // Greyhaven's queue window, aim magnetism and reach tolerance (#1840), so the sandbox is
    // the shipped combat feel; a feel panel still retunes it live (#1834).
    .with_combat_rules(crate::combat_feel().rules)?
    // Greyhaven travellers keep their quest logs here; the quests wait.
    .with_carried_quests(crate::greyhaven_vale::quests::quests());
    let content = if fresh {
        // The demo's enemies fight on their skeletons (#1916).
        content
            .with_fight_rules(if authored {
                crate::content::fight::authored_rules()
            } else {
                crate::fight_rules()
            })
            .with_foes(crate::greyhaven_vale::units::foes())?
    } else {
        content
    };
    Ok(Arc::new(content))
}

static EMPTY: LazyLock<Arc<ZoneContent>> =
    LazyLock::new(|| content(&[]).expect("the empty combat sandbox is valid"));

/// The sandbox without opponents: what clients present for [`ZONE_ID`].
#[must_use]
pub fn empty() -> Arc<ZoneContent> {
    Arc::clone(&EMPTY)
}

/// A move a sandbox control asks of the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SandboxMove {
    /// From the training yard into a fresh sandbox.
    Enter,
    /// Out of the sandbox, back to the yard.
    Leave,
}

impl ZoneSimulation {
    /// Lets this zone's trainees ask for the combat sandbox (#1783): the host resolves the moves
    /// ([`Self::take_sandbox_moves`]). Without it the sandbox controls are refused.
    pub fn enable_sandbox_entry(&mut self) {
        self.transfers.sandbox_entry_enabled = true;
    }

    /// Starts a sandbox fighter combat-ready (#1838): its weapon drawn, as a draw command would,
    /// but before the fight's first snapshot and without a command sequence. The host calls it
    /// as a fighter enters, resets or joins as the partner; threat and combat stay untouched,
    /// and the fighter may sheathe as anywhere.
    ///
    /// # Errors
    /// Outside sandbox content, or for a player not in the zone.
    pub fn ready_sandbox_fighter(&mut self, player_id: PlayerId) -> Result<(), ZoneError> {
        if !self.content.is_sandbox() {
            return Err(ZoneError::new("only a sandbox readies its fighters"));
        }
        let player = self
            .players
            .get_mut(&player_id)
            .ok_or_else(|| ZoneError::new("the sandbox fighter is absent"))?;
        player.weapon_drawn = player.is_alive();
        Ok(())
    }

    /// Whether a player is alive; `None` for one not in the zone. A sandbox partner reads it.
    #[must_use]
    pub fn player_is_alive(&self, player_id: PlayerId) -> Option<bool> {
        self.players
            .get(&player_id)
            .map(crate::zone::PlayerState::is_alive)
    }

    /// The events addressed to a player this tick (#1784), as its projection carries them: the
    /// sandbox recording reads its fighters' to mark the timeline. Empty for one not in the zone.
    #[must_use]
    pub fn player_events(&self, player_id: PlayerId) -> &[crate::ZoneEvent] {
        self.players
            .get(&player_id)
            .map_or(&[], |player| player.events.as_slice())
    }

    /// The sandbox moves players asked for since the last call, in player order.
    pub fn take_sandbox_moves(&mut self) -> Vec<(PlayerId, SandboxMove)> {
        std::mem::take(&mut self.transfers.sandbox_moves)
            .into_iter()
            .filter(|(player, _)| self.players.contains_key(player))
            .collect()
    }

    /// Answers a training control in the authoritative zone (#1783): the sandbox moves, and in a
    /// sandbox the trainee's refills. Returns whether it handled `control`.
    pub(crate) fn sandbox_control(&mut self, player_id: PlayerId, control: Control) -> bool {
        let sandbox = self.content.is_sandbox();
        if !sandbox && !control.moves_to_sandbox() {
            return false;
        }
        let refusal = match control {
            Control::EnterSandbox if sandbox || !self.transfers.sandbox_entry_enabled => {
                Some(ErrorCode::NotReady)
            }
            Control::EnterSandbox if !self.in_training_yard(player_id) => {
                Some(ErrorCode::OutOfRange)
            }
            Control::EnterSandbox
                if !self.training_eligible(player_id, self.player_in_combat(player_id)) =>
            {
                Some(ErrorCode::InCombat)
            }
            Control::EnterSandbox => {
                self.transfers
                    .sandbox_moves
                    .insert(player_id, SandboxMove::Enter);
                None
            }
            Control::LeaveSandbox if !sandbox || !self.transfers.sandbox_entry_enabled => {
                Some(ErrorCode::NotReady)
            }
            Control::LeaveSandbox => {
                self.transfers
                    .sandbox_moves
                    .insert(player_id, SandboxMove::Leave);
                None
            }
            Control::RefillResource | Control::ResetResource | Control::ResetCooldowns => {
                self.refill_in_sandbox(player_id, control);
                None
            }
            Control::ClearStats => None,
        };
        if let Some(code) = refusal {
            self.notify(player_id, ZoneEvent::Error { code, target: None });
        }
        true
    }

    /// A sandbox refill: the class resource to its maximum (or its start) with full health, or
    /// every cooldown ready.
    fn refill_in_sandbox(&mut self, player_id: PlayerId, control: Control) {
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        if !player.is_alive() {
            return;
        }
        if control == Control::ResetCooldowns {
            player.global_cooldown = 0;
            player.global_cooldown_total = 0;
            player.cooldowns.clear();
            return;
        }
        player.health = player.max_health();
        if let Some(choice) = player.class {
            let kind = choice.class.resource();
            player.resource = crate::class::ResourceClock {
                value: if control == Control::RefillResource {
                    kind.max(player.level)
                } else {
                    kind.start(player.level)
                },
                ..Default::default()
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(name: &str) -> u32 {
        opponent_templates()
            .into_iter()
            .find(|(_, found, _)| found == name)
            .unwrap()
            .0
            .get()
    }

    fn opponent(template: u32, count: u8, distance: u16, bearing: i16) -> Opponent {
        Opponent {
            template: CreatureTemplateId::new(template),
            level: 3,
            count,
            distance,
            bearing,
        }
    }

    #[test]
    fn the_same_fight_builds_the_same_content_and_an_empty_one_is_valid() {
        let boars = [opponent(template("Young Boar"), 3, 1_000, 0)];
        let a = content(&boars).unwrap();
        let b = content(&boars).unwrap();
        assert_eq!(a.revision(), b.revision());
        assert_eq!(a.creature_spawns().len(), 3);
        assert!(a.is_sandbox());
        assert_ne!(empty().revision(), a.revision());
    }

    #[test]
    fn every_fight_moves_and_fights_by_greyhavens_shipped_feel() {
        // #1840: the sandbox is the shipped combat feel, not the code default.
        let greyhaven = crate::greyhaven_vale::content();
        assert_ne!(greyhaven.combat_rules(), crate::CombatRules::NONE);
        let boars = [opponent(template("Young Boar"), 2, 1_000, 0)];
        for sandbox in [empty(), content(&boars).unwrap()] {
            assert_eq!(sandbox.combat_rules(), greyhaven.combat_rules());
            assert_eq!(sandbox.movement_feel(), greyhaven.movement_feel());
        }
    }

    #[test]
    fn opponents_stand_ahead_of_the_start_facing_it() {
        let (at, facing) = placement(1_000, 0);
        assert_eq!(at, [START[0], START[1] - 1_000]);
        assert_eq!(facing, 0);
        let (right, _) = placement(1_000, 90);
        assert_eq!(right[1], START[1]);
        assert_ne!(right[0], START[0]);
    }

    #[test]
    fn a_placement_inside_a_wall_or_too_many_creatures_is_refused() {
        let boar = template("Young Boar");
        assert!(content(&[opponent(boar, 1, 3_000, 180)]).is_err());
        // Wholly inside the walled pen behind the south palisade (#1794).
        assert!(content(&[opponent(boar, 1, 2_000, 180)]).is_err());
        assert!(content(&[opponent(boar, 1, 800, 180)]).is_ok());
        assert!(content(&[opponent(boar, 33, 2_000, 0)]).is_err());
        assert!(content(&[opponent(99_999, 1, 1_000, 0)]).is_err());
    }
}
