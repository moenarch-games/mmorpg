//! The combat sandbox (#1783, Atlas 5.6.i1783): a private, roomy instance a trainee enters
//! alone from the Outpost training yard's dummy menu, to spawn any creature and fight it, or a
//! sparring partner, on a flat walled floor.
//!
//! A sandbox zone runs the shared zone rules: a game's creature templates, abilities and timed
//! combat ([`floor`]; Greyhaven's sandbox is `mmorpg_greyhaven::sandbox`), players allowed
//! to fight each other (the partner). Its content is marked [`crate::ZoneContent::is_sandbox`],
//! so kills earn no experience, quest or mastery credit and nothing drops: it cannot be farmed.
//! The fight is data ([`Opponent`]s and the world seed), so the same setup and seed always
//! build the same fight.
//!
//! The zone only answers the sandbox controls ([`crate::training::Control::EnterSandbox`],
//! [`crate::training::Control::LeaveSandbox`]) by queuing a [`SandboxMove`] for a host that
//! opens sandboxes ([`ZoneSimulation::enable_sandbox_entry`]); the host moves the character
//! through the ordinary fenced transfer and restores the record that entered when it leaves.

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
/// Player spawn slots of a page's own sandbox, whose arrivals stand at [`START`] instead: in the
/// pen behind the floor, out of every opponent's way.
const SPAWN_GRID: SpawnGrid = SpawnGrid {
    origin: [-1_550, 2_300],
    columns: 32,
    spacing: 100,
};
/// Player spawn slots of a sandbox a zone host runs (#1945), whose players arrive as in any zone:
/// on the fight floor's south half.
const HOSTED_SPAWN_GRID: SpawnGrid = SpawnGrid {
    origin: [-1_550, 300],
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

fn definition(spawns: SpawnGrid) -> Result<ZoneDefinition, ZoneError> {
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
    ZoneDefinition::with_spawn_grid(STANDARD_GRAVITY, spawns, colliders)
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

/// A game's creature templates as a sandbox spawns them: each from its own minimum level up to
/// the highest player level (#1783). Above its authored range it keeps its per-level growth, as
/// far as its swing damage stays in range.
#[must_use]
pub fn spawnable(templates: Vec<crate::CreatureTemplate>) -> Vec<crate::CreatureTemplate> {
    templates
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

/// The sandbox's floor with `opponents` of `templates` ([`spawnable`] ones): validated like any
/// zone's, so an opponent standing in a wall or another body is refused. Players may fight each
/// other (the partner), and the content is [`ZoneContent::is_sandbox`]; the game adds its
/// creatures' abilities, its feel and its seed. Players of a `hosted` one arrive on the floor by
/// its spawn slots; a page puts its own trainee at [`START`].
///
/// # Errors
/// An unknown template, too many creatures or a placement the content refuses.
pub fn floor(
    templates: Vec<crate::CreatureTemplate>,
    opponents: &[Opponent],
    hosted: bool,
) -> Result<ZoneContent, ZoneError> {
    let spawns = spawns(opponents, &templates)?;
    Ok(ZoneContent::new(
        definition(if hosted {
            HOSTED_SPAWN_GRID
        } else {
            SPAWN_GRID
        })?,
        ZoneAreas::default(),
        templates,
        spawns,
        Vec::new(),
        GRAVEYARD,
    )?
    .with_player_combat(crate::PlayerCombatPolicy::FreeForAll)
    .with_sandbox())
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

    #[test]
    fn opponents_stand_ahead_of_the_start_facing_it() {
        let (at, facing) = placement(1_000, 0);
        assert_eq!(at, [START[0], START[1] - 1_000]);
        assert_eq!(facing, 0);
        let (right, _) = placement(1_000, 90);
        assert_eq!(right[1], START[1]);
        assert_ne!(right[0], START[0]);
    }
}
