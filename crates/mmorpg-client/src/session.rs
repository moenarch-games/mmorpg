//! Owns network progress, bounded resume, input delivery and shutdown for a window.
use crate::{
    ClientError,
    network::{ClientSession, PredictedBody, SessionError},
};
use mmorpg_client_model::outbox::{
    MovementCommands, MovementInput, MovementOutbox, RESEND_INTERVAL_MS,
};
use mmorpg_core::{EntityRef, FightAim, FightInput, ZoneCommand, ZoneSnapshot};
use mmorpg_protocol::party::PartyRequest;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, watch};

/// The window's half of the party link: requests out, refusal notes back (#404).
pub struct PartyClient {
    requests: mpsc::UnboundedSender<PartyRequest>,
    notes: std::sync::mpsc::Receiver<String>,
}

impl PartyClient {
    pub fn send(&self, request: PartyRequest) {
        let _ = self.requests.send(request);
    }

    /// Notes to show in the chat log since the last call.
    pub fn notes(&self) -> impl Iterator<Item = String> + '_ {
        self.notes.try_iter()
    }
}

/// The session's half of the party link.
pub struct PartyLink {
    requests: mpsc::UnboundedReceiver<PartyRequest>,
    notes: std::sync::mpsc::Sender<String>,
}

/// A connected party link.
#[must_use]
pub fn party_link() -> (PartyClient, PartyLink) {
    let (request_sender, requests) = mpsc::unbounded_channel();
    let (note_sender, notes) = std::sync::mpsc::channel();
    (
        PartyClient {
            requests: request_sender,
            notes,
        },
        PartyLink {
            requests,
            notes: note_sender,
        },
    )
}

/// The party exchange under way, at most one, so requests reach the host in order. It runs as
/// its own task: a host may take seconds to answer, and the session must not wait for it.
/// Dropping this lets the exchange finish, because a WebRTC control lane abandoned halfway
/// would hand its late answer to the next request.
struct PartyExchange(Option<tokio::task::JoinHandle<()>>);

impl PartyExchange {
    const fn is_idle(&self) -> bool {
        self.0.is_none()
    }

    fn start(&mut self, exchange: impl Future<Output = ()> + Send + 'static) {
        self.0 = Some(tokio::spawn(exchange));
    }

    /// Waits for the exchange under way; pends while there is none.
    async fn finished(&mut self) {
        let Some(exchange) = self.0.as_mut() else {
            return std::future::pending().await;
        };
        let _ = exchange.await;
        self.0 = None;
    }
}

const RESEND_INTERVAL: Duration = Duration::from_millis(RESEND_INTERVAL_MS as u64);

/// A watch update can merge a whole click. Preserve the order and original aim of its
/// edges, without an unbounded queue if the connection stalls.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FightEdges {
    serial: u32,
    edges: [Option<(FightInput, FightAim)>; 8],
}

impl FightEdges {
    pub fn push(&mut self, input: FightInput, aim: FightAim) {
        self.edges[self.serial as usize % self.edges.len()] = Some((input, aim));
        self.serial = self.serial.wrapping_add(1);
    }

    fn since(self, handled: u32) -> impl Iterator<Item = (FightInput, FightAim)> {
        let count = self.serial.wrapping_sub(handled);
        // Losing a release must never leave the server chaining or charging.
        let overflow = count as usize > self.edges.len();
        let reset = [FightInput::BasicUp, FightInput::Cancel]
            .into_iter()
            .filter(move |_| overflow)
            .map(|edge| (edge, FightAim::default()));
        reset.chain(
            (0..if overflow { 0 } else { count }).filter_map(move |offset| {
                self.edges[handled.wrapping_add(offset) as usize % self.edges.len()]
            }),
        )
    }
}

/// Latest local input published by the window: held movement plus counted
/// discrete presses. Each counter (`jumps`, `rolls`, `selections`, `swings`,
/// `releases`, `ability_uses`, `ability_releases`, `cancels`) makes the session send one command
/// when it advances, so coalesced watch updates can merge presses but never
/// replay them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlayerInput {
    pub fight: FightEdges,
    /// Where the reticle points while the player fights (`outbox::keeps_aim`): sent with the
    /// movement, and what a held placement's predicted ring follows.
    pub aim: Option<FightAim>,
    pub forward: i8,
    pub strafe: i8,
    pub facing: u16,
    pub jumps: u32,
    /// Dodge-roll presses (#516).
    pub rolls: u32,
    /// The latest requested selection (`None` clears it).
    pub target: Option<EntityRef>,
    pub selections: u32,
    /// Weapon swings (#517); each goes toward the latest `facing`, aimed at `swing_aim`.
    pub swings: u32,
    /// The camera's aim for the latest swing (#1319): yaw units, positive up.
    pub swing_aim: i16,
    pub releases: u32,
    /// The latest requested ability ID.
    pub ability: u32,
    pub ability_uses: u32,
    /// The latest released ability ID and whether a retirement let it go (#485).
    pub ability_release: (u32, bool),
    pub ability_releases: u32,
    pub cancels: u32,
    /// Latest intentional NPC action, delivered once and retired on reconnect.
    pub interaction: Option<ZoneCommand>,
    pub interactions: u32,
    /// The class and sex wire values to choose. The session resends the
    /// choice under fresh sequences until a projection confirms a class, so
    /// a lost datagram cannot leave the character classless.
    pub class_choice: Option<(u8, u8)>,
    /// The held shield guard lane (#156); `None` once released. Held like
    /// movement: the session sends each change and resends it after a reconnect.
    pub guard: Option<mmorpg_core::StrikeHeight>,
    /// Held swim ascent (`1`), descent (`-1`) or neither (#274). Held like the guard: the
    /// session sends each change and resends a held one after a reconnect.
    pub rise: i8,
}

