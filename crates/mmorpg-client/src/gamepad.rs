//! Native gamepad controls over the shared `input-bindings` runtime (#183).
//!
//! The pad defaults are the catalog both clients load,
//! `content/settings/input-actions.json` (#1284: action ids, button/axis
//! indices, thresholds and contexts): the left stick runs and strafes, A jumps, B rolls
//! (#516; while a panel is open or a cast runs, B
//! closes the panel or cancels the cast instead), X swings the weapon (#517), Y releases the
//! spirit, the right bumper cycles targets, the d-pad uses slots 1–4,
//! Select toggles bags, the left bumper draws/sheathes weapons, the left stick
//! click toggles the character pane and the right trigger the quest log.
//! Native additions here use otherwise unbound buttons: Start talks to the selected NPC.
//! Holding the left trigger raises the Warden's shield guard (#156, owner
//! answer #156.Q1 A): the right stick's vertical deflection picks the lane
//! (up high, centred middle, down low; the shared catalog's `guardLane` rule)
//! and the camera stops tilting meanwhile. While an interface window is
//! open, the non-blocking `panels` layer turns the d-pad and A into focus
//! navigation and activation of the egui controls; movement still falls
//! through to gameplay. B never leaves the world natively: the window has no
//! character screen to return to.
//!
//! Device input comes from `gilrs` (W3C standard indices via [`read_pad`]).
//! Resolution, contexts and held-state release stay with `InputRuntime`;
//! this module only samples sticks and buttons into the runtime's strokes,
//! with the same threshold/deadzone hysteresis as `input-bindings-web`'s
//! `gamepadStrokeActive`. The right stick orbits the presentation camera with
//! an analog rate. Nothing here knows gameplay rules: actions become the same
//! intents as their keys.
use crate::controls::{Panel, SlotRelease, slot_releases};
use input_bindings_core::{
    ActionDefinition, ActionRegistry, AxisDirection, Binding, ContextLayer, DeviceClass,
    DeviceStroke, InputRuntime, InputRuntimeOptions, InputStroke, Provenance, RepeatPolicy,
    RuntimeActionPhase, RuntimeDecision, RuntimeDispatchReason, SemanticControlState, WhenExpr,
};

/// A semantic pad action that dispatches once per press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadAction {
    Jump,
    /// Dodge roll (#516).
    Roll,
    TargetNext,
    ToggleWeapon,
    Swing,
    /// Action-bar slot 1–4.
    AbilitySlot(u8),
    CancelCast,
    ReleaseSpirit,
    TogglePanel(Panel),
    /// Talk to the selected NPC (native `world.interact`).
    Talk,
    /// Close the topmost interface window.
    ClosePanel,
    /// Move interface focus to the previous or next control.
    FocusPrevious,
    FocusNext,
    /// Press the focused interface control.
    Activate,
}

/// Standard-mapping indices (W3C Gamepad API), as in the browser catalog.
pub mod standard {
    pub const A: u16 = 0;
    pub const B: u16 = 1;
    pub const X: u16 = 2;
    pub const Y: u16 = 3;
    pub const LB: u16 = 4;
    pub const RB: u16 = 5;
    pub const LT: u16 = 6;
    pub const RT: u16 = 7;
    pub const SELECT: u16 = 8;
    pub const START: u16 = 9;
    pub const L3: u16 = 10;
    pub const R3: u16 = 11;
    pub const DPAD_UP: u16 = 12;
    pub const DPAD_DOWN: u16 = 13;
    pub const DPAD_LEFT: u16 = 14;
    pub const DPAD_RIGHT: u16 = 15;
    pub const HOME: u16 = 16;
    pub const BUTTONS: usize = 17;
    pub const LEFT_X: usize = 0;
    pub const LEFT_Y: usize = 1;
    pub const RIGHT_X: usize = 2;
    pub const RIGHT_Y: usize = 3;
    pub const AXES: usize = 4;
}

/// One pad's sampled state in standard mapping: buttons 0–1 pressed amount,
/// axes −1–1 with +Y pointing down (W3C convention).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    pub buttons: [f32; standard::BUTTONS],
    pub axes: [f32; standard::AXES],
}

const WORLD: &str = "world";
const GAMEPLAY: &str = "gameplay";
const COMBAT: &str = "combat";
const EXPLORATION: &str = "exploration";
const CASTING: &str = "casting";
const PANELS: &str = "panels";
const NO_CLOCK_MS: u64 = 0;

