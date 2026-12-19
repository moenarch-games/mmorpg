//! The native game interface, composed with external egui (Atlas 6.1.4, #183).
//!
//! Everything shown is read from the received player-scoped projection, the
//! retained self sheets and immutable content; every control produces an
//! existing intent ([`UiIntent`]) that the window turns into the same shared
//! commands as the keyboard. The zone decides what happens; this module owns
//! no gameplay legality, quest progress or inventory transactions.
use strum::VariantArray;
mod ability_art;
pub mod bindings;
pub mod creator;
mod feel;
pub mod hud_layout;
pub mod load_graph;
pub mod minimap;
pub mod overlay;
mod panels;
pub mod quest_pins;
pub mod settings;
mod splash;
pub mod theme;
mod training;
pub mod world_labels;
pub mod world_map;

use crate::{
    interaction::NpcContext,
    roster::{Headwear, MAX_CHARACTERS, Roster},
};
use egui::{Align2, Color32, RichText, Vec2};
use minimap::Minimap;
use mmorpg_client_model::{
    ability_start,
    blow_clock::CastTiming,
    chat::{self, LineKind, Logs},
    frames::{self, GuardState},
    front_end::{self, MenuAction, Mode, Platform},
    hud::{self, CombatHud, CooldownKind},
    hud_layout::{Anchor, HudWidget},
    texts,
};
use mmorpg_core::{
    EntityRef, Equipment, Inventory, LootClaim, PlayerClass, QuestSheet, ResourceKind, Sex,
    ZoneCommand, ZoneContent, ZoneSnapshot, ability_by_id,
};
use mmorpg_game_server::guest_access::GuestDecision;
use mmorpg_scenery::Scenery;
use std::time::{Duration, Instant};

/// What an interface control asks the window to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiIntent {
    /// One deliberate shared command (quest, vendor, bag, equipment, loot, chat).
    Command(ZoneCommand),
    /// A party action for the party service (#404).
    Party(mmorpg_protocol::party::PartyRequest),
    /// Use action-bar slot 1–20.
    AbilitySlot(u8),
    ReleaseSpirit,
    /// The game menu's Quit.
    Quit,
    /// Request a selection; `None` clears it.
    Select(Option<EntityRef>),
    TrainingGeometry(bool),
    /// Open the selected NPC's context.
    Talk,
    /// Close the NPC context.
    CloseContext,
    /// The chosen class, sex, local headwear and durable look to enter the world with.
    ChooseCharacter(
        String,
        PlayerClass,
        Sex,
        Headwear,
        Box<mmorpg_core::Appearance>,
        bool,
        Option<mmorpg_game_server::invitation::JoinInvite>,
    ),
}

/// The latest self sheets: an omitted newer sheet is pending, never empty.
#[derive(Default)]
pub struct Sheets {
    revision: Option<u64>,
    pub inventory: Option<Inventory>,
    pub equipment: Option<Equipment>,
    pub quests: Option<QuestSheet>,
}

impl Sheets {
    fn observe(&mut self, snapshot: &ZoneSnapshot) {
        if self.revision != Some(snapshot.inventory_revision) {
            *self = Self {
                revision: Some(snapshot.inventory_revision),
                ..Self::default()
            };
        }
        if let Some(inventory) = &snapshot.inventory {
            self.inventory = Some(inventory.clone());
        }
        if let Some(equipment) = snapshot.equipment {
            self.equipment = Some(equipment);
        }
        if let Some(quests) = &snapshot.quests {
            self.quests = Some(quests.clone());
        }
    }
}

/// Read-only inputs of one interface frame.
pub struct UiFrame<'a> {
    pub combat_overlay: mmorpg_client_model::solo_combat::CombatOverlay,
    pub snapshot: Option<&'a ZoneSnapshot>,
    pub content: &'a ZoneContent,
    pub hud: Option<&'a CombatHud>,
    /// Display name of a unit.
    pub names: &'a dyn Fn(EntityRef) -> String,
    /// The camera's horizontal heading in world XZ.
    pub forward: [f32; 2],
    /// Connection problems shown instead of the world state.
    pub connection: Option<&'a str>,
    /// The character still needs a class and sex.
    pub choosing: bool,
    /// Nameplate anchors of the presented units.
    pub labels: &'a [world_labels::UnitLabel],
    /// World point to screen point, as the last presented frame.
    pub project: world_labels::Project<'a>,
    /// The camera eye in world metres.
    pub eye: [f32; 3],
    /// The Interact prompt (#1649), "E — Talk to Hilda", and whether a drawn weapon blocks it.
    pub interact_prompt: Option<(&'a str, bool)>,
}

/// The character being previewed on the turntable while choosing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterPreview {
    pub choice: mmorpg_core::ClassChoice,
    pub headwear: Headwear,
    /// The look being edited (#1374).
    pub look: mmorpg_core::Appearance,
    /// How the stage camera frames the figure while an editor group is open.
    pub framing: mmorpg_client_model::creator::Framing,
    /// Turntable rotation away from facing the camera.
    pub degrees: f32,
}

/// The browser's turntable step (`TURN_STEP_DEGREES`).
const TURN_STEP_DEGREES: f32 = 15.0;

/// The local character roster window (#183): pick, create, re-hat, reshape (#1374) or delete
/// a locally kept character, previewed on a turntable.
struct RosterWindow {
    roster: Roster,
    /// Why the roster could not be loaded or saved; loading failures keep the
    /// file untouched and the roster in memory.
    problem: Option<String>,
    /// `None` shows the creation form.
    selected: Option<usize>,
    name: String,
    class: PlayerClass,
    sex: Sex,
    headwear: Headwear,
    degrees: f32,
    confirm_delete: bool,
    name_focused: bool,
    /// The look being edited (#1374): of the selected character, or of the draft.
    look: mmorpg_client_model::creator::LookSession,
    /// Whose look [`Self::look`] is: a character ID, `None` for the draft.
    look_of: Option<String>,
    /// The draft's look, kept while another character is selected.
    draft_look: mmorpg_core::Appearance,
    editor: creator::Editor,
    /// The creation step shown while drafting (#1528).
    step: mmorpg_client_model::creator::CreationStep,
    /// What the last appearance change did.
    look_status: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LogTab {
    #[default]
    Chat,
    Combat,
}

/// Interface state that is purely local presentation.
pub struct GameUi {
    pub invitation_text: String,
    invitation_problem: Option<String>,
    invitation_focused: bool,
    pub hosting: crate::hosting::Hosting,
    enter_hosted_when_ready: bool,
    /// Enter World with the selected character on the next picker pass, as its button does
    /// (`MMORPG_LOAD_CAPTURE`'s scripted entry, #1811).
    pub enter_requested: bool,
    next_host_probe: Instant,
    ability_art: ability_art::AbilityArt,
    pub settings: settings::SettingsWindow,
    /// The HUD arrangement and Edit HUD (#1650).
    pub hud: hud_layout::HudArrangement,
    pub sheets: Sheets,
    pub logs: Logs,
    minimap: Minimap,
    /// The dev feel panel (#1763, debug builds), once F6 opened it.
    feel: Option<feel::FeelPanelState>,
    training_open: bool,
    training_geometry: bool,
    pub bags_open: bool,
    pub character_open: bool,
    pub quest_log_open: bool,
    /// The game menu (#636): Escape opens it when nothing else is open.
    pub game_menu_open: bool,
    /// The game menu shows Reset Character's confirmation (#1525) in place of its entries.
    pub(crate) reset_confirming: bool,
    /// The opening splash, while it plays.
    splash: Option<splash::Splash>,
    /// The open world map (M) and its camera.
    world_map: Option<world_map::WorldMapWindow>,
    chat_text: String,
    chat_focus_requested: bool,
    chat_focused: bool,
    log_tab: LogTab,
    selected_bag: Option<u8>,
    move_quantity: u16,
    selected_quest: Option<mmorpg_core::QuestId>,
    /// The quests pinned to the HUD tracker (#1648).
    pub tracked_quests: quest_pins::TrackedQuests,
    zoom: usize,
    refusal: Option<(String, Instant)>,
    /// The rares the viewer had recorded when last observed, and the last newly recorded one's
    /// line (#1388).
    journal_seen: Option<std::collections::BTreeSet<u32>>,
    journal_notice: Option<(String, Instant)>,
    roster: RosterWindow,
    /// The entered local character's name, shown in the player frame.
    pub character_name: Option<String>,
    floating: world_labels::FloatingTexts,
    /// When the target's pending blow lands, for the cast bar's marker (#1770).
    blows: mmorpg_client_model::blow_clock::BlowClock,
    dismissed_loot: Option<LootClaim>,
    opened_loot: Option<LootClaim>,
}

const REFUSAL_SECONDS: Duration = Duration::from_secs(3);
/// How long a newly recorded rare's journal line shows (#1388).
const JOURNAL_NOTICE_SECONDS: Duration = Duration::from_secs(5);

/// The native HUD's default placements (#1650), as `egui::Area::anchor` takes them; a panel the
/// player moves goes to its saved anchor instead (`hud_layout`).
pub(crate) const PLAYER_FRAME: (Align2, Vec2) = (Align2::LEFT_TOP, Vec2::new(12.0, 12.0));
pub(crate) const TARGET_FRAME: (Align2, Vec2) = (Align2::LEFT_TOP, Vec2::new(270.0, 12.0));
pub(crate) const PARTY: (Align2, Vec2) = (Align2::LEFT_TOP, Vec2::new(12.0, 200.0));
pub(crate) const ACTION_BAR: (Align2, Vec2) = (Align2::CENTER_BOTTOM, Vec2::new(0.0, -12.0));
pub(crate) const CHAT: (Align2, Vec2) = (Align2::LEFT_BOTTOM, Vec2::new(12.0, -12.0));
pub(crate) const MINIMAP: (Align2, Vec2) = (Align2::RIGHT_TOP, Vec2::new(-12.0, 12.0));

impl GameUi {
    /// Draws the minimap of another zone's scenery (#145).
    pub fn set_scenery(&mut self, scenery: &Scenery) {
        self.minimap = Minimap::new(scenery);
    }