/// Latest received refusal, retained across coalesced GUI updates in one epoch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RefusalReceipt {
    pub tick: u64,
    pub acknowledged_sequence: u32,
    pub code: mmorpg_core::ErrorCode,
    pub target: Option<EntityRef>,
}

#[derive(Clone)]
pub enum AccountChoice {
    Play(mmorpg_protocol::account::RosterEntry),
    Create,
    Cancel,
}

#[derive(Clone)]
pub enum NetworkUpdate {
    AccountRoster {
        roster: Vec<mmorpg_protocol::account::RosterEntry>,
        class: mmorpg_core::ClassChoice,
        suggested: Option<mmorpg_core::CharacterId>,
        choose: tokio::sync::mpsc::Sender<AccountChoice>,
    },
    Joining(String),
    Waiting,
    Reconnecting,
    /// The character moves on to another zone (#145); its snapshots follow from there.
    Travelling(mmorpg_core::ZoneId),
    // Epoch accompanies every snapshot: watch coalescing may skip intermediate
    // status updates, but must never skip the presentation reset on resume.
    Snapshot {
        connection_epoch: u32,
        snapshot: Arc<ZoneSnapshot>,
        refusal: Option<RefusalReceipt>,
        own_body: Option<watch::Receiver<Option<PredictedBody>>>,
        presented_combat: mmorpg_client_model::solo_combat::PresentedCombatEvents,
    },
    /// Pre-entry connection failure: character selection retains a live retry consumer.
    Failed(String),
    /// The connected session ended; its consumer is gone. Close and reopen to rejoin.
    Ended(String),
}

/// Commands to send for one input observation, in the order of [`Outgoing::deliver`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Outgoing {
    fight: (FightEdges, u32),
    choose: Option<(u8, u8)>,
    /// The character's durable look (#1374), sent as the session's own edit.
    look: Option<mmorpg_core::Appearance>,
    select: Option<Option<EntityRef>>,
    swing: Option<(u16, i16)>,
    release: bool,
    cancel: bool,
    ability: Option<(u32, u16)>,
    ability_release: Option<(u32, bool)>,
    interaction: Option<ZoneCommand>,
    guard: Option<Option<mmorpg_core::StrikeHeight>>,
    movement: MovementCommands,
}

impl Outgoing {
    async fn deliver(self, session: &mut ClientSession) -> Result<(), SessionError> {
        if let Some((class, sex)) = self.choose {
            session.send_choose_class(class, sex).await?;
        }
        if let Some(look) = self.look {
            session
                .send_command(ZoneCommand::CustomizeAppearance(look))
                .await?;
        }
        if let Some(target) = self.select {
            session.send_select_target(target).await?;
        }
        if let Some((facing, aim)) = self.swing {
            session.send_swing(facing, aim).await?;
        }
        if self.release {
            session.send_command(ZoneCommand::ReleaseSpirit).await?;
        }
        if self.cancel {
            session.send_command(ZoneCommand::CancelCast).await?;
        }
        if let Some(lane) = self.guard {
            session.send_command(ZoneCommand::Guard { lane }).await?;
        }
        if let Some((ability, facing)) = self.ability {
            session.send_use_ability(ability, facing).await?;
        }
        if let Some((ability, retired)) = self.ability_release {
            session
                .send_command(ZoneCommand::ReleaseAbility { ability, retired })
                .await?;
        }
        for (input, aim) in self.fight.0.since(self.fight.1) {
            session
                .send_command(ZoneCommand::Fight { input, aim })
                .await?;
        }
        if let Some(command) = self.interaction {
            session.send_command(command).await?;
        }
        for command in self.movement.commands() {
            session.send_command(command).await?;
        }
        Ok(())
    }
}

/// Press counters already handled; a counter that moves on means one more
/// command, however many presses it merged. Jumps and rolls are the movement
/// outbox's.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Presses {
    fight: u32,
    selections: u32,
    swings: u32,
    releases: u32,
    ability_uses: u32,
    ability_releases: u32,
    cancels: u32,
    interactions: u32,
}

impl Presses {
    const fn of(input: PlayerInput) -> Self {
        Self {
            fight: input.fight.serial,
            selections: input.selections,
            swings: input.swings,
            releases: input.releases,
            ability_uses: input.ability_uses,
            ability_releases: input.ability_releases,
            cancels: input.cancels,
            interactions: input.interactions,
        }
    }
}

