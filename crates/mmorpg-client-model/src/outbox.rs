//! The movement outbox: which movement commands the current input needs.
//!
//! Held movement and swim rise go out when they change, facing-only changes
//! (camera drags) at most once per server tick, and the current intent is
//! resent periodically so a lost datagram, a key release included, is
//! corrected. While the player fights ([`keeps_aim`]) the reticle's aim goes out
//! by the same rule beside the facing the keys walk from: close to an enemy the
//! two are up to 50 degrees apart (#2098). Jumps and dodge rolls are press
//! counters, so coalesced input can merge presses but never replay them. While
//! the player is dead nothing held moves the released spirit: the intent is zero
//! at the last sent facing and presses are dropped. It performs no I/O and
//! allocates nothing.
use mmorpg_core::{FightAim, FightInput, TICK_HZ, ZoneCommand};

/// Periodic resend of the current intent.
pub const RESEND_INTERVAL_MS: f64 = 50.0;
/// Facing-only and aim changes go out at most once per server tick each.
pub const FACING_INTERVAL_MS: f64 = 1_000.0 / TICK_HZ as f64;
/// How long a fighting input alone keeps the aim current: time for a projection to say what the zone's
/// fighter made of it.
const AIM_AFTER_INPUT_MS: f64 = 500.0;

/// Whether a client keeps the zone's aim current (#2098): while the projected fighter is `aiming`
/// ([`mmorpg_core::FightBar::aiming`]), and between a fighting input and the first projection
/// that answers it, `since_input_ms` being the time since the last one.
#[must_use]
pub fn keeps_aim(aiming: bool, since_input_ms: f64) -> bool {
    aiming || since_input_ms < AIM_AFTER_INPUT_MS
}

/// Local movement intent and press counters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MovementInput {
    pub forward: i8,
    pub strafe: i8,
    pub facing: u16,
    /// Where the reticle points, while [`keeps_aim`] asks for it.
    pub aim: Option<FightAim>,
    pub jumps: u32,
    /// Dodge-roll presses (#516).
    pub rolls: u32,
    /// Held swim ascent (`1`), descent (`-1`) or neither (#274).
    pub rise: i8,
}

/// The movement commands for one observation, sent in field order: a jump,
/// the swim rise, the aim, a move, then a roll (after the move, so the zone rolls along
/// the latest intent).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MovementCommands {
    pub jump: bool,
    pub rise: Option<i8>,
    pub aim: Option<FightAim>,
    /// Forward, strafe and facing.
    pub movement: Option<(i8, i8, u16)>,
    pub roll: bool,
}

impl MovementCommands {
    #[must_use]
    pub const fn is_empty(self) -> bool {
        !self.jump
            && self.rise.is_none()
            && self.aim.is_none()
            && self.movement.is_none()
            && !self.roll
    }

    /// The commands in send order.
    pub fn commands(self) -> impl Iterator<Item = ZoneCommand> {
        [
            self.jump.then_some(ZoneCommand::Jump),
            self.rise.map(ZoneCommand::Rise),
            self.aim.map(|aim| ZoneCommand::Fight {
                input: FightInput::Aim,
                aim,
            }),
            self.movement
                .map(|(forward, strafe, facing)| ZoneCommand::Move {
                    forward,
                    strafe,
                    facing,
                }),
            self.roll.then_some(ZoneCommand::Roll),
        ]
        .into_iter()
        .flatten()
    }
}

/// Tracks what was last sent; times are milliseconds on any monotonic clock.
#[derive(Clone, Copy, Debug)]
pub struct MovementOutbox {
    sent: Option<(i8, i8, u16)>,
    sent_at: f64,
    /// The aim last sent and when.
    aimed: Option<(FightAim, f64)>,
    jumps: u32,
    rolls: u32,
    /// The swim rise last sent; `None` after a resume, which resends only a held one.
    sent_rise: Option<i8>,
}

impl MovementOutbox {
    #[must_use]
    pub const fn new(input: MovementInput) -> Self {
        Self {
            sent: None,
            sent_at: f64::NEG_INFINITY,
            aimed: None,
            jumps: input.jumps,
            rolls: input.rolls,
            sent_rise: Some(0),
        }
    }

    /// A new connection: only current input counts, earlier presses are dropped.
    pub const fn resume(&mut self, input: MovementInput) {
        *self = Self::new(input);
        self.sent_rise = None;
    }