const MOVE_FORWARD: &str = "move.forward";
const MOVE_BACK: &str = "move.back";
const MOVE_LEFT: &str = "move.strafeLeft";
const MOVE_RIGHT: &str = "move.strafeRight";
const GUARD: &str = "combat.guard";
const JUMP: &str = "move.jump";
const DESCEND: &str = "move.descend";

fn button(index: u16) -> InputStroke {
    InputStroke::Device(DeviceStroke::GamepadButton {
        button: index,
        threshold: 50,
        gamepad: None,
    })
}

/// The one-shot pad action a dispatched press of `id` is; held movement, descent and the guard
/// are read from the held state instead.
fn pad_action(id: &str) -> Option<PadAction> {
    Some(match id {
        JUMP => PadAction::Jump,
        "move.roll" => PadAction::Roll,
        "target.next" => PadAction::TargetNext,
        "combat.swing" => PadAction::Swing,
        "ability.slot1" => PadAction::AbilitySlot(1),
        "ability.slot2" => PadAction::AbilitySlot(2),
        "ability.slot3" => PadAction::AbilitySlot(3),
        "ability.slot4" => PadAction::AbilitySlot(4),
        "combat.cancelCast" => PadAction::CancelCast,
        "player.releaseSpirit" => PadAction::ReleaseSpirit,
        "ui.toggleBags" => PadAction::TogglePanel(Panel::Bags),
        "ui.toggleCharacter" => PadAction::TogglePanel(Panel::Character),
        "ui.toggleQuestLog" => PadAction::TogglePanel(Panel::QuestLog),
        "combat.toggleWeapon" => PadAction::ToggleWeapon,
        "ui.talk" => PadAction::Talk,
        "ui.closePanel" => PadAction::ClosePanel,
        "ui.focusPrevious" => PadAction::FocusPrevious,
        "ui.focusNext" => PadAction::FocusNext,
        "ui.activate" => PadAction::Activate,
        _ => return None,
    })
}

/// The native-only pad actions `(id, context, strokes)`: Start talks (the browser's `ui.talk`
/// also has E; natively E is `world.interact`), and the `panels` layer's egui navigation.
fn native_pad_catalog() -> Vec<(&'static str, &'static str, Vec<InputStroke>)> {
    use standard::*;
    vec![
        ("ui.talk", GAMEPLAY, vec![button(START)]),
        ("ui.closePanel", PANELS, vec![button(B)]),
        (
            "ui.focusPrevious",
            PANELS,
            vec![button(DPAD_UP), button(DPAD_LEFT)],
        ),
        (
            "ui.focusNext",
            PANELS,
            vec![button(DPAD_DOWN), button(DPAD_RIGHT)],
        ),
        ("ui.activate", PANELS, vec![button(A)]),
    ]
}

/// The native-only gamepad actions; the shared ones come with the catalog both clients load.
#[must_use]
pub fn pad_action_registry() -> ActionRegistry {
    ActionRegistry {
        actions: native_pad_catalog()
            .into_iter()
            .map(|(id, context, strokes)| ActionDefinition {
                id: id.to_owned(),
                title: id.to_owned(),
                description: None,
                category_path: Vec::new(),
                repeat_policy: RepeatPolicy::Never,
                allowed_devices: vec![DeviceClass::Gamepad],
                defaults: strokes
                    .into_iter()
                    .enumerate()
                    .map(|(index, stroke)| Binding {
                        id: format!("{id}.pad{index}"),
                        action: id.to_owned(),
                        sequence: vec![stroke],
                        when: WhenExpr::Context {
                            id: context.to_owned(),
                        },
                        priority: 0,
                    })
                    .collect(),
                provenance: Some(Provenance {
                    source: "mmorpg".to_owned(),
                    version: Some("1".to_owned()),
                }),
            })
            .collect(),
    }
}