const fn movement_input(input: PlayerInput) -> MovementInput {
    MovementInput {
        forward: input.forward,
        strafe: input.strafe,
        facing: input.facing,
        aim: input.aim,
        jumps: input.jumps,
        rolls: input.rolls,
        rise: input.rise,
    }
}

/// Decides what to send and tracks what was last sent. Movement follows the
/// shared [`MovementOutbox`] (#543), driven by a heartbeat timer as well as
/// input changes; the other presses go out once each. It performs no I/O; a
/// failed delivery ends in [`Outbox::resume`] or ends the session.
struct Outbox {
    movement: MovementOutbox,
    /// The clock the movement outbox counts milliseconds on.
    origin: Instant,
    presses: Presses,
    /// A projection showed the character with a class.
    class_confirmed: bool,
    /// The latest projection showed the character dead.
    dead: bool,
    /// The guard lane last sent; `None` before any or after a resume.
    sent_guard: Option<Option<mmorpg_core::StrikeHeight>>,
    /// The chosen character's look to send once a class is confirmed (#1374), and how many
    /// more times the heartbeat may send it before a projection shows it.
    look: Option<mmorpg_core::Appearance>,
    look_sends: u8,
}

/// How often one connection sends the character's look before a projection shows it.
const LOOK_SENDS: u8 = 5;

impl Outbox {
    fn new(input: PlayerInput, now: Instant) -> Self {
        Self {
            movement: MovementOutbox::new(movement_input(input)),
            origin: now,
            presses: Presses::of(input),
            class_confirmed: false,
            dead: false,
            sent_guard: Some(None),
            look: None,
            look_sends: 0,
        }
    }

    /// Sends `look` as the session's own edit once a projection confirms a class, repeated by
    /// the heartbeat until a projection shows it, at most [`LOOK_SENDS`] times.
    fn set_look(&mut self, look: Option<mmorpg_core::Appearance>) {
        self.look = look.map(mmorpg_core::Appearance::cosmetic);
        self.look_sends = LOOK_SENDS;
    }

    fn pending_look(&mut self) -> Option<mmorpg_core::Appearance> {
        let look = self
            .look
            .filter(|_| self.class_confirmed && self.look_sends > 0)?;
        self.look_sends -= 1;
        Some(look)
    }

    fn ms(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.origin).as_secs_f64() * 1_000.0
    }

    /// Reads a received projection: once it shows a class, the choice is
    /// never sent again, also after a reconnect (the zone keeps it).
    fn observe(&mut self, snapshot: &ZoneSnapshot) {
        self.class_confirmed |= snapshot.viewer.class.is_some();
        self.dead = snapshot.viewer.dead;
        // The face detail travels in its own sheet; the public view shows the edit arrived.
        if let Some(look) = self.look
            && let Ok(at) = snapshot
                .looks
                .binary_search_by_key(&snapshot.viewer_id, |look| look.player)
        {
            let projected = snapshot.looks[at].look;
            let sent = mmorpg_core::AppearanceView {
                detail: projected.detail,
                ..look.view()
            };
            if projected == sent {
                self.look_sends = 0;
            }
        }
    }

    /// The guard lane to send when it differs from the last one sent.
    /// After a resume only a held lane is resent; a released guard was already lowered.
    fn guard(&mut self, input: PlayerInput) -> Option<Option<mmorpg_core::StrikeHeight>> {
        let Some(sent) = self.sent_guard else {
            self.sent_guard = Some(input.guard);
            return input.guard.map(Some);
        };
        (sent != input.guard).then(|| {
            self.sent_guard = Some(input.guard);
            input.guard
        })
    }

    /// Commands for a newly observed input: one command per advanced press
    /// counter, however many presses it merged, then the movement commands.
    fn changes(&mut self, input: PlayerInput, now: Instant) -> Outgoing {
        let handled = self.presses;
        let pressed = Presses::of(input);
        self.presses = pressed;
        // A swing or ability fires where the character faces (#517): it sends the facing now.
        let aimed =
            pressed.swings != handled.swings || pressed.ability_uses != handled.ability_uses;
        let movement = self
            .movement
            .update(movement_input(input), self.ms(now), self.dead, aimed);
        Outgoing {
            fight: (input.fight, handled.fight),
            // The heartbeat alone retries the class choice and sends the look.
            choose: None,
            look: None,
            select: (pressed.selections != handled.selections).then_some(input.target),
            swing: (pressed.swings != handled.swings).then_some((input.facing, input.swing_aim)),
            release: pressed.releases != handled.releases,
            cancel: pressed.cancels != handled.cancels,
            ability: (pressed.ability_uses != handled.ability_uses)
                .then_some((input.ability, input.facing)),
            ability_release: (pressed.ability_releases != handled.ability_releases)
                .then_some(input.ability_release),
            interaction: (pressed.interactions != handled.interactions)
                .then_some(input.interaction)
                .flatten(),
            guard: self.guard(input),
            movement,
        }
    }

    /// Periodic resend of the current intent and of an unconfirmed class
    /// choice; pending presses are left to [`Outbox::changes`], so none is
    /// ever sent twice.
    fn heartbeat(&mut self, input: PlayerInput, now: Instant) -> Outgoing {
        Outgoing {
            choose: input.class_choice.filter(|_| !self.class_confirmed),
            look: self.pending_look(),
            guard: self.guard(input),
            movement: self
                .movement
                .heartbeat(movement_input(input), self.ms(now), self.dead),
            ..Outgoing::default()
        }
    }

    /// After resume only current input counts; presses during the outage are dropped.
    fn resume(&mut self, input: PlayerInput) {
        self.presses = Presses::of(input);
        self.movement.resume(movement_input(input));
        // The next heartbeat re-raises a held guard on the resumed connection.
        self.sent_guard = None;
    }
}