    #[must_use]
    pub fn new(scenery: &Scenery) -> Self {
        let settings = settings::SettingsWindow::default();
        Self {
            ability_art: ability_art::AbilityArt::default(),
            hosting: crate::hosting::Hosting::default(),
            invitation_text: String::new(),
            invitation_problem: None,
            invitation_focused: false,
            enter_hosted_when_ready: false,
            enter_requested: false,
            next_host_probe: Instant::now() + Duration::from_secs(1),
            hud: hud_layout::HudArrangement::new(settings.preferences.hud_layout()),
            settings,
            sheets: Sheets::default(),
            logs: Logs::default(),
            minimap: Minimap::new(scenery),
            feel: None,
            training_open: true,
            training_geometry: false,
            bags_open: false,
            character_open: false,
            quest_log_open: false,
            game_menu_open: false,
            reset_confirming: false,
            splash: None,
            world_map: None,
            chat_text: String::new(),
            chat_focus_requested: false,
            chat_focused: false,
            log_tab: LogTab::default(),
            selected_bag: None,
            move_quantity: 1,
            selected_quest: None,
            tracked_quests: quest_pins::TrackedQuests::default(),
            zoom: 1,
            refusal: None,
            journal_seen: None,
            journal_notice: None,
            roster: RosterWindow {
                roster: Roster::default(),
                problem: None,
                selected: None,
                name: String::new(),
                class: PlayerClass::Warden,
                sex: Sex::Male,
                headwear: Headwear::for_class(PlayerClass::Warden),
                degrees: 0.0,
                confirm_delete: false,
                name_focused: false,
                look: mmorpg_client_model::creator::LookSession::new(
                    mmorpg_core::Appearance::DEFAULT,
                ),
                look_of: None,
                draft_look: mmorpg_core::Appearance::DEFAULT,
                editor: creator::Editor::default(),
                step: mmorpg_client_model::creator::CreationStep::Class,
                look_status: None,
            },
            character_name: None,
            floating: world_labels::FloatingTexts::default(),
            blows: mmorpg_client_model::blow_clock::BlowClock::default(),
            dismissed_loot: None,
            opened_loot: None,
        }
    }

    /// Plays the opening splash over the next frames (`content/ui/logo.json`).
    pub fn play_splash(&mut self) {
        self.splash = Some(splash::Splash::default());
    }

    /// Uses the loaded local roster, or shows why it could not be loaded and
    /// keeps new characters in memory only.
    pub fn set_roster(&mut self, roster: Result<Roster, String>) {
        let window = &mut self.roster;
        match roster {
            Ok(roster) => {
                window.selected = (!roster.characters.is_empty()).then_some(0);
                window.roster = roster;
                window.problem = None;
            }
            Err(problem) => {
                window.roster = Roster::default();
                window.selected = None;
                window.problem = Some(format!("{problem} New characters are not saved."));
            }
        }
    }

    /// The character previewed on the turntable while choosing.
    #[must_use]
    pub fn preview(&self) -> CharacterPreview {
        let window = &self.roster;
        let (class, sex, headwear, look) = match window
            .selected
            .and_then(|index| window.roster.characters.get(index))
        {
            Some(character) => (
                character.class,
                character.sex,
                character.headwear,
                if window.look_of.as_ref() == Some(&character.id) {
                    window.look.look()
                } else {
                    character.look
                },
            ),
            None => (
                window.class,
                window.sex,
                window.headwear,
                if window.look_of.is_none() {
                    window.look.look()
                } else {
                    window.draft_look
                },
            ),
        };
        CharacterPreview {
            choice: mmorpg_core::ClassChoice { class, sex },
            // A face close-up shows the face bare-headed, and the hair's portrait the hair until
            // a head style is picked there (#1528); the chosen headwear is kept.
            headwear: if window.editor.bare_head() {
                Headwear::NoHat
            } else {
                headwear
            },
            degrees: window.degrees,
            look,
            framing: window.editor.framing,
        }
    }

    /// Opens the appearance editor's `group` for evidence (#1374): on the female (`female`) or
    /// male (`male`) roster character with `look` saved, or on the creation draft (`new`, a
    /// female Ranger) wearing it.
    #[cfg(test)]
    pub(crate) fn show_creator_evidence(
        &mut self,
        who: &str,
        group: mmorpg_client_model::creator::CreatorGroup,
        look: mmorpg_core::Appearance,
    ) {
        let window = &mut self.roster;
        let sex = if who == "male" {
            Sex::Male
        } else {
            Sex::Female
        };
        window.selected = window
            .roster
            .characters
            .iter()
            .position(|character| character.sex == sex);
        if who == "new" {
            window.selected = None;
            window.class = PlayerClass::Ranger;
            window.sex = Sex::Female;
            window.name = "Wren".to_owned();
            window.look = mmorpg_client_model::creator::LookSession::new(look);
            window.look_of = None;
            window.step = mmorpg_client_model::creator::CreationStep::of_group(group);
        } else if let Some(index) = window.selected {
            window.roster.set_look(index, look).unwrap();
        }
        if group == mmorpg_client_model::creator::CreatorGroup::Hair {
            match window.selected {
                Some(index) => window.roster.set_headwear(index, Headwear::NoHat).unwrap(),
                None => window.headwear = Headwear::NoHat,
            }
        }
        window.editor.select(group);
    }

    /// A new connection epoch: sheets and pending interface choices restart.
    pub fn reset(&mut self) {
        self.floating.clear();
        self.blows.reset();
        self.sheets = Sheets::default();
        self.tracked_quests.begin_session();
        self.selected_bag = None;
        self.refusal = None;
        self.journal_seen = None;
        self.journal_notice = None;
        self.opened_loot = None;
        self.dismissed_loot = None;
    }

    /// Takes one received projection's sheets, chat and feedback.
    pub fn observe(&mut self, snapshot: &ZoneSnapshot, content: &ZoneContent, now: Instant) {
        self.sheets.observe(snapshot);
        if let Some(sheet) = &self.sheets.quests {
            self.tracked_quests.observe(sheet);
        }
        let refusals = self.logs.receive(snapshot, content);
        if let Some(text) = refusals.last() {
            self.refusal = Some((text.clone(), now));
        }
        // A rare newly recorded in the journal (#1388); the first projection only sets the base.
        let rares = &snapshot.viewer.rares;
        if let Some(seen) = &self.journal_seen
            && let Some(line) =
                mmorpg_client_model::journal::newly_recorded(content, seen, rares).pop()
        {
            self.journal_notice = Some((line, now));
        }
        if self.journal_seen.as_ref() != Some(rares) {
            self.journal_seen = Some(rares.clone());
        }
        if snapshot.loot.map(|view| view.claim) != self.opened_loot {
            self.opened_loot = None;
        }
        if snapshot.loot.is_none() {
            self.dismissed_loot = None;
        }
        self.floating.observe(snapshot, now);
        self.blows.observe(snapshot);
    }

    /// Whether chat, a new character's name or the invitation field owns the keyboard.
    #[must_use]
    pub fn chat_focused(&self) -> bool {
        self.chat_focused
            || self.chat_focus_requested
            || self.roster.name_focused
            || self.invitation_focused
    }

    pub fn open_chat(&mut self) {
        self.chat_focus_requested = true;
    }

    pub fn toggle(&mut self, panel: crate::controls::Panel) {
        use crate::controls::Panel;
        let open = match panel {
            Panel::Bags => &mut self.bags_open,
            Panel::Character => &mut self.character_open,
            Panel::QuestLog => &mut self.quest_log_open,
            Panel::WorldMap => {
                self.world_map = match self.world_map.take() {
                    Some(_) => None,
                    None => Some(world_map::WorldMapWindow::new()),
                };
                return;
            }
        };
        *open = !*open;
    }