/// Whether `stroke` is active on any pad; an active axis stays active until it
/// falls to its deadzone (as `input-bindings-web`'s `gamepadStrokeActive`).
fn stroke_active(stroke: &InputStroke, pads: &[PadState], was_active: bool) -> bool {
    match stroke {
        InputStroke::Device(DeviceStroke::GamepadButton {
            button, threshold, ..
        }) => pads.iter().any(|pad| {
            pad.buttons
                .get(usize::from(*button))
                .is_some_and(|value| value * 100.0 >= f32::from(*threshold))
        }),
        InputStroke::Device(DeviceStroke::GamepadAxis {
            axis,
            direction,
            threshold,
            deadzone,
            ..
        }) => pads.iter().any(|pad| {
            let Some(&value) = pad.axes.get(usize::from(*axis)) else {
                return false;
            };
            let signed = match direction {
                AxisDirection::Positive => value,
                AxisDirection::Negative => -value,
            };
            if !signed.is_finite() || signed <= 0.0 {
                return false;
            }
            let magnitude = signed * 100.0;
            if was_active {
                magnitude > f32::from(*deadzone)
            } else {
                magnitude >= f32::from(*threshold)
            }
        }),
        InputStroke::Keyboard(_) | InputStroke::Device(_) => false,
    }
}

fn layer(id: &str) -> ContextLayer {
    ContextLayer {
        id: id.to_owned(),
        blocks_lower: false,
    }
}

/// Held pad movement: run/backpedal and strafe in −1–1, and whether any
/// movement is held (so the character faces the camera).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadMovement {
    pub forward: i8,
    pub strafe: i8,
    pub steering: bool,
}

/// Gamepad controls of the native client.
#[derive(Clone, Debug)]
pub struct PadControls {
    runtime: InputRuntime,
    state: SemanticControlState,
    /// Every distinct pad stroke the catalog binds, with whether it is down.
    triggers: Vec<(InputStroke, bool)>,
    casting: bool,
    weapon_drawn: bool,
    panels: bool,
    settings: bool,
    inactive: bool,
    /// Slot releases not yet drained.
    releases: Vec<SlotRelease>,
    fight_edges: Vec<mmorpg_core::FightInput>,
}

impl Default for PadControls {
    fn default() -> Self {
        Self::new()
    }
}

impl PadControls {
    /// # Panics
    ///
    /// If the native pad catalog does not validate.
    #[must_use]
    pub fn new() -> Self {
        let registry = crate::bindings::action_registry();
        let mut triggers: Vec<(InputStroke, bool)> = Vec::new();
        for action in &registry.actions {
            for binding in &action.defaults {
                for stroke in &binding.sequence {
                    if !triggers.iter().any(|(known, _)| known == stroke) {
                        triggers.push((stroke.clone(), false));
                    }
                }
            }
        }
        let mut runtime = InputRuntime::new(registry, None, InputRuntimeOptions::default());
        let report = runtime.validation_report();
        assert!(
            report.valid,
            "the native pad catalog is invalid: {:?}",
            report.diagnostics
        );
        runtime.set_context_stack(Some(vec![
            layer(WORLD),
            layer(GAMEPLAY),
            layer(EXPLORATION),
        ]));
        Self {
            runtime,
            state: SemanticControlState::new(),
            triggers,
            casting: false,
            weapon_drawn: false,
            panels: false,
            settings: false,
            inactive: false,
            releases: Vec::new(),
            fight_edges: Vec::new(),
        }
    }

    /// The `casting` layer follows the latest projection's cast.
    pub fn set_casting(&mut self, casting: bool) {
        if casting != self.casting {
            self.casting = casting;
            self.restack();
        }
    }

    pub fn set_weapon_drawn(&mut self, drawn: bool) {
        if drawn != self.weapon_drawn {
            self.weapon_drawn = drawn;
            self.restack();
        }
    }

    pub fn set_profile(&mut self, profile: input_bindings_core::Profile) -> Result<(), String> {
        crate::bindings::validate_profile(&profile)?;
        let decision = self.runtime.update_profile(Some(profile));
        self.record_edges(std::slice::from_ref(&decision));
        self.state.apply_decisions(&[decision]);
        self.state.drain_presses();
        // Await physical release before admitting a held control under its new mapping.
        self.triggers.clear();
        for binding in self.runtime.effective_bindings() {
            for stroke in &binding.sequence {
                if !self.triggers.iter().any(|(known, _)| known == stroke) {
                    self.triggers.push((stroke.clone(), true));
                }
            }
        }
        Ok(())
    }