/// A roster choice, separate from high-frequency held input.
#[derive(Clone, Debug)]
pub struct CharacterSelection {
    pub invitation: Option<mmorpg_game_server::invitation::JoinInvite>,
    /// Connect to the explicitly started game-owned local world.
    pub host_local: bool,
    /// The character's roster name, announced for party frames and `/invite`.
    pub name: Option<String>,
    pub local_id: String,
    pub class: mmorpg_core::ClassChoice,
    pub global_id: Option<mmorpg_core::CharacterId>,
    /// The character's durable look (#1374), sent as the session's own edit on entry.
    pub look: Option<mmorpg_core::Appearance>,
}

/// The interactive picker holds no connection or character lease while waiting. The fresh
/// connection must authenticate and claim the selected server record before it can play.
pub async fn pick_account_character(
    session: &mut ClientSession,
    selected: &CharacterSelection,
    updates: &watch::Sender<NetworkUpdate>,
) -> Result<(), ClientError> {
    let credential = session.account_token().await?;
    let roster = session.authenticate_with(&credential).await?;
    session.disconnect().await;
    let directory = crate::roster::config_dir().ok_or("No character configuration directory")?;
    let suggested =
        crate::account_characters::chosen(&directory, &selected.local_id, selected.class, &roster)?;
    let (choose, mut reply) = tokio::sync::mpsc::channel(1);
    updates.send_replace(NetworkUpdate::AccountRoster {
        roster,
        class: selected.class,
        suggested,
        choose,
    });
    let choice = reply
        .recv()
        .await
        .ok_or("Account character selection closed")?;
    let existing = match choice {
        AccountChoice::Play(entry) => Some(entry),
        AccountChoice::Create => None,
        AccountChoice::Cancel => return Err("Account character selection cancelled.".into()),
    };
    updates.send_replace(NetworkUpdate::Joining(
        "Opening the account character…".into(),
    ));
    session
        .reopen_account(existing.as_ref().map(|entry| &entry.character_id))
        .await?;
    if session.account_token().await? != credential {
        return Err(
            "The account credential changed during selection. Open the roster again.".into(),
        );
    }
    session.authenticate_with(&credential).await?;
    let (id, class) = match existing {
        Some(entry) => (entry.character_id, entry.class),
        None => (
            session.create_account_character(selected.class).await?,
            selected.class,
        ),
    };
    session.claim_character(&id, class).await?;
    crate::account_characters::remember(&directory, &selected.local_id, &id)?;
    Ok(())
}

pub async fn run_session_with_detail(
    mut session: ClientSession,
    input: watch::Receiver<PlayerInput>,
    mut characters: watch::Receiver<Option<CharacterSelection>>,
    party: PartyLink,
    updates: &watch::Sender<NetworkUpdate>,
    mut shutdown: oneshot::Receiver<()>,
    detail: crate::shared_assets::Updates,
) -> Result<(), ClientError> {
    let enabled = tokio::select! {
        _ = &mut shutdown => return Ok(()),
        enabled = session.character_service_enabled() => enabled?,
    };
    if !enabled || session.has_durable_character() {
        return run_connected_session(session, input, characters, party, updates, shutdown, detail)
            .await;
    }
    let selected = loop {
        if let Some(selected) = characters.borrow_and_update().clone() {
            break selected;
        }
        tokio::select! {
            _ = &mut shutdown => { session.release_character().await?; return Ok(()); },
            changed = characters.changed() => { changed.map_err(|_| "character selection closed")?; }
        }
    };
    let account = tokio::select! {
        _ = &mut shutdown => { return Ok(()); },
        account = session.account_service() => account?,
    };
    let id = match selected.global_id {
        Some(id) => id,
        // An account world (#1354): the slot's character from the account's roster.
        None if account => {
            session
                .account_character(&selected.local_id, selected.class)
                .await?
        }
        None => {
            let directory =
                crate::roster::config_dir().ok_or("no character configuration directory")?;
            tokio::task::spawn_blocking(move || {
                crate::online_identity::for_character(&directory, &selected.local_id)
            })
            .await??
        }
    };
    updates.send_replace(NetworkUpdate::Joining(
        "Restoring the saved character…".into(),
    ));
    tokio::select! {
        _ = &mut shutdown => { session.release_character().await?; return Ok(()); },
        claimed = session.claim_character(&id, selected.class) => { claimed?; }
    }
    run_connected_session(session, input, characters, party, updates, shutdown, detail).await
}