    /// Escape closes open windows first, as the browser's `ui.closePanel`;
    /// returns whether any was open.
    pub fn close_panels(&mut self) -> bool {
        let open = self.bags_open
            || self.character_open
            || self.quest_log_open
            || self.game_menu_open
            || self.world_map.is_some()
            || self.hud.editing();
        // Escape cancels Edit HUD's draft.
        self.hud.cancel();
        self.world_map = None;
        self.bags_open = false;
        self.character_open = false;
        self.quest_log_open = false;
        self.game_menu_open = false;
        self.reset_confirming = false;
        self.selected_bag = None;
        open
    }

    /// Whether the loot window is showing the projected corpse (#619).
    pub fn open_loot(&mut self, snapshot: &ZoneSnapshot) {
        self.opened_loot = snapshot.loot.map(|loot| loot.claim);
        self.dismissed_loot = None;
    }

    #[must_use]
    pub fn loot_window_open(&self, snapshot: Option<&ZoneSnapshot>) -> bool {
        snapshot.is_some_and(|s| {
            s.loot.is_some_and(|loot| {
                self.dismissed_loot != Some(loot.claim)
                    && (s.viewer.fight.is_none() || self.opened_loot == Some(loot.claim))
            })
        })
    }

    /// Whether a closable window (bags, character, quest log or an
    /// undismissed loot window) is open, so a gamepad navigates the interface.
    #[must_use]
    pub fn windows_open(&self, snapshot: Option<&ZoneSnapshot>) -> bool {
        self.bags_open
            || self.character_open
            || self.quest_log_open
            || self.game_menu_open
            || self.world_map.is_some()
            || self.hud.editing()
            || self.loot_window_open(snapshot)
    }

    /// The gamepad's close: open windows first, then an undismissed loot
    /// window; returns whether anything closed.
    pub fn close_window(&mut self, snapshot: Option<&ZoneSnapshot>) -> bool {
        if self.close_panels() {
            return true;
        }
        match snapshot.and_then(|snapshot| snapshot.loot) {
            Some(loot) if self.loot_window_open(snapshot) => {
                self.dismissed_loot = Some(loot.claim);
                true
            }
            _ => false,
        }
    }