    /// Settings is a blocking gameplay context with interface navigation above it.
    /// Inactive windows/chat block every pad action. Continue sampling physical
    /// states so a control must actually release before it can activate again.
    pub fn set_input_context(&mut self, panels: bool, settings: bool, inactive: bool) {
        if (self.panels, self.settings, self.inactive) == (panels, settings, inactive) {
            return;
        }
        let held = self
            .triggers
            .iter()
            .map(|(_, active)| *active)
            .collect::<Vec<_>>();
        self.panels = panels;
        self.settings = settings;
        self.inactive = inactive;
        self.restack();
        for ((_, active), previous) in self.triggers.iter_mut().zip(held) {
            *active = previous;
        }
    }

    /// The `panels` layer is on top while an interface window is open.
    pub fn set_panels(&mut self, open: bool) {
        if open != self.panels {
            self.panels = open;
            self.restack();
        }
    }

    fn restack(&mut self) {
        let mut stack = vec![
            layer(WORLD),
            layer(GAMEPLAY),
            layer(if self.weapon_drawn {
                COMBAT
            } else {
                EXPLORATION
            }),
        ];
        if self.casting {
            stack.push(layer(CASTING));
        }
        if self.settings {
            stack.push(ContextLayer {
                id: "settings".into(),
                blocks_lower: true,
            });
        }
        if self.panels {
            stack.push(layer(PANELS));
        }
        if self.inactive {
            stack.push(ContextLayer {
                id: "inactive".into(),
                blocks_lower: true,
            });
        }
        let decision = self.runtime.set_context_stack(Some(stack));
        self.settle(&[decision]);
    }

    /// A context change, disconnect or focus loss retires every held action.
    /// A still-deflected stick re-presses on the next sample, so movement
    /// resumes under the new contexts; a still-held button stays latched
    /// until released, so it never fires twice.
    fn settle(&mut self, decisions: &[RuntimeDecision]) {
        self.record_edges(decisions);
        self.state.apply_decisions(decisions);
        self.state.drain_presses();
        for (stroke, active) in &mut self.triggers {
            if !self.settings
                && !self.inactive
                && matches!(
                    stroke,
                    InputStroke::Device(DeviceStroke::GamepadAxis { .. })
                )
            {
                *active = false;
            }
        }
    }

    /// The window lost focus or a pad disconnected: held input lets go.
    pub fn retire(&mut self, reason: &str) {
        let decision = self.runtime.reset(reason);
        self.settle(&[decision]);
    }

    /// Samples every connected pad once and returns the presses dispatched,
    /// in order. Releases never act; a held slot's release is queued for
    /// [`Self::drain_releases`].
    pub fn sample(&mut self, pads: &[PadState]) -> Vec<PadAction> {
        let mut decisions = Vec::new();
        for (stroke, active) in &mut self.triggers {
            let next = stroke_active(stroke, pads, *active);
            if next && !*active {
                decisions.extend(self.runtime.input_down(stroke.clone(), false, NO_CLOCK_MS));
            } else if !next && *active {
                decisions.extend(self.runtime.input_up(stroke, NO_CLOCK_MS));
            }
            *active = next;
        }
        self.record_edges(&decisions);
        self.state.apply_decisions(&decisions);
        self.state
            .drain_presses()
            .iter()
            .filter_map(|id| pad_action(id))
            .collect()
    }

    fn record_edges(&mut self, decisions: &[RuntimeDecision]) {
        use mmorpg_core::FightInput;
        self.releases.extend(slot_releases(decisions));
        for dispatch in decisions.iter().flat_map(|d| &d.dispatches) {
            let edge = match (dispatch.action.as_str(), &dispatch.phase) {
                ("combat.swing", RuntimeActionPhase::Press) => FightInput::Basic,
                ("combat.swing", RuntimeActionPhase::Release) => FightInput::BasicUp,
                (GUARD, RuntimeActionPhase::Press) => FightInput::Hold,
                (GUARD, RuntimeActionPhase::Release)
                    if dispatch.reason == RuntimeDispatchReason::KeyUp =>
                {
                    FightInput::Release
                }
                (GUARD, RuntimeActionPhase::Release) => FightInput::Cancel,
                _ => continue,
            };
            self.fight_edges.push(edge);
        }
    }

    /// The bound attack and secondary control, including context retirement.
    pub fn drain_fight_edges(&mut self) -> Vec<mmorpg_core::FightInput> {
        std::mem::take(&mut self.fight_edges)
    }

    /// The slot releases since the last drain, in order: button-ups and retirements.
    pub fn drain_releases(&mut self) -> Vec<SlotRelease> {
        std::mem::take(&mut self.releases)
    }