    /// Commands for the current input. `dead` comes from the latest
    /// projection; `aimed` sends a facing change at once, because a swing or
    /// ability just went out toward it (#517).
    pub fn update(
        &mut self,
        held: MovementInput,
        now_ms: f64,
        dead: bool,
        aimed: bool,
    ) -> MovementCommands {
        let input = self.intent(held, dead);
        let jumped = input.jumps != self.jumps;
        let rolled = input.rolls != self.rolls;
        self.jumps = input.jumps;
        self.rolls = input.rolls;
        let elapsed = now_ms - self.sent_at;
        let intent_changed = self
            .sent
            .is_none_or(|(forward, strafe, _)| (forward, strafe) != (input.forward, input.strafe));
        let facing_due = self
            .sent
            .is_none_or(|(_, _, facing)| facing != input.facing)
            && (aimed || elapsed >= FACING_INTERVAL_MS);
        let resend = elapsed >= RESEND_INTERVAL_MS;
        MovementCommands {
            jump: jumped && !dead,
            rise: self.rise(input.rise),
            aim: self.aim(input.aim, now_ms),
            movement: (intent_changed || facing_due || resend).then(|| self.sent(input, now_ms)),
            roll: rolled && !dead,
        }
    }

    /// The periodic resend of the current intent and a changed swim rise.
    /// Pending presses are left to [`Self::update`], so none is ever sent twice.
    pub fn heartbeat(&mut self, held: MovementInput, now_ms: f64, dead: bool) -> MovementCommands {
        let input = self.intent(held, dead);
        MovementCommands {
            rise: self.rise(input.rise),
            aim: input.aim.inspect(|&aim| self.aimed = Some((aim, now_ms))),
            movement: Some(self.sent(input, now_ms)),
            ..MovementCommands::default()
        }
    }

    /// The intent to send: the dead hold nothing and keep the last sent facing.
    fn intent(&self, held: MovementInput, dead: bool) -> MovementInput {
        if dead {
            MovementInput {
                forward: 0,
                strafe: 0,
                facing: self.sent.map_or(held.facing, |(_, _, facing)| facing),
                aim: None,
                rise: 0,
                ..held
            }
        } else {
            held
        }
    }

    /// The aim to send: a changed one at most once per tick, the same one with the resend.
    fn aim(&mut self, aim: Option<FightAim>, now_ms: f64) -> Option<FightAim> {
        let due = aim.filter(|aim| {
            self.aimed.is_none_or(|(sent, at)| {
                let interval = if sent == *aim {
                    RESEND_INTERVAL_MS
                } else {
                    FACING_INTERVAL_MS
                };
                now_ms - at >= interval
            })
        });
        // The first aim of the next fight goes out at once.
        self.aimed = match due {
            Some(aim) => Some((aim, now_ms)),
            None => self.aimed.filter(|_| aim.is_some()),
        };
        due
    }

    fn rise(&mut self, rise: i8) -> Option<i8> {
        let sent = self.sent_rise.unwrap_or(0);
        let resumed = self.sent_rise.is_none();
        self.sent_rise = Some(rise);
        (sent != rise || (resumed && rise != 0)).then_some(rise)
    }