    /// Lays out one interface frame and returns the intents its controls produced.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        frame: &UiFrame<'_>,
        npc: &mut NpcContext,
        now: Instant,
    ) -> Vec<UiIntent> {
        let mut intents = Vec::new();
        if now >= self.next_host_probe && !self.enter_hosted_when_ready {
            self.next_host_probe = now + Duration::from_secs(1);
            if matches!(self.hosting.state(), crate::hosting::State::Ready(..)) {
                self.hosting.refresh();
            }
        }
        let reduced_motion = matches!(
            self.settings.preferences.value(crate::settings::REDUCE_MOTION),
            Ok(settings_core::SettingValue::Choice(value)) if value == "reduce"
        );
        if let Some(splash) = &mut self.splash
            && splash.show(ctx, now, reduced_motion)
        {
            // The splash still covers the window: nothing beneath takes a click yet.
            return intents;
        }
        if frame.choosing {
            let selected = self
                .roster
                .selected
                .and_then(|index| self.roster.roster.characters.get(index))
                .map(|character| character.id.clone());
            self.settings.bindings.select_character(selected.as_deref());
        }
        // Settings (and its profile import) is where HUD preferences change outside Edit HUD.
        let settings_were_open = self.settings.open;
        let settings_open = self.settings.show(ctx, !frame.choosing);
        if settings_were_open || settings_open {
            self.hud.set_saved(self.settings.preferences.hud_layout());
        }
        if settings_open {
            return intents;
        }
        if self.game_menu_open {
            let reset_cooldown = frame
                .snapshot
                .map_or(0, |snapshot| snapshot.viewer.reset_cooldown);
            self.game_menu(ctx, reset_cooldown, &mut intents);
        }
        if let Some(text) = frame.connection {
            banner(
                ctx,
                "connection",
                text,
                Color32::from_rgb(255, 200, 80),
                40.0,
            );
        }
        if frame.choosing {
            self.character_selection(ctx, &mut intents);
        } else {
            self.roster.name_focused = false;
            self.invitation_focused = false;
        }
        let Some(snapshot) = frame.snapshot else {
            return intents;
        };
        world_labels::paint(
            ctx,
            snapshot,
            frame.labels,
            frame.project,
            frame.eye,
            frame.names,
            self.sheets.quests.as_ref(),
            &mut self.floating,
            now,
            world_labels::PlateInput {
                options: self.settings.preferences.nameplates(),
                reduced_motion,
                provisional: frame.combat_overlay.target_health,
            },
        );
        self.unit_frames(ctx, frame, snapshot, &mut intents);
        self.action_bar(ctx, frame, snapshot, &mut intents);
        if let Some((line, blocked)) = frame.interact_prompt {
            interact_prompt(ctx, line, blocked);
        }
        self.training_panel(ctx, frame, snapshot, &mut intents);
        self.feel_panel(ctx);
        self.minimap_and_tracker(ctx, frame, snapshot);
        let exploration = self.world_map.is_some().then(|| {
            mmorpg_client_model::exploration::exploration_map(
                frame.content,
                &snapshot.viewer.discoveries,
                self.sheets.quests.as_ref(),
            )
        });
        let journal = self
            .world_map
            .is_some()
            .then(|| mmorpg_client_model::journal::journal(frame.content, &snapshot.viewer.rares));
        if let Some(map) = &mut self.world_map
            && !map.show(ctx, Some(snapshot), exploration.as_ref(), journal.as_ref())
        {
            self.world_map = None;
        }
        self.chat_frame(ctx, snapshot, &mut intents);
        self.party(ctx, snapshot, &mut intents);
        if let Some(layout) = self.hud.show_editor(ctx) {
            if let Err(problem) = self.settings.save_hud(&layout) {
                self.refusal = Some((format!("HUD layout not saved: {problem}"), now));
            }
            self.hud.set_saved(self.settings.preferences.hud_layout());
        }
        self.depths_loot(ctx, snapshot, &mut intents);
        if let Some((text, at)) = &self.refusal
            && now.saturating_duration_since(*at) < REFUSAL_SECONDS
        {
            banner(ctx, "refusal", text, Color32::from_rgb(255, 80, 70), 80.0);
        }
        if let Some((text, at)) = &self.journal_notice
            && now.saturating_duration_since(*at) < JOURNAL_NOTICE_SECONDS
        {
            banner(ctx, "journal", text, Color32::from_rgb(255, 211, 77), 112.0);
        }
        if snapshot.viewer.dead {
            egui::Window::new("You died")
                .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 120.0))
                .resizable(false)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label("Your spirit waits in the world.");
                    if ui.button("Release spirit (R)").clicked() {
                        intents.push(UiIntent::ReleaseSpirit);
                    }
                });
        }
        self.bags(ctx, frame, snapshot, &mut intents);
        self.character(ctx, frame, snapshot, &mut intents);
        self.quest_log(ctx, frame, &mut intents);
        self.npc_dialog(ctx, frame, snapshot, npc, &mut intents);
        self.loot(ctx, snapshot, &mut intents);
        waystone_window(ctx, frame, snapshot, &mut intents);
        intents
    }

    /// The game menu (#636): Escape opens it when nothing else is open; Escape or Resume closes it.
    /// Its entries are the shared front end's (`mmorpg_client_model::front_end`).
    fn game_menu(&mut self, ctx: &egui::Context, reset_cooldown: u16, intents: &mut Vec<UiIntent>) {
        let theme = theme::shared();
        egui::Area::new(egui::Id::unique("game-menu"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                theme::panel().inner_margin(theme.space.lg).show(ui, |ui| {
                    ui.set_width(240.0);
                    ui.label(theme::heading("Game menu", theme.text.heading));
                    let _ = hosting_controls(ui, &self.hosting);
                    ui.add_space(theme.space.sm);
                    if self.reset_confirming {
                        self.reset_confirmation(ui, intents);
                        return;
                    }
                    for entry in front_end::game_menu(Platform::Native, Mode::Greyhaven) {
                        // Reset Character shows its cooldown (#1588); the zone still decides.
                        let label = match entry.action {
                            MenuAction::ResetCharacter => {
                                front_end::reset_character_label(reset_cooldown)
                            }
                            _ => entry.label.to_owned(),
                        };
                        let button = egui::Button::new(label)
                            .min_size(Vec2::new(ui.available_width(), 40.0));
                        if !ui.add(button).clicked() {
                            continue;
                        }
                        match entry.action {
                            MenuAction::Resume => self.game_menu_open = false,
                            MenuAction::Settings => {
                                self.game_menu_open = false;
                                self.settings.open = true;
                            }
                            MenuAction::EditHud => {
                                self.game_menu_open = false;
                                self.hud.begin_edit();
                            }
                            MenuAction::ResetCharacter => self.reset_confirming = true,
                            MenuAction::Leave | MenuAction::Quit => {
                                intents.push(UiIntent::Quit);
                            }
                        }
                    }
                });
            });
    }

    /// Reset Character's deliberate confirmation (#1525), in the game menu's place: what it
    /// does, then Cancel and the confirming button. Confirming sends the one command; the
    /// zone decides, and a refusal comes back as the usual feedback.
    fn reset_confirmation(&mut self, ui: &mut egui::Ui, intents: &mut Vec<UiIntent>) {
        let theme = theme::shared();
        let prompt = front_end::RESET_CHARACTER;
        ui.label(theme::heading(prompt.title, theme.text.heading));
        ui.add_space(theme.space.sm);
        ui.label(prompt.body);
        ui.add_space(theme.space.md);
        let size = Vec2::new(ui.available_width(), 40.0);
        if ui
            .add(egui::Button::new(prompt.cancel).min_size(size))
            .clicked()
        {
            self.reset_confirming = false;
        }
        if ui
            .add(egui::Button::new(prompt.confirm).min_size(size))
            .clicked()
        {
            self.reset_confirming = false;
            self.game_menu_open = false;
            intents.push(UiIntent::Command(ZoneCommand::ResetCharacter));
        }
    }

    /// The Characters screen (`mmorpg_client_model::front_end`), laid out as
    /// the browser's: mode tabs and heading top left, the stage in the middle,
    /// the roster and appearance on the right, the continuation panel with
    /// Enter World and Settings bottom left.
    fn character_selection(&mut self, ctx: &egui::Context, intents: &mut Vec<UiIntent>) {
        let theme = theme::shared();
        let margin = theme.space.xl;
        let [characters, _] = front_end::modes(Platform::Native);

        egui::Area::new(egui::Id::unique("selection-brand"))
            .anchor(Align2::LEFT_TOP, Vec2::new(margin, margin))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme.space.lg;
                    for card in front_end::modes(Platform::Native) {
                        mode_tab(ui, &card, card.mode == characters.mode);
                    }
                });
                ui.label(theme::heading(characters.heading, theme.text.display));
                ui.label(theme::muted(characters.tagline));
            });

        let window = &mut self.roster;
        let mut entered = None;
        let mut host_local = false;
        let mut join_invitation = None;
        // The look being edited follows the selection: a character's saved look, or the draft's.
        let shown = window
            .selected
            .and_then(|index| window.roster.characters.get(index))
            .map(|character| (character.id.clone(), character.look));
        if shown.as_ref().map(|(id, _)| id) != window.look_of.as_ref() {
            if window.look_of.is_none() {
                window.draft_look = window.look.look();
            }
            let look = shown.as_ref().map_or(window.draft_look, |(_, look)| *look);
            window.look = mmorpg_client_model::creator::LookSession::new(look);
            window.look_of = shown.map(|(id, _)| id);
            window.look_status = None;
        }
        let height = (ctx.content_rect().height() - 2.0 * margin - 24.0).max(240.0);
        egui::Area::new(egui::Id::unique("selection-sidebar"))
            .anchor(Align2::RIGHT_TOP, Vec2::new(-margin, margin))
            .show(ctx, |ui| {
                theme::panel().show(ui, |ui| {
                    ui.set_width(340.0);
                    egui::ScrollArea::vertical()
                        .max_height(height)
                        .min_scrolled_height(height)
                        .show(ui, |ui| character_sidebar(ui, window));
                });
            });

        egui::Area::new(egui::Id::unique("selection-turntable"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -140.0))
            .show(ctx, |ui| turntable(ui, &mut window.degrees));

        let chosen = window
            .selected
            .and_then(|index| window.roster.characters.get(index))
            .cloned();
        let mut open_settings = false;
        if std::mem::take(&mut self.enter_requested) && chosen.is_some() {
            entered.clone_from(&chosen);
        }
        if self.enter_hosted_when_ready {
            match self.hosting.state() {
                crate::hosting::State::Ready(..) => {
                    entered.clone_from(&chosen);
                    host_local = true;
                    self.enter_hosted_when_ready = false;
                }
                crate::hosting::State::Failed(_) | crate::hosting::State::Unrecoverable(_) => {
                    self.enter_hosted_when_ready = false;
                }
                crate::hosting::State::Stopped | crate::hosting::State::Working(_) => {}
            }
        }
        egui::Area::new(egui::Id::unique("selection-actions"))
            .anchor(Align2::LEFT_BOTTOM, Vec2::new(margin, -margin))
            .show(ctx, |ui| {
                theme::panel().show(ui, |ui| {
                    ui.set_width(420.0);
                    // A world started from these controls is entered once ready, like Host World.
                    if hosting_controls(ui, &self.hosting) && chosen.is_some() {
                        self.enter_hosted_when_ready = true;
                    }
                    if ui.add_enabled(
                        self.hosting.available && chosen.is_some() && !matches!(self.hosting.state(), crate::hosting::State::Working(_)),
                        egui::Button::new("Host World"),
                    ).clicked() {
                        self.hosting.start();
                        self.enter_hosted_when_ready = true;
                    }
                    ui.separator();
                    ui.label("Join an invited world");
                    self.invitation_focused = ui.add(egui::TextEdit::singleline(&mut self.invitation_text).hint_text("Paste moenarch.com invitation")).has_focus();
                    if let Some(problem) = &self.invitation_problem { ui.colored_label(theme::color(theme.color.danger), problem); }
                    if ui.add_enabled(chosen.is_some(), egui::Button::new("Join World")).clicked() {
                        match mmorpg_game_server::invitation::JoinInvite::parse(&self.invitation_text) {
                            Ok(invite) => { join_invitation = Some(invite); entered.clone_from(&chosen); self.invitation_problem = None; }
                            Err(error) => self.invitation_problem = Some(error),
                        }
                    }
                    ui.separator();
                    ui.label(theme::muted("LAST LOCATION"));
                    ui.label(RichText::new("Greyhaven Outpost").strong());
                    ui.add_space(theme.space.xs);
                    ui.horizontal(|ui| {
                        let label = chosen
                            .as_ref()
                            .map_or("Enter World".to_owned(), |character| {
                                format!("Enter World · {}", character.name)
                            });
                        if theme::primary_button(ui, &label, chosen.is_some() && !matches!(self.hosting.state(), crate::hosting::State::Working(_))).clicked() {
                            entered.clone_from(&chosen);
                        }
                        if ui
                            .add(egui::Button::new("Settings").min_size(Vec2::new(0.0, 48.0)))
                            .clicked()
                        {
                            open_settings = true;
                        }
                    });
                    ui.label(theme::muted(
                        "Characters on this machine are local presentation choices; the zone owns progress.",
                    ));
                });
            });
        if open_settings {
            self.settings.open = true;
        }
        if let Some(character) = entered {
            self.roster.name_focused = false;
            self.invitation_focused = false;
            self.character_name = Some(character.name.clone());
            intents.push(UiIntent::ChooseCharacter(
                character.id.clone(),
                character.class,
                character.sex,
                character.headwear,
                Box::new(character.look),
                host_local,
                join_invitation,
            ));
        }
    }

    fn unit_frames(
        &mut self,
        ctx: &egui::Context,
        frame: &UiFrame<'_>,
        snapshot: &ZoneSnapshot,
        intents: &mut Vec<UiIntent>,
    ) {
        let viewer = &snapshot.viewer;
        let panel = self.hud.frame();
        self.hud
            .area(ctx, HudWidget::PlayerFrame, PLAYER_FRAME)
            .show(ctx, |ui| {
                panel.show(ui, |ui| {
                    ui.set_width(230.0);
                    let class = viewer
                        .class
                        .map_or("Adventurer", |c| front_end::class_card(c.class).name);
                    let name = self.character_name.as_deref().unwrap_or("You");
                    frame_heading(
                        ui,
                        name.to_owned(),
                        theme::color(theme::shared().color.text_heading),
                        Some(format!("Level {} {class}", viewer.level)),
                    );
                    bar(
                        ui,
                        fraction(viewer.health, viewer.max_health),
                        format!("{} / {}", viewer.health, viewer.max_health),
                        theme::color(theme::game().nameplate.health_friendly),
                    );
                    if let Some(resource) = viewer.resource {
                        let estimate = frame.combat_overlay.resource;
                        let value = estimate.unwrap_or(f32::from(resource.value));
                        let prefix = if estimate.is_some() { "≈" } else { "" };
                        bar(
                            ui,
                            value / f32::from(resource.max.max(1)),
                            format!(
                                "{} {prefix}{value:.0} / {}",
                                resource.kind.name(),
                                resource.max
                            ),
                            resource_color(resource.kind),
                        );
                    }
                    bar(
                        ui,
                        frames::experience_fill(viewer),
                        frames::experience_text(viewer),
                        Color32::from_rgb(140, 80, 200),
                    );
                    // Breath (#274): shown only while it is spent; red once drowning.
                    let full = mmorpg_core::water::BREATH_MAX_TICKS;
                    if let Some(text) = texts::breath_text(viewer.breath) {
                        let color = if viewer.breath == 0 {
                            Color32::from_rgb(220, 60, 50)
                        } else {
                            Color32::from_rgb(90, 170, 230)
                        };
                        bar(
                            ui,
                            fraction(u32::from(viewer.breath), u32::from(full)),
                            text,
                            color,
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.label(format!("{} copper", viewer.copper));
                        if viewer.in_combat {
                            ui.colored_label(Color32::from_rgb(255, 120, 90), "in combat");
                        }
                    });
                    if ui
                        .button(if viewer.weapon_drawn {
                            "Sheathe weapon [H]"
                        } else {
                            "Draw weapon [H]"
                        })
                        .clicked()
                        && !viewer.dead
                    {
                        intents.push(UiIntent::Command(ZoneCommand::SetWeaponDrawn(
                            !viewer.weapon_drawn,
                        )));
                    }
                    if viewer.fight.is_some() {
                        ui.small("Left attack · Right charge · Shift roll · R/F/E/Q abilities");
                    } else if viewer.weapon_drawn {
                        ui.small("Sheathe your weapon to interact");
                    } else {
                        ui.small("E interact · H draw · Q/1–20/G/Z fight mode");
                    }
                    if let Some(stance) = viewer.stance {
                        ui.colored_label(
                            Color32::from_rgb(230, 200, 120),
                            texts::stance_text(stance),
                        );
                    }
                    // The held shield guard (#156): its lane and whether it protects.
                    if let Some(guard) = frames::guard_display(viewer.guard) {
                        let color = match guard.state {
                            GuardState::Broken => Color32::from_rgb(230, 80, 70),
                            GuardState::Protecting => Color32::from_rgb(200, 210, 225),
                            GuardState::Suspended => Color32::from_rgb(140, 145, 155),
                        };
                        ui.colored_label(color, guard.label);
                    }
                    // The sword → Shield Bash follow-up (#157), and the cleave's extra
                    // swing (#910).
                    if let Some(combo) = viewer.combo {
                        let color = if combo.is_open() {
                            Color32::from_rgb(255, 210, 90)
                        } else {
                            Color32::from_rgb(200, 180, 120)
                        };
                        ui.colored_label(color, texts::combo_text(combo));
                    }
                    // Sword mastery (#915) once practised.
                    if let Some(text) = texts::mastery_text(viewer.mastery) {
                        ui.colored_label(theme::color(theme::game().combat_text.mastery), text);
                    }
                    auras(ui, &snapshot.auras);
                });
            });
        let Some(target) = viewer.target else {
            // Edit HUD arranges the frame without a target (#1650).
            let size = Vec2::new(230.0, 60.0);
            self.hud
                .placeholder(ctx, HudWidget::TargetFrame, TARGET_FRAME, size);
            return;
        };
        let unit = snapshot.entities.iter().find(|e| e.entity() == target);
        self.hud
            .area(ctx, HudWidget::TargetFrame, TARGET_FRAME)
            .show(ctx, |ui| {
                panel.show(ui, |ui| {
                    ui.set_width(230.0);
                    let title = frames::target_title(&(frame.names)(target), unit);
                    match unit {
                        Some(unit) => {
                            let tone = mmorpg_client_model::nameplates::Tone::of(unit);
                            let color = if unit.flags.tapped_by_other {
                                theme::color(theme::game().nameplate.tapped)
                            } else {
                                theme::color(tone.name_color())
                            };
                            frame_heading(ui, title, color, None);
                            if let Some(status) = frames::target_status(Some(unit)) {
                                ui.label(status);
                            } else {
                                let estimate = frame
                                    .combat_overlay
                                    .target_health
                                    .filter(|(target, _)| *target == unit.entity());
                                let percent =
                                    estimate.map_or(f32::from(unit.health_percent), |(_, hp)| hp);
                                let text = frame
                                    .combat_overlay
                                    .impact
                                    .filter(|impact| impact.target == unit.entity())
                                    .map_or_else(
                                        || {
                                            format!(
                                                "{}{percent:.0}%",
                                                if estimate.is_some() { "≈" } else { "" }
                                            )
                                        },
                                        |impact| {
                                            format!("≈{percent:.0}% (−{} estimated)", impact.damage)
                                        },
                                    );
                                bar(ui, percent / 100.0, text, theme::color(tone.health_color()));
                            }
                        }
                        None => {
                            frame_heading(
                                ui,
                                title,
                                theme::color(theme::shared().color.text_muted),
                                None,
                            );
                            ui.label(frames::target_status(None).unwrap_or_default());
                        }
                    }
                    if let Some(cast) = snapshot.target_detail.cast {
                        cast_bar(ui, cast);
                    }
                    // Divine Reckoning (#936): the harm this enemy dealt the viewer and nearby
                    // allies, ready to return; the browser HUD says the same.
                    if viewer.reckoning > 0 {
                        ui.colored_label(
                            Color32::from_rgb(255, 214, 90),
                            format!("Reckoning {} stored", viewer.reckoning),
                        );
                    }
                    auras(ui, &snapshot.target_detail.auras);
                    if let Some(tot) = snapshot.target_of_target {
                        ui.small(format!("Target: {}", (frame.names)(tot)));
                    }
                    ui.horizontal(|ui| {
                        if matches!(target, EntityRef::Npc(_)) && ui.button("Talk (E)").clicked() {
                            intents.push(UiIntent::Talk);
                        }
                        if unit.is_some_and(|u| u.flags.lootable)
                            && snapshot.loot.is_some()
                            && ui.button("Loot").clicked()
                        {
                            self.dismissed_loot = None;
                        }
                        if let EntityRef::Player(player) = target
                            && player != snapshot.viewer_id
                            && party_can_invite(snapshot)
                            && ui.button("Invite").clicked()
                        {
                            intents.push(UiIntent::Party(
                                mmorpg_protocol::party::PartyRequest::InvitePlayer { player },
                            ));
                        }
                        if ui.button("Clear").clicked() {
                            intents.push(UiIntent::Select(None));
                        }
                    });
                });
            });
    }

    fn action_bar(
        &mut self,
        ctx: &egui::Context,
        frame: &UiFrame<'_>,
        snapshot: &ZoneSnapshot,
        intents: &mut Vec<UiIntent>,
    ) {
        let panel = self.hud.frame();
        let timing = self.blows.timing(snapshot);
        self.hud
            .area(ctx, HudWidget::ActionBar, ACTION_BAR)
            .show(ctx, |ui| {
                panel.show(ui, |ui| {
                    // A pressed ability shows its cast and the global cooldown before the zone
                    // answers (#1764).
                    let predicted = frame.combat_overlay.cast;
                    if let Some(cast) =
                        ability_start::shown_cast(snapshot.viewer.cast, predicted)
                    {
                        let rect = cast_bar(ui, cast);
                        cast_timing(ui, rect, timing);
                    }
                    ui.horizontal(|ui| {
                        let mut slots = frame.hud.map(|hud| hud.slots.clone()).unwrap_or_default();
                        ability_start::predict_cooldowns(&mut slots, predicted);
                        let per_row = mmorpg_client_model::hud::ACTION_BAR_ROW_SLOTS;
                        ui.vertical(|ui| {
                            for (row, row_slots) in slots.chunks(per_row).enumerate() {
                                ui.horizontal(|ui| {
                                    for (offset, slot) in row_slots.iter().enumerate() {
                                        let index = row * per_row + offset;
                                        let key = if snapshot.viewer.fight.is_some() {
                                            self.settings.bindings.key_label(&format!("ability.slot{}",index+1),true).unwrap_or_default()
                                        } else {
                                            mmorpg_client_model::hud::slot_key_label(index)
                                        };
                                        let definition = ability_by_id(
                                            mmorpg_core::AbilityId::new(slot.ability),
                                        );
                                        let name = definition.map_or("?", |ability| ability.name);
                                        let locked = !slot.learned;
                                        let badge = hud::slot_badge(slot);
                                        let label = if badge.is_empty() {
                                            format!("{key}\n{name}")
                                        } else {
                                            format!("{key}\n{name}\n{}", badge)
                                        };
                                        let text = RichText::new(label).size(12.0);
                                        // A selection beyond reach reddens the label (#1647).
                                        let text = if !locked && slot.out_of_range {
                                            text.color(Color32::from_rgb(255, 120, 110))
                                        } else {
                                            text
                                        };
                                        let image =
                                            self.ability_art.image(ctx, slot.ability, locked);
                                        let button = match image {
                                            Some(image) => {
                                                egui::Button::image_and_text(image, text)
                                                    .image_tint_follows_text_color(false)
                                            }
                                            None => egui::Button::new(text),
                                        }
                                        .min_size(Vec2::new(86.0, 46.0))
                                        .selected(slot.casting);
                                        let button = if !locked && slot.resource_short {
                                            button.fill(Color32::from_rgb(30, 50, 95))
                                        } else {
                                            button
                                        };
                                        // A combo whose condition holds on the target (#1771)
                                        // rims the slot in gold.
                                        let button = if !locked && slot.combo_ready {
                                            button.stroke(egui::Stroke::new(
                                                2.0,
                                                Color32::from_rgb(255, 205, 80),
                                            ))
                                        } else {
                                            button
                                        };
                                        let response =
                                            // A stagger or a fall (#1627) holds the bar.
                                            ui.add_enabled(!snapshot.viewer.dead && !slot.held, button);
                                        if let Some(cooldown) = slot.cooldown {
                                            let share = cooldown.share();
                                            let rect = response.rect;
                                            let covered = egui::Rect::from_min_max(
                                                egui::pos2(
                                                    rect.min.x,
                                                    rect.max.y - rect.height() * share,
                                                ),
                                                rect.max,
                                            );
                                            ui.painter().rect_filled(
                                                covered,
                                                2.0,
                                                Color32::from_black_alpha(match cooldown.kind {
                                                    CooldownKind::Ability => 170,
                                                    CooldownKind::Global => 110,
                                                }),
                                            );
                                            if let Some(seconds) = cooldown.shown_seconds() {
                                                ui.painter().text(
                                                    rect.center(),
                                                    Align2::CENTER_CENTER,
                                                    seconds.to_string(),
                                                    egui::FontId::proportional(18.0),
                                                    Color32::WHITE,
                                                );
                                            }
                                        }
                                        if response.clicked() {
                                            intents.push(UiIntent::AbilitySlot(index as u8 + 1));
                                        }
                                        // The shared availability line (#1647), read from this
                                        // frame's projection, so an open tooltip stays current.
                                        let resource = frame
                                            .hud
                                            .and_then(|hud| hud.resource)
                                            .map(|resource| resource.kind);
                                        let mut tip = name.to_owned();
                                        // Its combos (#1771), one line each.
                                        for line in definition
                                            .map(hud::combo_lines)
                                            .unwrap_or_default()
                                        {
                                            tip.push('\n');
                                            tip.push_str(&line);
                                        }
                                        let availability =
                                            hud::availability_line(slot, resource);
                                        if let Some(line) = &availability {
                                            tip.push('\n');
                                            tip.push_str(line);
                                        }
                                        response
                                            .on_hover_text(tip.as_str())
                                            .on_disabled_hover_text(tip);
                                    }
                                });
                            }
                        });
                        if let Some(problem) = self.ability_art.problem() {
                            ui.colored_label(
                                Color32::LIGHT_RED,
                                format!("Ability artwork unavailable: {problem}"),
                            );
                        }
                        ui.separator();
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                if ui.button("Bags (B)").clicked() {
                                    self.bags_open = !self.bags_open;
                                }
                                if ui.button("Character (C)").clicked() {
                                    self.character_open = !self.character_open;
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui.button("Quests (L)").clicked() {
                                    self.quest_log_open = !self.quest_log_open;
                                }
                                if ui.button("Chat (Enter)").clicked() {
                                    self.chat_focus_requested = true;
                                }
                            });
                        });
                    });
                });
            });
    }

    fn minimap_and_tracker(
        &mut self,
        ctx: &egui::Context,
        frame: &UiFrame<'_>,
        snapshot: &ZoneSnapshot,
    ) {
        let panel = self.hud.frame();
        if self.hud.shown(HudWidget::Minimap) {
            self.hud
                .area(ctx, HudWidget::Minimap, MINIMAP)
                .show(ctx, |ui| {
                    panel.show(ui, |ui| {
                        ui.set_width(200.0);
                        self.minimap.paint(
                            ui,
                            200.0,
                            snapshot,
                            self.sheets.quests.as_ref(),
                            frame.content,
                            frame.forward,
                            self.zoom,
                        );
                        ui.horizontal(|ui| {
                            if ui.small_button("−").on_hover_text("Zoom out").clicked() {
                                self.zoom = (self.zoom + 1).min(minimap::RADII_METRES.len() - 1);
                            }
                            if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                                self.zoom = self.zoom.saturating_sub(1);
                            }
                            ui.small(format!("{} m", minimap::RADII_METRES[self.zoom]));
                        });
                    });
                });
        }
        if !self.hud.shown(HudWidget::QuestTracker) {
            return;
        }
        // By default the tracker sits under the minimap where the minimap is at its default
        // place, else in the minimap's corner (#1650).
        let layout = self.hud.layout();
        let under_minimap = layout.shown(HudWidget::Minimap)
            && layout.placement(HudWidget::Minimap).anchor == Anchor::Default;
        let top = match self.hud.rect(HudWidget::Minimap) {
            Some(rect) if under_minimap => rect.max.y - ctx.content_rect().min.y + 6.0,
            _ => MINIMAP.1.y,
        };
        self.hud
            .area(
                ctx,
                HudWidget::QuestTracker,
                (Align2::RIGHT_TOP, Vec2::new(MINIMAP.1.x, top)),
            )
            .show(ctx, |ui| {
                panel.show(ui, |ui| {
                    ui.set_width(200.0);
                    self.quest_tracker(ui, frame);
                    if ui.min_rect().height() < 1.0 {
                        ui.weak("No active quests.");
                    }
                });
            });
    }
}