    /// Whether the pad holds the shield guard (left trigger).
    #[must_use]
    pub fn guarding(&self) -> bool {
        self.state.is_held(GUARD)
    }

    /// Held swim rise (#274): A ascends, R3 descends.
    #[must_use]
    pub fn rise(&self) -> i8 {
        self.state.axis(DESCEND, JUMP)
    }

    /// Movement held on the pad, as the keyboard's held movement.
    #[must_use]
    pub fn movement(&self) -> PadMovement {
        let held = |id| self.state.is_held(id);
        PadMovement {
            forward: self.state.axis(MOVE_BACK, MOVE_FORWARD),
            strafe: self.state.axis(MOVE_LEFT, MOVE_RIGHT),
            steering: [MOVE_FORWARD, MOVE_BACK, MOVE_LEFT, MOVE_RIGHT]
                .into_iter()
                .any(held),
        }
    }
}

/// The egui key a pad action presses in the interface: Tab/Shift+Tab move
/// the focus, Enter presses the focused control and Escape drops the focus.
#[must_use]
pub fn interface_key(action: PadAction) -> Option<egui::Event> {
    let (key, modifiers) = match action {
        PadAction::FocusNext => (egui::Key::Tab, egui::Modifiers::NONE),
        PadAction::FocusPrevious => (egui::Key::Tab, egui::Modifiers::SHIFT),
        PadAction::Activate => (egui::Key::Enter, egui::Modifiers::NONE),
        PadAction::ClosePanel => (egui::Key::Escape, egui::Modifiers::NONE),
        _ => return None,
    };
    Some(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    })
}

/// Below this deflection the camera stick is at rest.
const CAMERA_DEADZONE: f32 = 0.2;
/// Full deflection orbits this many mouse-drag pixels per second.
const CAMERA_PIXELS_PER_SECOND: f32 = 420.0;

/// The lane a held pad guard aims, by the shared catalog's guard rule (as the browser's
/// `padGuardLane`): among the pads holding the guard trigger, the most deflected vertical right
/// stick, up high, down low, otherwise middle; middle while no pad holds the trigger.
#[must_use]
pub fn guard_lane(pads: &[PadState]) -> mmorpg_core::StrikeHeight {
    let rule = crate::bindings::guard_lane_rule();
    let percent = |value: u8| f32::from(value) / 100.0;
    let y = pads
        .iter()
        .filter(|pad| {
            pad.buttons
                .get(usize::from(rule.trigger_button))
                .is_some_and(|&value| value >= percent(rule.trigger_threshold))
        })
        .map(|pad| {
            pad.axes
                .get(usize::from(rule.stick_axis))
                .copied()
                .filter(|value| value.is_finite())
                .unwrap_or(0.0)
        })
        .fold(0.0_f32, |most, value| {
            if value.abs() > most.abs() {
                value
            } else {
                most
            }
        });
    let deflection = percent(rule.deflection);
    if y <= -deflection {
        mmorpg_core::StrikeHeight::High
    } else if y >= deflection {
        mmorpg_core::StrikeHeight::Low
    } else {
        mmorpg_core::StrikeHeight::Middle
    }
}

/// The right stick's analog camera orbit for `seconds`, in the mouse drag's
/// pixel units: right turns the view right, down raises the eye.
#[must_use]
pub fn camera_orbit(pads: &[PadState], seconds: f32) -> [f64; 2] {
    let mut total = [0.0_f32; 2];
    for pad in pads {
        let x = pad.axes[standard::RIGHT_X];
        let y = pad.axes[standard::RIGHT_Y];
        let length = x.hypot(y);
        if !length.is_finite() || length <= CAMERA_DEADZONE {
            continue;
        }
        // Rescale past the deadzone so the rate starts at zero.
        let scale = ((length - CAMERA_DEADZONE) / (1.0 - CAMERA_DEADZONE)).min(1.0) / length;
        total[0] += x * scale;
        total[1] += y * scale;
    }
    let step = CAMERA_PIXELS_PER_SECOND * seconds.clamp(0.0, 0.1);
    total.map(|value| f64::from(value.clamp(-1.0, 1.0) * step))
}