    fn sent(&mut self, input: MovementInput, now_ms: f64) -> (i8, i8, u16) {
        let movement = (input.forward, input.strafe, input.facing);
        self.sent = Some(movement);
        self.sent_at = now_ms;
        movement
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: f64 = FACING_INTERVAL_MS;

    fn held(forward: i8, strafe: i8, facing: u16) -> MovementInput {
        MovementInput {
            forward,
            strafe,
            facing,
            ..MovementInput::default()
        }
    }

    fn only_move(forward: i8, strafe: i8, facing: u16) -> MovementCommands {
        MovementCommands {
            movement: Some((forward, strafe, facing)),
            ..MovementCommands::default()
        }
    }

    #[test]
    fn the_first_input_moves_and_unchanged_input_waits_for_the_resend() {
        let mut outbox = MovementOutbox::new(held(0, 0, 0));
        assert_eq!(
            outbox.update(held(1, 0, 0), 0.0, false, false),
            only_move(1, 0, 0)
        );
        assert!(outbox.update(held(1, 0, 0), 10.0, false, false).is_empty());
        assert_eq!(
            outbox.update(held(1, 0, 0), RESEND_INTERVAL_MS, false, false),
            only_move(1, 0, 0)
        );
        // A changed intent goes out at once.
        assert_eq!(
            outbox.update(held(0, -1, 0), RESEND_INTERVAL_MS + 1.0, false, false),
            only_move(0, -1, 0)
        );
    }

    #[test]
    fn facing_only_changes_go_out_once_per_tick_unless_aimed() {
        let mut outbox = MovementOutbox::new(held(0, 0, 0));
        outbox.update(held(0, 0, 0), 0.0, false, false);
        assert!(
            outbox
                .update(held(0, 0, 100), TICK / 2.0, false, false)
                .is_empty()
        );
        assert_eq!(
            outbox.update(held(0, 0, 200), TICK / 2.0, false, true),
            only_move(0, 0, 200)
        );
        assert!(
            outbox
                .update(held(0, 0, 300), TICK, false, false)
                .is_empty()
        );
        assert_eq!(
            outbox.update(held(0, 0, 300), 1.5 * TICK + 1.0, false, false),
            only_move(0, 0, 300)
        );
    }

    #[test]
    fn the_aim_goes_out_beside_the_facing_once_per_tick_and_with_the_resend() {
        let aiming = |yaw| MovementInput {
            aim: Some(FightAim { yaw, pitch: -20 }),
            ..held(0, 0, 0)
        };
        let aim = |commands: MovementCommands| commands.aim.map(|aim| aim.yaw);
        let mut outbox = MovementOutbox::new(held(0, 0, 0));
        assert_eq!(aim(outbox.update(held(0, 0, 0), 0.0, false, false)), None);
        // The first aim of a fight goes out at once, a turn once per tick.
        let first = outbox.update(aiming(10), 1.0, false, false);
        assert_eq!(
            first.commands().collect::<Vec<_>>(),
            [ZoneCommand::Fight {
                input: FightInput::Aim,
                aim: FightAim {
                    yaw: 10,
                    pitch: -20
                },
            }]
        );
        assert_eq!(aim(outbox.update(aiming(20), 2.0, false, false)), None);
        assert_eq!(
            aim(outbox.update(aiming(20), 1.0 + TICK, false, false)),
            Some(20)
        );
        // An unchanged one waits for the resend; the heartbeat always repeats it.
        assert_eq!(aim(outbox.update(aiming(20), 40.0, false, false)), None);
        assert_eq!(
            aim(outbox.update(aiming(20), 1.0 + TICK + RESEND_INTERVAL_MS, false, false)),
            Some(20)
        );
        assert_eq!(aim(outbox.heartbeat(aiming(20), 70.0, false)), Some(20));
        // Nothing after the fight, and nothing from the dead.
        assert_eq!(aim(outbox.heartbeat(held(0, 0, 0), 200.0, false)), None);
        assert_eq!(aim(outbox.update(aiming(30), 300.0, true, false)), None);
    }

    #[test]
    fn the_aim_is_kept_while_the_fighter_aims_and_after_a_fresh_input() {
        assert!(keeps_aim(true, f64::INFINITY));
        assert!(keeps_aim(false, 100.0));
        assert!(!keeps_aim(false, 1_000.0));
    }

    #[test]
    fn presses_send_once_around_the_move_however_many_merged() {
        let mut outbox = MovementOutbox::new(held(0, 0, 0));
        outbox.update(held(0, 0, 0), 0.0, false, false);
        let pressed = MovementInput {
            jumps: 3,
            rolls: 1,
            ..held(1, 0, 0)
        };
        let commands = outbox.update(pressed, 1.0, false, false);
        assert_eq!(
            commands.commands().collect::<Vec<_>>(),
            [
                ZoneCommand::Jump,
                ZoneCommand::Move {
                    forward: 1,
                    strafe: 0,
                    facing: 0
                },
                ZoneCommand::Roll,
            ]
        );
        assert!(outbox.update(pressed, 2.0, false, false).is_empty());
        // The heartbeat never repeats a press.
        assert_eq!(outbox.heartbeat(pressed, 3.0, false), only_move(1, 0, 0));
    }

    #[test]
    fn the_swim_rise_goes_out_on_each_change_and_a_held_one_after_a_resume() {
        let mut outbox = MovementOutbox::new(held(0, 0, 0));
        outbox.update(held(0, 0, 0), 0.0, false, false);
        let rising = MovementInput {
            rise: 1,
            ..held(0, 0, 0)
        };
        assert_eq!(outbox.update(rising, 1.0, false, false).rise, Some(1));
        assert_eq!(outbox.update(rising, 2.0, false, false).rise, None);
        outbox.resume(rising);
        assert_eq!(outbox.heartbeat(rising, 3.0, false).rise, Some(1));
        outbox.resume(held(0, 0, 0));
        assert_eq!(outbox.heartbeat(held(0, 0, 0), 4.0, false).rise, None);
    }

    #[test]
    fn a_resume_drops_presses_from_the_outage() {
        let mut outbox = MovementOutbox::new(held(0, 0, 0));
        outbox.update(held(0, 0, 0), 0.0, false, false);
        let pressed = MovementInput {
            jumps: 2,
            ..held(0, 0, 0)
        };
        outbox.resume(pressed);
        let commands = outbox.update(pressed, 1.0, false, false);
        assert!(!commands.jump);
        assert_eq!(
            commands.movement,
            Some((0, 0, 0)),
            "the intent goes out afresh"
        );
    }

    #[test]
    fn the_dead_send_no_held_movement_and_drop_presses() {
        let mut outbox = MovementOutbox::new(held(0, 0, 0));
        outbox.update(held(1, 0, 500), 0.0, false, false);
        let pressed = MovementInput {
            jumps: 1,
            rolls: 1,
            rise: 1,
            ..held(1, 1, 900)
        };
        assert_eq!(
            outbox.update(pressed, 1.0, true, false),
            only_move(0, 0, 500)
        );
        assert!(outbox.update(pressed, 2.0, true, false).is_empty());
        // Alive again: the presses made while dead stay dropped.
        let alive = outbox.update(pressed, 3.0, false, false);
        assert!(!alive.jump && !alive.roll);
        assert_eq!(alive.rise, Some(1));
        assert_eq!(alive.movement, Some((1, 1, 900)));
    }
}