/// A roster row's second line, as the browser's: level, class, body and home.
/// The selection screen's sidebar: the local roster, then the selected character's appearance
/// editor or the creation form with the draft's (#183, #1374).
fn character_sidebar(ui: &mut egui::Ui, window: &mut RosterWindow) {
    let theme = theme::shared();
    if let Some(problem) = &window.problem {
        ui.colored_label(theme::color(theme.color.danger), problem);
    }
    ui.label(theme::heading("Characters", theme.text.heading));
    let full = window.roster.characters.len() >= MAX_CHARACTERS;
    for (index, character) in window.roster.characters.iter().enumerate() {
        let selected = window.selected == Some(index);
        let text = RichText::new(format!(
            "{}\n{}",
            character.name,
            character_line(character.class, character.sex)
        ));
        let row = egui::Button::selectable(selected, text)
            .min_size(Vec2::new(ui.available_width(), 44.0));
        if ui.add(row).clicked() {
            window.selected = Some(index);
            window.confirm_delete = false;
        }
    }
    let create = egui::Button::selectable(window.selected.is_none(), "+  Create character")
        .min_size(Vec2::new(ui.available_width(), 36.0));
    if ui.add_enabled(!full, create).clicked() {
        window.selected = None;
    }
    ui.label(theme::muted(format!(
        "{} / {MAX_CHARACTERS} local characters",
        window.roster.characters.len()
    )));
    ui.separator();
    window.name_focused = false;
    match window.selected {
        Some(index) if index < window.roster.characters.len() => {
            let character = window.roster.characters[index].clone();
            ui.label(theme::heading("Appearance", theme.text.heading));
            appearance(
                ui,
                window,
                character.sex,
                character.headwear,
                Some(index),
                &mmorpg_client_model::creator::CreatorGroup::ALL,
            );
            ui.add_space(theme.space.sm);
            let delete = if window.confirm_delete {
                "Confirm delete"
            } else {
                "Delete character"
            };
            if ui.button(delete).clicked() {
                if window.confirm_delete {
                    match window.roster.delete(index) {
                        Ok(()) => {
                            window.selected = (!window.roster.characters.is_empty()).then_some(0);
                        }
                        Err(problem) => window.problem = Some(problem),
                    }
                    window.confirm_delete = false;
                } else {
                    window.confirm_delete = true;
                }
            }
        }
        _ => {
            window.selected = None;
            if creation_step(ui, window, full) {
                match window.roster.create(
                    &window.name,
                    window.class,
                    window.sex,
                    window.headwear,
                    window.look.look(),
                ) {
                    Ok(index) => {
                        window.selected = Some(index);
                        window.name.clear();
                        window.problem = None;
                        window.draft_look = mmorpg_core::Appearance::DEFAULT;
                        // The new character's session opens with the look it was created with.
                        window.look = mmorpg_client_model::creator::LookSession::new(
                            window.roster.characters[index].look,
                        );
                        window.look_of = Some(window.roster.characters[index].id.clone());
                        window.look_status = Some("Created with this look".to_owned());
                        // The next draft starts over, and the new character shows whole (#1528).
                        window.step = mmorpg_client_model::creator::CreationStep::Class;
                        window
                            .editor
                            .select(mmorpg_client_model::creator::CreatorGroup::Body);
                    }
                    Err(problem) => window.problem = Some(problem),
                }
            }
        }
    }
}