/// Runs a session with no character selection or party link (tests and tools).
pub async fn run_session(
    session: ClientSession,
    input: watch::Receiver<PlayerInput>,
    updates: &watch::Sender<NetworkUpdate>,
    shutdown: oneshot::Receiver<()>,
) -> Result<(), ClientError> {
    let (_characters, characters) = watch::channel(None);
    let (_party, party) = party_link();
    run_connected_session(
        session,
        input,
        characters,
        party,
        updates,
        shutdown,
        crate::shared_assets::Updates::default(),
    )
    .await
}

async fn run_connected_session(
    mut session: ClientSession,
    mut input: watch::Receiver<PlayerInput>,
    mut characters: watch::Receiver<Option<CharacterSelection>>,
    mut party: PartyLink,
    updates: &watch::Sender<NetworkUpdate>,
    mut shutdown: oneshot::Receiver<()>,
    detail: crate::shared_assets::Updates,
) -> Result<(), ClientError> {
    let mut loading = crate::shared_assets::Load::idle();
    let mut detail_started = false;
    let mut detail_pending = false;
    let mut detail_snapshots = 0;
    let mut detail_moved = false;
    let mut detail_origin = None;
    let mut own_position = None;
    let mut character_name = characters
        .borrow_and_update()
        .as_ref()
        .and_then(|selection| selection.name.clone());
    // Announced once to each connection's party service, whatever it answers (#1957); a follow
    // or reconnect announces anew.
    let mut announced = false;
    let mut party_exchange = PartyExchange(None);
    let mut characters_open = true;
    let mut heartbeat = tokio::time::interval(RESEND_INTERVAL);
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut prediction_clock =
        tokio::time::interval(Duration::from_secs(1) / u32::from(mmorpg_core::TICK_HZ));
    prediction_clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut outbox = Outbox::new(*input.borrow_and_update(), Instant::now());
    outbox.class_confirmed = session.has_durable_character();
    outbox.set_look(
        characters
            .borrow()
            .as_ref()
            .filter(|_| session.accepts_slot_look())
            .and_then(|selection| selection.look),
    );
    let mut last_snapshot = Instant::now();
    let mut last_tick = None;
    loop {
        if !announced
            && party_exchange.is_idle()
            && let Some(name) = character_name
                .as_deref()
                .and_then(mmorpg_client_model::party::announced_name)
        {
            announced = true;
            let hello = session.party_hello(&name);
            // Without a party service, parties are simply unavailable.
            party_exchange.start(async move { drop(hello.await) });
        }
        let failure = tokio::select! {
            biased;
            _ = &mut shutdown => { session.release_character().await?; return Ok(()); },
            changed = characters.changed(), if characters_open => {
                if changed.is_ok() {
                    character_name = characters
                        .borrow_and_update()
                        .as_ref()
                        .and_then(|selection| selection.name.clone());
                    announced = false;
                    let look = characters.borrow().as_ref()
                        .filter(|_| session.accepts_slot_look()).and_then(|selection| selection.look);
                    outbox.set_look(look);
                } else {
                    characters_open = false;
                }
                None
            },
            _ = detail.wait_until_presented(), if !detail_started => {
                if std::env::var_os("MMORPG_SMOKE_FRAME").is_some()
                    && let Some(metrics) = session.connectivity_metrics().await
                {
                    println!("{}", serde_json::json!({"event":"native_connection", "metrics":metrics}));
                }
                loading = crate::shared_assets::Load::start(&session).await;
                detail_started = true;
                detail_pending = true;
                detail_snapshots = 0;
                detail_moved = false;
                detail_origin = own_position;
                None
            },
            result = loading.finished() => {
                detail_pending = false;
                detail.publish(result.map(|(bundle, mut receipt)| {
                    receipt.snapshots_while_loading = detail_snapshots;
                    receipt.moved_while_loading = detail_moved;
                    (bundle, receipt)
                }));
                None
            },
            () = party_exchange.finished() => None,
            Some(request) = party.requests.recv(), if party_exchange.is_idle() => {
                let answer = session.party_request(&request);
                let notes = party.notes.clone();
                party_exchange.start(async move {
                    let note = match answer.await {
                        Ok(Ok(())) => return,
                        Ok(Err(refusal)) => refusal.message().to_owned(),
                        Err(error) => format!("Party request failed: {error}"),
                    };
                    let _ = notes.send(note);
                });
                None
            },
            _ = heartbeat.tick() => {
                if last_snapshot.elapsed() > Duration::from_secs(5) {
                    Some(SessionError::SnapshotTimeout)
                } else {
                    // Periodic resend corrects a lost datagram, including a key
                    // release. Peek without marking the value seen, so a pending
                    // jump still reaches the change branch.
                    let current = *input.borrow();
                    outbox.heartbeat(current, Instant::now()).deliver(&mut session).await.err()
                }
            },
            changed = input.changed() => match changed {
                Ok(()) => {
                    let current = *input.borrow_and_update();
                    outbox.changes(current, Instant::now()).deliver(&mut session).await.err()
                }
                // The owning window has closed; it also requests shutdown.
                Err(_) => { session.release_character().await?; return Ok(()); },
            },
            _ = prediction_clock.tick() => {
                session.step_prediction(input.borrow().aim)?;
                None
            },
            snapshot = session.receive_snapshot() => match snapshot {
                Ok(snapshot) => {
                    if last_tick.is_none_or(|tick| snapshot.tick > tick) {
                        let position = snapshot.entities.iter()
                            .find(|entity| entity.kind == mmorpg_core::EntityKind::Player && entity.id == snapshot.viewer_id)
                            .map(|entity| entity.position);
                        if detail_pending {
                            detail_snapshots += 1;
                            detail_moved |= detail_origin.zip(position).is_some_and(|(first, next)| first != next);
                        }
                        own_position = position;
                        outbox.observe(&snapshot);
                        last_tick = Some(snapshot.tick);
                        last_snapshot = Instant::now();
                        publish(updates, &mut session, snapshot)?;
                    }
                    None
                }
                Err(error) => Some(error),
            },
        };
        if let Some(SessionError::Redirected(notice)) = &failure {
            session.reset_prediction();
            updates.send_replace(NetworkUpdate::Travelling(notice.destination));
            tokio::select! {
                biased;
                _ = &mut shutdown => { session.release_character().await?; return Ok(()); },
                followed = session.follow(notice) => followed?,
            }
            loading = crate::shared_assets::Load::idle();
            detail_started = false;
            detail_pending = false;
            // Another zone counts its own ticks; only current input carries over.
            announced = false;
            party_exchange = PartyExchange(None);
            last_tick = None;
            last_snapshot = Instant::now();
            outbox.resume(*input.borrow_and_update());
            heartbeat.reset();
        } else if let Some(error) = failure {
            let recoverable = tokio::select! {
                biased;
                _ = &mut shutdown => { session.release_character().await?; return Ok(()); },
                recoverable = session.can_reconnect(&error) => recoverable,
            };
            if !recoverable {
                return Err(error.into());
            }
            updates.send_replace(NetworkUpdate::Reconnecting);
            session.reset_prediction();
            let resumed = tokio::select! {
                biased;
                _ = &mut shutdown => { session.release_character().await?; return Ok(()); },
                snapshot = session.reconnect() => snapshot,
            };
            let snapshot = match resumed {
                Ok(snapshot) => Some(snapshot),
                // A routed session whose host is gone resolves its character's route anew
                // and claims it there (#1356).
                Err(_) if session.is_routed() => {
                    tokio::select! {
                        biased;
                        _ = &mut shutdown => return Ok(()),
                        rejoined = session.rejoin() => rejoined?,
                    }
                    None
                }
                Err(error) => return Err(error),
            };
            loading = crate::shared_assets::Load::idle();
            detail_started = false;
            detail_pending = false;
            announced = false;
            party_exchange = PartyExchange(None);
            last_tick = snapshot.as_ref().map(|snapshot| snapshot.tick);
            last_snapshot = Instant::now();
            if let Some(snapshot) = snapshot {
                outbox.observe(&snapshot);
                publish(updates, &mut session, snapshot)?;
            }
            // Read only the current input after recovery; no buffered commands.
            outbox.resume(*input.borrow_and_update());
            heartbeat.reset();
        }
    }
}