/// One `gilrs` pad in standard mapping (gilrs' bumpers are `LeftTrigger`/
/// `RightTrigger`, its triggers `…Trigger2`; its stick Y points up).
#[must_use]
pub fn read_pad(pad: &gilrs::Gamepad<'_>) -> PadState {
    use gilrs::{Axis, Button};
    use standard::*;
    const BUTTONS: [(Button, u16); 17] = [
        (Button::South, A),
        (Button::East, B),
        (Button::West, X),
        (Button::North, Y),
        (Button::LeftTrigger, LB),
        (Button::RightTrigger, RB),
        (Button::LeftTrigger2, LT),
        (Button::RightTrigger2, RT),
        (Button::Select, SELECT),
        (Button::Start, START),
        (Button::LeftThumb, L3),
        (Button::RightThumb, R3),
        (Button::DPadUp, DPAD_UP),
        (Button::DPadDown, DPAD_DOWN),
        (Button::DPadLeft, DPAD_LEFT),
        (Button::DPadRight, DPAD_RIGHT),
        (Button::Mode, HOME),
    ];
    let mut state = PadState::default();
    for (button, index) in BUTTONS {
        state.buttons[usize::from(index)] = pad.button_data(button).map_or(
            if pad.is_pressed(button) { 1.0 } else { 0.0 },
            gilrs::ev::state::ButtonData::value,
        );
    }
    // Pads that report the d-pad as a hat axis.
    let hat = [pad.value(Axis::DPadX), -pad.value(Axis::DPadY)];
    for (value, negative, positive) in [
        (hat[0], DPAD_LEFT, DPAD_RIGHT),
        (hat[1], DPAD_UP, DPAD_DOWN),
    ] {
        let (index, amount) = if value < 0.0 {
            (negative, -value)
        } else {
            (positive, value)
        };
        let slot = &mut state.buttons[usize::from(index)];
        *slot = slot.max(amount);
    }
    state.axes = [
        pad.value(Axis::LeftStickX),
        -pad.value(Axis::LeftStickY),
        pad.value(Axis::RightStickX),
        -pad.value(Axis::RightStickY),
    ];
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad() -> PadState {
        PadState::default()
    }

    fn pressed(index: u16) -> PadState {
        let mut state = pad();
        state.buttons[usize::from(index)] = 1.0;
        state
    }

    fn left_stick(x: f32, y: f32) -> PadState {
        let mut state = pad();
        state.axes[standard::LEFT_X] = x;
        state.axes[standard::LEFT_Y] = y;
        state
    }

    #[test]
    fn the_left_stick_feeds_held_movement_with_hysteresis() {
        let mut controls = PadControls::new();
        assert!(controls.sample(&[left_stick(0.0, -0.6)]).is_empty());
        assert_eq!(
            controls.movement(),
            PadMovement {
                forward: 1,
                strafe: 0,
                steering: true
            }
        );
        // Below the threshold but above the deadzone keeps running.
        controls.sample(&[left_stick(0.0, -0.3)]);
        assert_eq!(controls.movement().forward, 1);
        controls.sample(&[left_stick(0.7, 0.0)]);
        assert_eq!(
            controls.movement(),
            PadMovement {
                forward: 0,
                strafe: 1,
                steering: true
            }
        );
        controls.sample(&[left_stick(0.1, 0.0)]);
        assert_eq!(controls.movement(), PadMovement::default());
        // A fresh press needs the threshold, not just the deadzone.
        controls.sample(&[left_stick(-0.3, 0.6)]);
        assert_eq!(
            controls.movement(),
            PadMovement {
                forward: -1,
                strafe: 0,
                steering: true
            }
        );
    }

    #[test]
    fn fight_holds_release_on_button_up_and_cancel_on_retirement() {
        use mmorpg_core::FightInput;
        let mut controls = PadControls::new();
        controls.set_weapon_drawn(true);
        controls.sample(&[pressed(standard::X)]);
        controls.sample(&[]);
        controls.sample(&[pressed(standard::LT)]);
        controls.retire("gamepadDisconnected");
        assert_eq!(
            controls.drain_fight_edges(),
            [
                FightInput::Basic,
                FightInput::BasicUp,
                FightInput::Hold,
                FightInput::Cancel,
            ]
        );
    }

    #[test]
    fn buttons_dispatch_the_browser_actions_once_per_press() {
        let mut controls = PadControls::new();
        assert_eq!(controls.sample(&[pressed(standard::A)]), [PadAction::Jump]);
        // Held: no repeat.
        assert!(controls.sample(&[pressed(standard::A)]).is_empty());
        assert!(controls.sample(&[pad()]).is_empty());
        controls.set_weapon_drawn(true);
        for (button, action) in [
            (standard::RB, PadAction::TargetNext),
            (standard::X, PadAction::Swing),
            (standard::Y, PadAction::ReleaseSpirit),
            (standard::DPAD_UP, PadAction::AbilitySlot(1)),
            (standard::DPAD_RIGHT, PadAction::AbilitySlot(2)),
            (standard::DPAD_DOWN, PadAction::AbilitySlot(3)),
            (standard::DPAD_LEFT, PadAction::AbilitySlot(4)),
            (standard::SELECT, PadAction::TogglePanel(Panel::Bags)),
            (standard::LB, PadAction::ToggleWeapon),
            (standard::START, PadAction::Talk),
            (standard::L3, PadAction::TogglePanel(Panel::Character)),
            (standard::RT, PadAction::TogglePanel(Panel::QuestLog)),
        ] {
            assert_eq!(controls.sample(&[pressed(button)]), [action], "{button}");
            controls.sample(&[pad()]);
        }
        // B dodge-rolls in plain gameplay (#516); it never leaves the native world.
        assert_eq!(controls.sample(&[pressed(standard::B)]), [PadAction::Roll]);
    }

    #[test]
    fn b_cancels_a_cast_and_panels_claim_b_the_dpad_and_a() {
        let mut controls = PadControls::new();
        controls.set_casting(true);
        assert_eq!(
            controls.sample(&[pressed(standard::B)]),
            [PadAction::CancelCast]
        );
        controls.sample(&[pad()]);
        controls.set_panels(true);
        for (button, action) in [
            (standard::B, PadAction::ClosePanel),
            (standard::A, PadAction::Activate),
            (standard::DPAD_UP, PadAction::FocusPrevious),
            (standard::DPAD_LEFT, PadAction::FocusPrevious),
            (standard::DPAD_DOWN, PadAction::FocusNext),
            (standard::DPAD_RIGHT, PadAction::FocusNext),
        ] {
            assert_eq!(controls.sample(&[pressed(button)]), [action], "{button}");
            controls.sample(&[pad()]);
        }
        // Movement and gameplay buttons still fall through the panels layer.
        controls.sample(&[left_stick(0.0, -1.0)]);
        assert_eq!(controls.movement().forward, 1);
        assert_eq!(
            controls.sample(&[left_stick(0.0, -1.0), pressed(standard::RB)]),
            [PadAction::TargetNext]
        );
    }

    #[test]
    fn settings_blocks_gameplay_and_held_inputs_wait_for_release_after_close() {
        let mut controls = PadControls::new();
        let mut held = left_stick(0.0, -1.0);
        held.buttons[usize::from(standard::RB)] = 1.0;
        assert_eq!(controls.sample(&[held]), [PadAction::TargetNext]);
        controls.set_input_context(true, true, false);
        assert!(controls.sample(&[held]).is_empty());
        assert_eq!(controls.movement().forward, 0);
        controls.set_input_context(false, false, false);
        assert!(controls.sample(&[held]).is_empty());
        assert_eq!(controls.movement().forward, 0);
        controls.sample(&[pad()]);
        assert_eq!(controls.sample(&[held]), [PadAction::TargetNext]);
        assert_eq!(controls.movement().forward, 1);
    }

    #[test]
    fn retiring_releases_held_movement_and_latches_held_buttons() {
        let mut controls = PadControls::new();
        let mut held = left_stick(0.0, -1.0);
        held.buttons[usize::from(standard::SELECT)] = 1.0;
        assert_eq!(
            controls.sample(&[held]),
            [PadAction::TogglePanel(Panel::Bags)]
        );
        // Opening the bags changes the context: movement resumes from the
        // still-deflected stick, the held Select does not toggle again.
        controls.set_panels(true);
        assert_eq!(controls.movement(), PadMovement::default());
        assert!(controls.sample(&[held]).is_empty());
        assert_eq!(controls.movement().forward, 1);
        // A disconnect lets everything go; nothing is sampled afterwards.
        controls.retire("gamepadDisconnected");
        assert_eq!(controls.movement(), PadMovement::default());
        assert!(controls.sample(&[]).is_empty());
        assert_eq!(controls.movement(), PadMovement::default());
    }

    #[test]
    fn the_left_trigger_holds_the_guard_and_the_right_stick_aims_it() {
        let mut controls = PadControls::new();
        assert!(controls.sample(&[pressed(standard::LT)]).is_empty());
        assert!(!controls.guarding()); // Hands-free exploration has no guard (#802).
        controls.sample(&[pad()]);
        controls.set_weapon_drawn(true);
        let mut held = pressed(standard::LT);
        assert!(controls.sample(&[held]).is_empty());
        assert!(controls.guarding());
        assert_eq!(guard_lane(&[held]), mmorpg_core::StrikeHeight::Middle);
        held.axes[standard::RIGHT_Y] = -0.8;
        assert_eq!(guard_lane(&[held]), mmorpg_core::StrikeHeight::High);
        held.axes[standard::RIGHT_Y] = 0.6;
        assert_eq!(guard_lane(&[held]), mmorpg_core::StrikeHeight::Low);
        // Only a pad holding the trigger aims, as in the browser (#1284).
        let mut other = pad();
        other.axes[standard::RIGHT_Y] = -1.0;
        assert_eq!(guard_lane(&[held, other]), mmorpg_core::StrikeHeight::Low);
        controls.sample(&[pad()]);
        assert!(!controls.guarding());
        // Focus loss lowers a still-held guard.
        controls.sample(&[pressed(standard::LT)]);
        controls.retire("focusLost");
        assert!(!controls.guarding());
    }

    #[test]
    fn the_right_stick_orbits_the_camera_with_an_analog_rate() {
        let mut state = pad();
        assert_eq!(camera_orbit(&[state], 0.016), [0.0, 0.0]);
        state.axes[standard::RIGHT_X] = 0.15;
        assert_eq!(camera_orbit(&[state], 0.016), [0.0, 0.0]);
        state.axes[standard::RIGHT_X] = 1.0;
        let full = camera_orbit(&[state], 0.1);
        assert!((full[0] - 42.0).abs() < 1e-3 && full[1] == 0.0, "{full:?}");
        state.axes[standard::RIGHT_X] = 0.6;
        let half = camera_orbit(&[state], 0.1);
        assert!((half[0] - 21.0).abs() < 1e-3, "{half:?}");
        state.axes = [0.0, 0.0, 0.0, -1.0];
        assert!(camera_orbit(&[state], 0.1)[1] < 0.0);
    }

    #[test]
    fn the_pad_focuses_and_presses_interface_buttons() {
        let ctx = egui::Context::default();
        let mut clicks = [0_u32; 2];
        let pass = |clicks: &mut [u32; 2], actions: &[PadAction]| {
            let input = egui::RawInput {
                events: actions.iter().filter_map(|a| interface_key(*a)).collect(),
                ..Default::default()
            };
            let mut output = ctx.run_pass(input, |ctx| {
                egui::Window::new("panel").title_bar(false).show(ctx, |ui| {
                    for (index, count) in clicks.iter_mut().enumerate() {
                        if ui.button(format!("button {index}")).clicked() {
                            *count += 1;
                        }
                    }
                });
            });
            output.textures_delta.clear();
        };
        pass(&mut clicks, &[]);
        // Nothing focused: A presses nothing.
        pass(&mut clicks, &[PadAction::Activate]);
        assert_eq!(clicks, [0, 0]);
        pass(&mut clicks, &[PadAction::FocusNext]);
        pass(&mut clicks, &[PadAction::FocusNext]);
        pass(&mut clicks, &[PadAction::Activate]);
        assert_eq!(clicks, [0, 1]);
        pass(&mut clicks, &[PadAction::FocusPrevious]);
        pass(&mut clicks, &[]);
        pass(&mut clicks, &[PadAction::Activate]);
        assert_eq!(clicks, [1, 1]);
        // B drops the focus, so A no longer presses.
        pass(&mut clicks, &[PadAction::ClosePanel]);
        pass(&mut clicks, &[PadAction::Activate]);
        assert_eq!(clicks, [1, 1]);
        assert_eq!(interface_key(PadAction::Jump), None);
    }

    #[test]
    fn the_pad_catalog_validates() {
        let runtime =
            InputRuntime::new(pad_action_registry(), None, InputRuntimeOptions::default());
        assert!(
            runtime.validation_report().diagnostics.is_empty(),
            "{:?}",
            runtime.validation_report().diagnostics
        );
    }
}