/// The appearance editor of the shown look on `sex`'s body (#1374): a stored character
/// (`stored`) keeps each settled change at once, as the browser does (Atlas 6.4.i1331); the
/// draft's look is kept by Create. Undo changes goes back to the look the editor opened with.
fn appearance(
    ui: &mut egui::Ui,
    window: &mut RosterWindow,
    sex: Sex,
    headwear: Headwear,
    stored: Option<usize>,
    groups: &[mmorpg_client_model::creator::CreatorGroup],
) {
    for event in window
        .editor
        .show(ui, groups, sex, &mut window.look, headwear)
    {
        let change = match event {
            creator::Event::Headwear(hat) => {
                match stored {
                    Some(index) => {
                        if let Err(problem) = window.roster.set_headwear(index, hat) {
                            window.problem = Some(problem);
                        }
                    }
                    None => window.headwear = hat,
                }
                continue;
            }
            creator::Event::Look {
                settled: false,
                change,
            } => {
                window.look_status = Some(change);
                continue;
            }
            creator::Event::Look { change, .. } => change,
            creator::Event::Reverted => "Undo changes".to_owned(),
        };
        window.look_status = Some(match stored {
            Some(index) => match window.roster.set_look(index, window.look.look()) {
                Ok(()) => format!("Saved · {change}"),
                Err(problem) => format!("{change} · {problem}"),
            },
            None => format!("{change} · kept when you create the character"),
        });
    }
    ui.label(theme::muted(
        window
            .look_status
            .as_deref()
            .unwrap_or("Changes save as you make them."),
    ));
}