fn publish(
    updates: &watch::Sender<NetworkUpdate>,
    session: &mut ClientSession,
    snapshot: ZoneSnapshot,
) -> Result<(), mmorpg_core::ZoneError> {
    let connection_epoch = session.connection_epoch();
    let prediction = session.reconcile_prediction(&snapshot)?;
    let refusal = snapshot
        .events
        .iter()
        .rev()
        .find_map(|event| {
            if let mmorpg_core::ZoneEvent::Error { code, target } = event {
                Some(RefusalReceipt {
                    tick: snapshot.tick,
                    acknowledged_sequence: snapshot.acknowledged_sequence,
                    code: *code,
                    target: *target,
                })
            } else {
                None
            }
        })
        .or_else(|| match &*updates.borrow() {
            NetworkUpdate::Snapshot {
                connection_epoch: previous,
                refusal,
                ..
            } if *previous == connection_epoch => *refusal,
            _ => None,
        });
    updates.send_replace(NetworkUpdate::Snapshot {
        connection_epoch,
        snapshot: Arc::new(snapshot),
        refusal,
        own_body: prediction.body,
        presented_combat: prediction.presented,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_client_model::outbox::FACING_INTERVAL_MS;

    const TICK: Duration = Duration::from_nanos((FACING_INTERVAL_MS * 1e6) as u64);

    fn only_move(forward: i8, strafe: i8, facing: u16) -> Outgoing {
        Outgoing {
            movement: MovementCommands {
                movement: Some((forward, strafe, facing)),
                ..MovementCommands::default()
            },
            ..Outgoing::default()
        }
    }

    #[test]
    fn merged_fight_edges_are_delivered_in_order_once_and_retired_on_resume() {
        let now = Instant::now();
        let mut input = PlayerInput::default();
        let mut outbox = sent(input, now);
        let aim = FightAim {
            yaw: 123,
            pitch: -456,
        };
        input.fight.push(FightInput::Hold, FightAim::default());
        input.fight.push(FightInput::Release, aim);
        let (edges, handled) = outbox.changes(input, now).fight;
        assert_eq!(
            edges.since(handled).collect::<Vec<_>>(),
            [
                (FightInput::Hold, FightAim::default()),
                (FightInput::Release, aim)
            ]
        );
        let (edges, handled) = outbox.changes(input, now).fight;
        assert_eq!(edges.since(handled).count(), 0);
        input.fight.push(FightInput::Basic, aim);
        outbox.resume(input);
        let (edges, handled) = outbox.changes(input, now).fight;
        assert_eq!(edges.since(handled).count(), 0);
    }

    /// The button stays down while the window publishes where the reticle is each frame (#2098):
    /// the session sends that aim beside the movement, at most once per tick, and the heartbeat
    /// repeats the last one.
    #[test]
    fn a_held_attack_keeps_the_aim_current_beside_the_movement() {
        let mut now = Instant::now();
        let mut input = PlayerInput::default();
        let mut outbox = sent(input, now);
        let aims = |outgoing: Outgoing| {
            outgoing
                .movement
                .commands()
                .filter_map(|command| match command {
                    ZoneCommand::Fight {
                        input: FightInput::Aim,
                        aim,
                    } => Some(aim.yaw),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let at = |yaw| FightAim { yaw, pitch: -100 };
        input.fight.push(FightInput::Basic, at(0));
        for frame in 1..=6 {
            now += TICK / 2 + Duration::from_micros(10);
            input.aim = Some(at(frame * 100));
            let expected = if frame % 2 == 1 {
                vec![frame * 100]
            } else {
                vec![]
            };
            assert_eq!(aims(outbox.changes(input, now)), expected, "frame {frame}");
        }
        assert_eq!(aims(outbox.heartbeat(input, now)), [600]);
        // The fight is over: the movement goes on alone.
        input.aim = None;
        assert_eq!(aims(outbox.heartbeat(input, now + TICK)), [0_u16; 0]);
    }

    /// An outbox that has already sent `input` at `now`.
    fn sent(input: PlayerInput, now: Instant) -> Outbox {
        let mut outbox = Outbox::new(input, now);
        assert_eq!(
            outbox.changes(input, now),
            only_move(input.forward, input.strafe, input.facing),
            "the first observation sends the current intent without a jump"
        );
        outbox
    }

    fn snapshot() -> ZoneSnapshot {
        ZoneSnapshot {
            content_revision: 6,
            acknowledged_sequence: 1,
            viewer_id: 1,
            zone_id: mmorpg_core::ZoneId::new(1),
            tick: 1,
            inventory_revision: 1,
            ..ZoneSnapshot::default()
        }
    }

    #[test]
    fn a_swing_or_ability_sends_a_changed_facing_at_once() {
        let now = Instant::now();
        let mut outbox = sent(PlayerInput::default(), now);
        let turned = PlayerInput {
            facing: 900,
            ..PlayerInput::default()
        };
        assert_eq!(outbox.changes(turned, now), Outgoing::default());
        let swung = PlayerInput {
            swings: 1,
            ..turned
        };
        assert_eq!(
            outbox.changes(swung, now),
            Outgoing {
                swing: Some((900, 0)),
                ..only_move(0, 0, 900)
            }
        );
    }

    #[test]
    fn the_dead_hold_still_and_their_jumps_are_dropped() {
        let now = Instant::now();
        let running = PlayerInput {
            forward: 1,
            ..PlayerInput::default()
        };
        let mut outbox = sent(running, now);
        let mut dead = snapshot();
        dead.viewer.dead = true;
        outbox.observe(&dead);
        let pressed = PlayerInput {
            jumps: 1,
            rolls: 1,
            ..running
        };
        assert_eq!(outbox.changes(pressed, now), only_move(0, 0, 0));
        assert_eq!(outbox.heartbeat(pressed, now + TICK), only_move(0, 0, 0));
        outbox.observe(&snapshot());
        assert_eq!(outbox.changes(pressed, now + TICK), only_move(1, 0, 0));
    }

    #[test]
    fn the_class_choice_repeats_with_every_heartbeat_until_a_projection_confirms_it() {
        use mmorpg_core::{ClassChoice, PlayerClass, Sex};
        let now = Instant::now();
        let input = PlayerInput {
            class_choice: Some((2, 0)),
            ..PlayerInput::default()
        };
        let mut outbox = Outbox::new(input, now);
        let expected = Outgoing {
            choose: Some((2, 0)),
            ..only_move(0, 0, 0)
        };
        // A lost datagram is retried: each heartbeat sends it again, and
        // input changes never carry it.
        assert_eq!(outbox.heartbeat(input, now), expected);
        assert_eq!(outbox.heartbeat(input, now + TICK), expected);
        assert_eq!(
            outbox
                .changes(PlayerInput { jumps: 1, ..input }, now)
                .choose,
            None
        );
        let mut snapshot = snapshot();
        outbox.observe(&snapshot);
        assert_eq!(
            outbox.heartbeat(input, now + 2 * TICK),
            expected,
            "still classless"
        );
        snapshot.viewer.class = Some(ClassChoice {
            class: PlayerClass::Arcanist,
            sex: Sex::Female,
        });
        outbox.observe(&snapshot);
        assert_eq!(outbox.heartbeat(input, now + 3 * TICK), only_move(0, 0, 0));
        // A reconnect keeps the confirmation: the zone keeps the class.
        outbox.resume(input);
        assert_eq!(outbox.heartbeat(input, now + 4 * TICK), only_move(0, 0, 0));
    }

    #[test]
    fn ability_uses_and_cast_cancels_are_sent_once_per_press() {
        let now = Instant::now();
        let mut outbox = sent(PlayerInput::default(), now);
        let input = PlayerInput {
            ability: 9,
            ability_uses: 3,
            cancels: 1,
            ..PlayerInput::default()
        };
        assert_eq!(
            outbox.changes(input, now),
            Outgoing {
                cancel: true,
                ability: Some((9, 0)),
                ..Outgoing::default()
            },
            "merged presses send the latest ability once"
        );
        assert_eq!(outbox.changes(input, now), Outgoing::default());
        assert_eq!(outbox.heartbeat(input, now + TICK), only_move(0, 0, 0));
    }

    #[test]
    fn an_ability_release_follows_its_use_once_per_release() {
        let now = Instant::now();
        let mut outbox = sent(PlayerInput::default(), now);
        let tapped = PlayerInput {
            ability: 9,
            ability_uses: 1,
            ability_release: (9, false),
            ability_releases: 1,
            ..PlayerInput::default()
        };
        assert_eq!(
            outbox.changes(tapped, now),
            Outgoing {
                ability: Some((9, 0)),
                ability_release: Some((9, false)),
                ..Outgoing::default()
            },
            "a press and release in one observation send the use, then the release"
        );
        assert_eq!(outbox.changes(tapped, now), Outgoing::default());
        assert_eq!(outbox.heartbeat(tapped, now + TICK), only_move(0, 0, 0));
        let retired = PlayerInput {
            ability_release: (9, true),
            ability_releases: 2,
            ..tapped
        };
        assert_eq!(
            outbox.changes(retired, now).ability_release,
            Some((9, true))
        );
    }

    #[test]
    fn a_held_guard_lane_is_sent_on_change_and_again_after_a_resume() {
        use mmorpg_core::StrikeHeight;
        let now = Instant::now();
        let mut outbox = sent(PlayerInput::default(), now);
        let high = PlayerInput {
            guard: Some(StrikeHeight::High),
            ..PlayerInput::default()
        };
        assert_eq!(
            outbox.changes(high, now),
            Outgoing {
                guard: Some(Some(StrikeHeight::High)),
                ..Outgoing::default()
            }
        );
        assert_eq!(outbox.changes(high, now), Outgoing::default());
        assert_eq!(outbox.heartbeat(high, now + TICK), only_move(0, 0, 0));
        // A reconnect re-raises the held lane with the next heartbeat.
        outbox.resume(high);
        assert_eq!(
            outbox.heartbeat(high, now + 2 * TICK).guard,
            Some(Some(StrikeHeight::High))
        );
        // Releasing lowers it once.
        let released = PlayerInput::default();
        assert_eq!(outbox.changes(released, now + 3 * TICK).guard, Some(None));
        assert_eq!(outbox.changes(released, now + 3 * TICK).guard, None);
    }

    #[test]
    fn selections_swings_and_releases_are_sent_once_per_press_in_order() {
        use mmorpg_core::CreatureId;
        let now = Instant::now();
        let mut outbox = sent(PlayerInput::default(), now);
        let wolf = Some(EntityRef::Creature(CreatureId::new(108)));
        let input = PlayerInput {
            target: wolf,
            selections: 2,
            swings: 1,
            ..PlayerInput::default()
        };
        assert_eq!(
            outbox.changes(input, now),
            Outgoing {
                select: Some(wolf),
                swing: Some((0, 0)),
                ..Outgoing::default()
            },
            "merged selections send the latest target once, then the swing"
        );
        assert_eq!(outbox.changes(input, now), Outgoing::default());
        assert_eq!(
            outbox.heartbeat(input, now + TICK),
            only_move(0, 0, 0),
            "the heartbeat never repeats a press"
        );
        let released = PlayerInput {
            releases: 1,
            ..input
        };
        assert_eq!(
            outbox.changes(released, now),
            Outgoing {
                release: true,
                ..Outgoing::default()
            }
        );
        let outage = PlayerInput {
            selections: 9,
            swings: 9,
            releases: 9,
            jumps: 9,
            ..released
        };
        outbox.resume(outage);
        assert_eq!(
            outbox.changes(outage, now),
            only_move(0, 0, 0),
            "presses during an outage are dropped on resume"
        );
    }
}

#[cfg(test)]
#[path = "../tests/support/session_receipt_acceptance.rs"]
mod session_receipt_acceptance;