/// The creation draft one step at a time (#1528, the shared `creator::CreationStep`): the
/// class, the body, the face, the hair, then the name with a review. The step rail and Back go
/// to any step without losing the draft; **Skip to name** leaves the optional steps as they
/// are. Each step frames the stage as its first group does. True when Create is pressed.
fn creation_step(ui: &mut egui::Ui, window: &mut RosterWindow, full: bool) -> bool {
    use mmorpg_client_model::creator::CreationStep;
    let theme = theme::shared();
    let step = window.step;
    if step.groups().is_empty() {
        // The class and the review show the whole figure as it will enter, headwear on.
        window.editor.framing = step.framing();
        window.editor.headwear_picked = false;
    }
    let mut go = None;
    ui.label(theme::heading(step.title(), theme.text.heading));
    ui.horizontal_wrapped(|ui| {
        for candidate in CreationStep::ALL {
            let text = format!("{}. {}", candidate.index() + 1, candidate.label());
            if ui.selectable_label(candidate == step, text).clicked() && candidate != step {
                go = Some(candidate);
            }
        }
    });
    ui.label(theme::muted(step.hint()));
    ui.add_space(theme.space.xs);
    let (sex, headwear) = (window.sex, window.headwear);
    match step {
        CreationStep::Class => {
            for &class in PlayerClass::VARIANTS {
                let card = front_end::class_card(class);
                let text = RichText::new(format!("{}\n{}", card.name, card.role));
                let row = egui::Button::selectable(window.class == class, text)
                    .min_size(Vec2::new(ui.available_width(), 40.0));
                if ui.add(row).clicked() && window.class != class {
                    window.class = class;
                    window.headwear = Headwear::for_class(class);
                }
            }
            ui.label(theme::muted(
                front_end::class_card(window.class).description,
            ));
        }
        CreationStep::Body => {
            ui.horizontal(|ui| {
                for (sex, label) in [(Sex::Female, "Female"), (Sex::Male, "Male")] {
                    if ui.selectable_value(&mut window.sex, sex, label).clicked() {
                        // A choice the new body cannot draw takes the one it can.
                        let fitted = creator::fit_to_body(window.look.look(), sex);
                        window.look.set(fitted);
                    }
                }
            });
            let sex = window.sex;
            appearance(ui, window, sex, headwear, None, step.groups());
        }
        CreationStep::Face | CreationStep::Hair => {
            appearance(ui, window, sex, headwear, None, step.groups());
        }
        CreationStep::Review => {
            ui.label(theme::muted("Name"));
            let edit = ui.add(
                egui::TextEdit::singleline(&mut window.name)
                    .hint_text("2–24 letters")
                    .char_limit(48)
                    .desired_width(f32::INFINITY),
            );
            window.name_focused = edit.has_focus();
            let card = front_end::class_card(window.class);
            let look = window.look.look();
            let figure = match sex {
                Sex::Male => mmorpg_presentation::units::imported::Figure::Male,
                Sex::Female => mmorpg_presentation::units::imported::Figure::Female,
            };
            let hair = &mmorpg_presentation::units::hair::HAIR[usize::from(look.hair.code())];
            let hair = if hair.offered(figure) {
                hair.label
            } else {
                "Body default"
            };
            let beard = mmorpg_presentation::units::hair::FACIAL_HAIR
                [usize::from(look.facial_hair.code())]
            .label;
            egui::Grid::new("creation-review")
                .num_columns(2)
                .show(ui, |ui| {
                    for (label, value) in [
                        ("Class", format!("{} · {}", card.name, card.role)),
                        (
                            "Body",
                            match sex {
                                Sex::Female => "Female".to_owned(),
                                Sex::Male => "Male".to_owned(),
                            },
                        ),
                        ("Hair", hair.to_owned()),
                        ("Facial hair", beard.to_owned()),
                        ("Headwear", headwear.title().to_owned()),
                        ("Starts", "Level 1 · Greyhaven Outpost".to_owned()),
                    ] {
                        ui.label(theme::muted(label));
                        ui.label(value);
                        ui.end_row();
                    }
                });
            ui.label(theme::muted(card.description));
        }
    }
    ui.add_space(theme.space.sm);
    let mut create = false;
    ui.horizontal_wrapped(|ui| {
        if step != CreationStep::Class && ui.button("Back").clicked() {
            go = Some(step.previous());
        }
        if step.optional()
            && ui
                .button("Skip to name")
                .on_hover_text("Keep the rest of the look as it is")
                .clicked()
        {
            go = Some(CreationStep::Review);
        }
        if step == CreationStep::Review {
            create = ui
                .add_enabled(!full, egui::Button::new("Create character"))
                .clicked();
        } else if ui.button("Continue").clicked() {
            go = Some(step.next());
        }
    });
    if let Some(next) = go {
        window.step = next;
        match next.groups().first() {
            Some(&group) => window.editor.select(group),
            None => window.editor.framing = next.framing(),
        }
        window.editor.headwear_picked = false;
    }
    create
}

fn character_line(class: PlayerClass, sex: Sex) -> String {
    let body = match sex {
        Sex::Female => "Female",
        Sex::Male => "Male",
    };
    format!(
        "1 {} · {body} · Greyhaven",
        front_end::class_card(class).name
    )
}

/// One selection-screen mode tab: small capitals, gold underline when chosen,
/// disabled with the reason when this platform cannot play the mode yet.
fn mode_tab(ui: &mut egui::Ui, card: &front_end::ModeCard, selected: bool) {
    let theme = theme::shared();
    let ink = if selected {
        theme.color.gold_bright
    } else {
        theme.color.text_muted
    };
    let text = RichText::new(card.label.to_uppercase())
        .size(theme.text.small)
        .strong()
        .color(theme::color(ink));
    let response = ui.add_enabled(
        card.unavailable.is_none(),
        egui::Button::new(text).frame(false),
    );
    if selected {
        let rect = response.rect;
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() + 1.0,
            egui::Stroke::new(2.0, theme::color(theme.color.gold)),
        );
    }
    if let Some(reason) = card.unavailable {
        response.on_disabled_hover_text(reason);
    }
}

/// Turntable controls, as the browser's left/right/Reset view buttons.
fn turntable(ui: &mut egui::Ui, degrees: &mut f32) {
    ui.horizontal(|ui| {
        if ui.button("<").on_hover_text("Turn left").clicked() {
            *degrees = (*degrees - TURN_STEP_DEGREES).rem_euclid(360.0);
        }
        ui.add(
            egui::Slider::new(degrees, 0.0..=359.0)
                .suffix("°")
                .show_value(false),
        );
        if ui.button(">").on_hover_text("Turn right").clicked() {
            *degrees = (*degrees + TURN_STEP_DEGREES).rem_euclid(360.0);
        }
        if ui.button("Reset view").clicked() {
            *degrees = 0.0;
        }
    });
}

fn fraction(value: u32, max: u32) -> f32 {
    if max == 0 {
        0.0
    } else {
        (value as f32 / max as f32).clamp(0.0, 1.0)
    }
}

fn resource_color(kind: ResourceKind) -> Color32 {
    theme::color(theme::game().resource(kind))
}

fn panel_frame() -> egui::Frame {
    theme::panel().inner_margin(8.0)
}

/// Whether the viewer may invite someone: alone, or leading its party.
fn party_can_invite(snapshot: &ZoneSnapshot) -> bool {
    match snapshot
        .party
        .as_ref()
        .and_then(|state| state.roster.as_ref())
    {
        None => true,
        Some(roster) => {
            roster.members.first().and_then(|member| member.player) == Some(snapshot.viewer_id)
        }
    }
}

/// A unit frame bar: the nameplates' bar shape at frame size (#1651), its value written over it
/// in outlined small text.
fn bar(ui: &mut egui::Ui, fill: f32, text: String, color: Color32) -> egui::Rect {
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0), egui::Sense::hover());
    let painter = ui.painter();
    let edge = theme::color(theme::game().nameplate.edge);
    world_labels::bar_shape(painter, rect, fill, None, color, edge, 1.0);
    let galley = painter.layout_no_wrap(
        text,
        egui::FontId::proportional(theme::shared().text.small - 1.0),
        Color32::WHITE,
    );
    let at = rect.center() - galley.size() / 2.0;
    world_labels::outlined(painter, at, &galley, 1.0);
    rect
}

/// A unit frame's heading (#1651): the name strong in its colour, and to the right the level
/// in the nameplates' level colour.
fn frame_heading(ui: &mut egui::Ui, name: String, color: Color32, level: Option<String>) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(name)
                .strong()
                .size(theme::shared().text.body)
                .color(color),
        );
        if let Some(level) = level {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(level)
                        .size(theme::shared().text.small)
                        .color(theme::color(theme::game().nameplate.level)),
                );
            });
        }
    });
}

fn cast_bar(ui: &mut egui::Ui, cast: mmorpg_core::CastView) -> egui::Rect {
    let view = hud::cast_bar(cast);
    let name = ability_by_id(cast.ability).map_or("Casting", |a| a.name);
    let color = theme::color(theme::game().cast(view.channel));
    bar(ui, view.fill, name.to_owned(), color)
}

/// The cast bar's timing marker (#1770, `blow_clock`): a red notch where the target's pending
/// blow lands before the cast is done, or a small green notch at the end when the cast finishes
/// with time to dodge it. The browser's cast bar shows the same.
fn cast_timing(ui: &egui::Ui, rect: egui::Rect, timing: Option<CastTiming>) {
    let (at, color, width) = match timing {
        None => return,
        Some(CastTiming::Safe) => (1.0, Color32::from_rgb(120, 220, 130), 2.0),
        Some(CastTiming::Blow(at)) => (at, theme::color(theme::shared().color.danger), 3.0),
    };
    let x = rect.left() + rect.width() * at;
    ui.painter().line_segment(
        [
            egui::pos2(x, rect.top() - 2.0),
            egui::pos2(x, rect.bottom() + 2.0),
        ],
        egui::Stroke::new(width, color),
    );
}

/// A unit frame's auras (`mmorpg_client_model::hud::aura_rows`): buffs on one line, debuffs on
/// the next, each its name and timer with the effect as tooltip.
fn auras(ui: &mut egui::Ui, auras: &[mmorpg_core::AuraView]) {
    let rows = hud::aura_rows(auras);
    for (row, color) in [
        (&rows.buffs, Color32::from_rgb(150, 220, 140)),
        (&rows.debuffs, Color32::from_rgb(235, 130, 110)),
    ] {
        if row.is_empty() {
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            for aura in row {
                let name = aura.label.split(':').next().unwrap_or_default();
                // The shared combo statuses (#1771) keep their own tint.
                let color = match mmorpg_core::AbilityId::new(aura.ability) {
                    mmorpg_core::ability::ids::CHILLED => Color32::from_rgb(140, 210, 255),
                    mmorpg_core::ability::ids::EXPOSED => Color32::from_rgb(255, 160, 60),
                    mmorpg_core::ability::ids::JUDGED => Color32::from_rgb(255, 225, 120),
                    _ => color,
                };
                ui.small(RichText::new(format!("{name} {}", aura.timer)).color(color))
                    .on_hover_text(&aura.label);
            }
        });
    }
}

/// The waystone panel (#145): while the living viewer stands within reach of a stone, its
/// unlocked destinations, each one click away. The zone checks reach, unlocks and combat.
fn waystone_window(
    ctx: &egui::Context,
    frame: &UiFrame<'_>,
    snapshot: &ZoneSnapshot,
    intents: &mut Vec<UiIntent>,
) {
    let Some(offer) = mmorpg_client_model::panels::waystone_offer(snapshot, frame.content) else {
        return;
    };
    egui::Window::new("Waystone")
        .anchor(Align2::RIGHT_CENTER, Vec2::new(-24.0, 0.0))
        .resizable(false)
        .collapsible(false)
        .show(ctx, |ui| {
            ui.set_width(220.0);
            ui.label(RichText::new(offer.name).strong());
            for (waystone, name) in offer.destinations {
                if ui
                    .add_enabled(!snapshot.viewer.in_combat, egui::Button::new(name))
                    .clicked()
                {
                    intents.push(UiIntent::Command(ZoneCommand::UseWaystone { waystone }));
                }
            }
            if !offer.status.is_empty() {
                ui.small(offer.status);
            }
        });
}

/// The Interact prompt (#1649): one compact line under the view's centre, a muted one when
/// blocked. A hint; it takes no input.
fn interact_prompt(ctx: &egui::Context, line: &str, blocked: bool) {
    let color = if blocked {
        Color32::from_rgb(190, 190, 196)
    } else {
        Color32::from_rgb(236, 242, 250)
    };
    egui::Area::new(egui::Id::unique("interact-prompt"))
        .anchor(Align2::CENTER_CENTER, Vec2::new(0.0, 120.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_black_alpha(150))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.label(RichText::new(line).size(16.0).color(color));
                });
        });
}

fn banner(ctx: &egui::Context, id: &str, text: &str, color: Color32, top: f32) {
    egui::Area::new(egui::Id::unique(id))
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, top))
        .interactable(false)
        .show(ctx, |ui| {
            ui.label(RichText::new(text).size(18.0).strong().color(color));
        });
}

fn line_color(kind: LineKind) -> Color32 {
    theme::color(theme::game().chat(kind))
}

/// Shared between character selection and the in-world game menu. True when the owner
/// started a world from here (the archive action), so selection enters it once ready.
fn hosting_controls(ui: &mut egui::Ui, hosting: &crate::hosting::Hosting) -> bool {
    use crate::hosting::State;
    let mut started = false;
    match hosting.state() {
        State::Stopped => {
            ui.label("Local world stopped");
        }
        State::Working(message) => {
            ui.spinner();
            ui.label(message);
        }
        State::Ready(world, status) => {
            ui.label("Local world running · continues after you quit");
            if let Some(invitation) = status.invitation {
                ui.label("World invitation");
                let mut displayed = invitation.clone();
                ui.add(
                    egui::TextEdit::multiline(&mut displayed)
                        .desired_rows(2)
                        .interactive(false),
                );
                if ui.button("Copy invitation").clicked() {
                    ui.ctx().copy_text(invitation);
                }
            } else {
                ui.label(
                    status
                        .problem
                        .unwrap_or_else(|| "Registering world for invitations…".into()),
                );
                if ui.button("Retry sharing").clicked() {
                    hosting.retry_sharing();
                }
            }
            for guest in status.guests {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "Guest {}{}",
                        guest.code,
                        if guest.pending {
                            " wants to join"
                        } else if guest.revoked {
                            " · access removed"
                        } else {
                            " · admitted"
                        }
                    ));
                    // Deny only ends this request; Block and Remove persist a refusal
                    // that keeps progression, and Forget frees a refused key (#1144).
                    let actions: &[(&str, GuestDecision)] = if guest.pending {
                        &[
                            ("Approve", GuestDecision::Approve),
                            ("Deny", GuestDecision::Deny),
                            ("Block", GuestDecision::Block),
                        ]
                    } else if guest.revoked {
                        &[
                            ("Approve", GuestDecision::Approve),
                            ("Forget", GuestDecision::Forget),
                        ]
                    } else {
                        &[("Remove", GuestDecision::Block)]
                    };
                    for (label, decision) in actions {
                        if ui.button(*label).clicked() {
                            hosting.guest_decision(guest.key.clone(), *decision);
                        }
                    }
                });
            }
            let _ = world;
            if ui.button("Stop World").clicked() {
                hosting.stop();
            }
        }
        State::Failed(error) => {
            ui.colored_label(theme::color(theme::shared().color.danger), error);
            if ui.button("Check local world").clicked() {
                hosting.refresh();
            }
            if ui.button("Retry Stop World").clicked() {
                hosting.stop();
            }
        }
        State::Unrecoverable(error) => {
            let theme = theme::shared();
            ui.colored_label(theme::color(theme.color.danger), error);
            ui.label(theme::muted(
                "Archiving moves this world into the save folder's archive/; nothing is deleted and your characters stay.",
            ));
            // Only on this click: a saved world is never reset silently (#1600).
            if ui
                .button("Archive this world and start a new one")
                .clicked()
            {
                hosting.archive_and_start();
                started = true;
            }
            if ui.button("Check local world").clicked() {
                hosting.refresh();
            }
        }
    }
    started
}
