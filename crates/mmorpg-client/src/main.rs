#![forbid(unsafe_code)]

mod desktop;

use mmorpg_client::{
    ClientError,
    camera::OrbitCamera,
    graphics::render_offscreen_frame,
    network::{ClientSession, RouteDirectory},
    presentation::Presentation,
    session::{
        CharacterSelection, NetworkUpdate, PlayerInput, party_link, run_session_with_detail,
    },
    world::WorldScene,
};
use mmorpg_core::{PlayerClass, Sex, ZoneId};
use mmorpg_greyhaven::{content_for_zone, terrain_zone::TerrainZone};
use mmorpg_scenery::scenery_for_zone;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{oneshot, watch};

struct Options {
    url: String,
    certificate: Option<PathBuf>,
    /// The route service (`--directory`, #1356): the character's zone host comes from it.
    directory: Option<String>,
    join_invite: Option<mmorpg_game_server::invitation::JoinInvite>,
    zone_id: ZoneId,
    smoke: bool,
    /// The headless Seam Test journey (#145) instead of a window.
    autopilot: bool,
    frames: Option<u32>,
    /// Without `--class`, the window offers character selection.
    class: Option<PlayerClass>,
    sex: Sex,
    character_id: Option<mmorpg_core::CharacterId>,
}

impl Options {
    fn parse(args: impl IntoIterator<Item = String>) -> Result<Option<Self>, ClientError> {
        let (mut url, mut zone, mut start) = (None, None, None);
        let mut options = Self {
            url: String::new(),
            certificate: None,
            directory: None,
            join_invite: None,
            zone_id: ZoneId::new(1),
            smoke: false,
            autopilot: false,
            frames: None,
            class: None,
            sex: Sex::Male,
            character_id: None,
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--help" | "-h" => return Ok(None),
                "--url" => url = Some(args.next().ok_or("--url needs a value")?),
                "--directory" => {
                    options.directory = Some(
                        args.next()
                            .ok_or("--directory needs the route service URL")?,
                    );
                }
                "--join-invite" => {
                    options.join_invite = Some(mmorpg_game_server::invitation::JoinInvite::parse(
                        &args
                            .next()
                            .ok_or("--join-invite needs a moenarch.com invitation URL")?,
                    )?);
                }
                "--certificate" => {
                    options.certificate =
                        Some(args.next().ok_or("--certificate needs a PEM path")?.into())
                }
                "--zone" => {
                    zone = Some(ZoneId::new(
                        args.next().ok_or("--zone needs an ID")?.parse()?,
                    ));
                }
                "--start" => {
                    let names = TerrainZone::ALL.map(TerrainZone::directory).join(" or ");
                    start = Some(
                        args.next()
                            .as_deref()
                            .and_then(TerrainZone::named)
                            .ok_or_else(|| format!("--start must be {names}"))?,
                    );
                }
                "--smoke" => options.smoke = true,
                "--autopilot" => options.autopilot = true,
                "--class" => {
                    let name = args.next().ok_or(
                        "--class needs warden, ranger, arcanist, necromancer, rogue, cleric or druid",
                    )?;
                    options.class = Some(
                        PlayerClass::from_name(&name)
                            .ok_or(
                                "--class must be warden, ranger, arcanist, necromancer, rogue, cleric or druid",
                            )?,
                    );
                }
                "--character-id" => {
                    options.character_id = Some(mmorpg_core::CharacterId::new(
                        args.next().ok_or("--character-id needs an ID")?,
                    )?);
                }
                "--sex" => {
                    options.sex = match args.next().as_deref() {
                        Some("female") => Sex::Female,
                        Some("male") => Sex::Male,
                        _ => return Err("--sex must be female or male".into()),
                    };
                }
                "--frames" => {
                    let count = args.next().ok_or("--frames needs a count")?.parse()?;
                    if count == 0 {
                        return Err("--frames must be positive".into());
                    }
                    options.frames = Some(count);
                }
                _ => return Err(format!("unknown option {arg}").into()),
            }
        }
        if start.is_some() && (zone.is_some() || options.directory.is_some()) {
            return Err(
                "--start names the zone; do not combine it with --zone or --directory".into(),
            );
        }
        options.zone_id = zone
            .or(start.map(TerrainZone::id))
            .unwrap_or(options.zone_id);
        let start = start.unwrap_or_default().id().get();
        options.url =
            url.unwrap_or_else(|| format!("https://127.0.0.1:4433/game/matches/zone-{start}"));
        if !options.url.starts_with("https://") {
            return Err("WebTransport requires an https URL".into());
        }
        if options.character_id.is_some() && options.class.is_none() {
            return Err("--character-id requires --class".into());
        }
        if options.autopilot && (options.smoke || options.character_id.is_none()) {
            return Err("--autopilot needs --class and --character-id, without --smoke".into());
        }
        if options.directory.is_some() && options.join_invite.is_some() {
            return Err("An invitation world is joined through its link; do not combine --join-invite with --directory.".into());
        }
        if options
            .directory
            .as_deref()
            .is_some_and(|directory| !directory.starts_with("https://"))
        {
            return Err("--directory requires an https URL".into());
        }
        if options.join_invite.is_some() && (options.zone_id != ZoneId::new(1) || options.autopilot)
        {
            return Err("Native invitations join Greyhaven zone 1; do not combine --join-invite with another zone or handoff autopilot.".into());
        }
        Ok(Some(options))
    }
}

fn main() -> Result<(), ClientError> {
    // The client draws, and Host World hosts, Greyhaven's game (#1633).
    mmorpg_greyhaven::install();
    let Some(mut options) = Options::parse(std::env::args().skip(1))? else {
        println!(
            "mmorpg-client [--url https://host:4433/game/matches/zone-1] [--start greyhaven|isendale | --zone 1 | --directory https://routes:8443] [--certificate cert.pem] [--join-invite https://moenarch.com/native.html?... ] [--class warden|ranger|arcanist] [--sex female|male] [--character-id ID] [--smoke | --autopilot] [--frames N]\nW/S move, A/D strafe, Space jumps (hold to swim up), Shift dodge-rolls, X swims down; Tab targets the nearest creature, Q swings, hold G (a Warden's directed strike) or Z (shield guard) and move the mouse to aim, 1-8 use the class abilities, Y/U/I/O order a Necromancer's skeletons to attack the target, defend here, follow or retreat, R releases a dead spirit; left click selects, right click cancels a held strike, guard or cast, wheel zooms. E talks to a selected NPC or uses a door in reach, Enter chats, B bags, C character, L quests, M the world map. Escape closes panels, otherwise opens the game menu. --smoke connects, chooses the class and verifies an offscreen GPU frame. --start names the zone Host World hosts, in a save of its own (greyhaven without it). --autopilot claims the character in a Seam Test zone (901/902) on trusted-LAN handoff hosts, walks it through the seam and teleports it back by waystone, following each redirect, without a window.\nWithout --certificate, system certificate trust is used. Without --class the window offers character selection (smoke uses a male Warden)."
        );
        return Ok(());
    };
    let runtime = Arc::new(tokio::runtime::Runtime::new()?);
    // A routed client (#1356) starts where the route service publishes its character (or
    // the world's starting zone), not at a configured URL.
    let directory = options
        .directory
        .as_deref()
        .map(|url| RouteDirectory::new(url, options.certificate.as_deref()))
        .transpose()?;
    if let Some(directory) = &directory {
        let route = runtime
            .block_on(directory.resolve(options.character_id.as_ref(), Duration::from_secs(20)))?;
        options.url = route.url;
        options.zone_id = ZoneId::new(route.zone);
    }
    // The content names and sizes the zone's units; its scenery derives from the same
    // revision the host runs. A redirect to another zone (#145) swaps both for that zone's.
    let content = content_for_zone(options.zone_id);
    let class_choice = (
        options.class.unwrap_or(PlayerClass::Warden).code(),
        options.sex.code(),
    );
    let selected = (options.class.is_some() || options.smoke).then(|| CharacterSelection {
        invitation: options.join_invite.clone(),
        host_local: false,
        name: None,
        local_id: format!("cli-{}-{}", class_choice.0, class_choice.1),
        class: mmorpg_core::ClassChoice {
            class: options.class.unwrap_or(PlayerClass::Warden),
            sex: options.sex,
        },
        global_id: options.character_id.clone(),
        look: None,
    });
    // Without a chosen character the window opens on the selection stage: nothing of the
    // zone is built or connected until Enter World, when the session task connects.
    let staged = selected.is_none() && !options.autopilot;
    let mut started = None;
    if !staged {
        let scenery = scenery_for_zone(options.zone_id);
        let world = WorldScene::new(&scenery);
        let mut session = match &options.join_invite {
            Some(invite) => runtime.block_on(ClientSession::connect_invite(
                invite,
                &selected
                    .as_ref()
                    .ok_or("Select a character before joining")?
                    .local_id,
                |message| eprintln!("{message}"),
            ))?,
            None => {
                let mut session = runtime.block_on(ClientSession::connect(
                    &options.url,
                    options.certificate.as_deref(),
                    options.zone_id,
                    scenery.content_revision,
                ))?;
                if let Some(directory) = &directory {
                    session.set_directory(directory.clone());
                }
                session
            }
        };
        let player_id = session.player_id();
        if options.autopilot {
            return runtime.block_on(async {
                let selected = selected.ok_or("missing autopilot character")?;
                let id = selected.global_id.ok_or("missing autopilot character ID")?;
                if !session.claim_character(&id, selected.class).await? {
                    return Err::<(), ClientError>("--autopilot needs a host with character storage".into());
                }
                let journey = mmorpg_client::autopilot::seam_test_journey(&mut session).await?;
                session.release_character().await?;
                println!(
                    "{{\"event\":\"client_autopilot_passed\",\"walked\":[{},{}],\"teleported\":[{},{}],\"arrivals\":{:?}}}",
                    journey.walked.0.get(),
                    journey.walked.1.get(),
                    journey.teleported.0.get(),
                    journey.teleported.1.get(),
                    journey.arrivals,
                );
                Ok(())
            });
        }
        if options.smoke {
            return runtime.block_on(async {
                // Choose the class until the zone confirms it (a datagram may be
                // lost), then render the resumed authoritative world.
                let selected = selected.ok_or("missing smoke character")?;
                let durable = if session.character_service_enabled().await? {
                    let id = match selected.global_id {
                        Some(id) => id,
                        None if session.account_service().await? => {
                            session.account_character(&selected.local_id, selected.class).await?
                        }
                        None => mmorpg_client::online_identity::for_character(
                            &mmorpg_client::roster::config_dir().ok_or("no character configuration directory")?,
                            &selected.local_id,
                        )?,
                    };
                    session.claim_character(&id, selected.class).await?
                } else { false };
                let mut chosen = None;
                for _ in 0..90 {
                    if !durable { session.send_choose_class(class_choice.0, class_choice.1).await?; }
                    chosen = session.receive_snapshot().await?.viewer.class;
                    if chosen.is_some() {
                        break;
                    }
                }
                let class = chosen.ok_or("the zone did not take the class choice")?.class;
                let mut snapshot = session.reconnect().await?;
                let connection_epoch = session.connection_epoch();
                let mut presentation = Presentation::new(player_id, scenery, content, Instant::now())?;
                let mut detail = None;
                let mut snapshots_while_loading = 0;
                if options.join_invite.is_some() {
                    let first = own_position(&snapshot)?;
                    let deadline = Instant::now() + Duration::from_secs(30);
                    session.send_move(1, 0, 0).await?;
                    let mut loading = mmorpg_client::shared_assets::Load::start(&session).await;
                    let mut resend = tokio::time::interval(Duration::from_millis(100));
                    while detail.is_none() || own_position(&snapshot)? == first {
                        if Instant::now() > deadline { return Err("Native asset journey did not finish with authoritative movement".into()); }
                        tokio::select! {
                            result = loading.finished(), if detail.is_none() => {
                                let (bundle, receipt) = result?;
                                presentation.install_shared_detail(&bundle)?;
                                detail = Some(receipt);
                            }
                            received = session.receive_snapshot() => {
                                snapshot = received?;
                                if detail.is_none() { snapshots_while_loading += 1; }
                            }
                            _ = resend.tick() => { session.send_move(1, 0, 0).await?; }
                        }
                    }
                    session.send_move(0, 0, 0).await?;
                } else if let Some(task) = mmorpg_client::shared_assets::load_for_session(&session).await {
                    match task.await? {
                        Ok((bundle, _)) => presentation.install_shared_detail(&bundle)?,
                        Err(error) => eprintln!("Optional detail: {error}"),
                    }
                }
                let tick = snapshot.tick;
                presentation.push(snapshot, Instant::now())?;
                let now = Instant::now();
                let view = match presentation.shared_detail_target(now) {
                    Some(target) => mmorpg_client::camera::CameraView {
                        eye: [target[0] + 1.8, target[1] + 1.1, target[2] + 2.8],
                        target,
                        field_of_view_degrees: 50.,
                    },
                    None => OrbitCamera::default().view(presentation.camera_target(now)),
                };
                let frame = presentation.frame(&world, now, view);
                let cat_draws = frame.draws.iter().filter(|draw| draw.id.starts_with(mmorpg_game_server::shared_assets::CAT)).count();
                // First GPU resource creation may be slow. Keep draining projections on the
                // independent native runtime so SCTP receive windows cannot starve logout/control.
                let handle = tokio::runtime::Handle::current();
                let mut rendering = tokio::task::spawn_blocking(move || handle.block_on(render_offscreen_frame(&frame, view)));
                let colors = loop {
                    tokio::select! {
                        rendered = &mut rendering => break rendered??,
                        received = session.receive_snapshot() => { received?; }
                    }
                };
                if let Some(receipt) = detail {
                    if cat_draws == 0 { return Err("Received cat was not consumed by the native renderer".into()); }
                    println!("{}", serde_json::json!({"event":"native_detail_rendered", "bytes_received":receipt.bytes_received, "cache_hits":receipt.cache_hits, "files_verified":receipt.files_verified, "manifest":receipt.manifest_identity, "snapshots_while_loading":snapshots_while_loading, "cat_draws":cat_draws, "rendered_colors":colors, "tick":tick}));
                }
                session.release_character().await?;
                println!("{{\"event\":\"client_smoke_passed\",\"player_id\":{player_id},\"class\":\"{}\",\"tick\":{tick},\"connection_epoch\":{connection_epoch},\"rendered_colors\":{colors}}}", class.name());
                Ok(())
            });
        }
        started = Some((session, (player_id, scenery, world)));
    }
    let (session, loaded) = started.unzip();
    // The session sends the class choice until a projection confirms it.
    let (input_sender, input_receiver) = watch::channel(PlayerInput {
        class_choice: options.class.map(|_| class_choice),
        ..PlayerInput::default()
    });
    let (character_sender, character_receiver) = watch::channel(selected);
    let (update_sender, update_receiver) = watch::channel(NetworkUpdate::Waiting);
    let (shutdown_sender, mut shutdown_receiver) = oneshot::channel();
    let (party_client, party) = party_link();
    let detail = mmorpg_client::shared_assets::Updates::default();
    let window_detail = detail.clone();
    let mut chosen = character_receiver.clone();
    let hosting = mmorpg_client::hosting::Hosting::for_zone(options.zone_id);
    let session_hosting = hosting.clone();
    let route = (
        options.url.clone(),
        options.certificate.clone(),
        options.zone_id,
        content.revision(),
    );
    let session_directory = directory.clone();
    let mut task = runtime.spawn(async move {
        let session = match session {
            Some(session) => session,
            None => loop {
                let selected = loop {
                    if let Some(selected) = chosen.borrow_and_update().clone() {
                        break selected;
                    }
                    tokio::select! {
                        _ = &mut shutdown_receiver => return,
                        changed = chosen.changed() => { if changed.is_err() { return; } }
                    }
                };
                update_sender.send_replace(NetworkUpdate::Waiting);
                let connecting = async {
                    if selected.host_local {
                        let world = session_hosting.ready().await?;
                        let mut connected = ClientSession::connect(
                            &world.url(),
                            Some(&world.certificate),
                            route.2,
                            route.3,
                        )
                        .await?;
                        connected.set_local_owner(world);
                        Ok(connected)
                    } else if let Some(invite) = selected.invitation {
                        ClientSession::connect_invite(&invite, &selected.local_id, |message| {
                            update_sender.send_replace(NetworkUpdate::Joining(message));
                        })
                        .await
                    } else {
                        let mut connected = match &session_directory {
                            // Where the directory publishes the chosen character now (#1356).
                            Some(directory) => {
                                ClientSession::connect_routed(
                                    directory.clone(),
                                    selected.global_id.as_ref(),
                                    route.1.as_deref(),
                                )
                                .await
                            }
                            None => {
                                ClientSession::connect(
                                    &route.0,
                                    route.1.as_deref(),
                                    route.2,
                                    route.3,
                                )
                                .await
                            }
                        }?;
                        if selected.global_id.is_none() && connected.account_service().await? {
                            mmorpg_client::session::pick_account_character(
                                &mut connected,
                                &selected,
                                &update_sender,
                            )
                            .await?;
                        }
                        Ok(connected)
                    }
                };
                let result = tokio::select! {
                    _ = &mut shutdown_receiver => return,
                    result = connecting => result,
                };
                match result {
                    Ok(connected) => break connected,
                    Err(error) => {
                        update_sender.send_replace(NetworkUpdate::Failed(error.to_string()));
                        tokio::select! {
                            _ = &mut shutdown_receiver => return,
                            changed = chosen.changed() => { if changed.is_err() { return; } }
                        }
                    }
                }
            },
        };
        run_selected_session(
            session,
            input_receiver,
            character_receiver,
            party,
            update_sender,
            shutdown_receiver,
            detail,
        )
        .await;
    });
    let result = desktop::run(
        Arc::clone(&runtime),
        options.zone_id,
        loaded,
        content,
        input_sender,
        character_sender,
        update_receiver,
        party_client,
        options.frames,
        options
            .join_invite
            .as_ref()
            .map(mmorpg_game_server::invitation::JoinInvite::url),
        options.class.map(|class| (class, options.sex)),
        hosting,
        window_detail,
    );
    // A closed worker already owns its connection cleanup.
    let _ = shutdown_sender.send(());
    runtime.block_on(async {
        match tokio::time::timeout(Duration::from_secs(6), &mut task).await {
            Ok(result) => result?,
            Err(_) => {
                task.abort();
                if let Err(error) = task.await
                    && !error.is_cancelled()
                {
                    return Err::<(), ClientError>(error.into());
                }
            }
        }
        Ok::<(), ClientError>(())
    })?;
    result
}

async fn run_selected_session(
    session: ClientSession,
    input: watch::Receiver<PlayerInput>,
    characters: watch::Receiver<Option<CharacterSelection>>,
    party: mmorpg_client::session::PartyLink,
    updates: watch::Sender<NetworkUpdate>,
    shutdown: oneshot::Receiver<()>,
    detail: mmorpg_client::shared_assets::Updates,
) {
    if let Err(error) = run_session_with_detail(
        session, input, characters, party, &updates, shutdown, detail,
    )
    .await
    {
        updates.send_replace(NetworkUpdate::Ended(format!(
            "Connection ended. Reopen the client to rejoin your saved character: {error}"
        )));
    }
}

fn own_position(snapshot: &mmorpg_core::ZoneSnapshot) -> Result<[i32; 3], ClientError> {
    snapshot
        .entities
        .iter()
        .find(|entity| {
            entity.id == snapshot.viewer_id && entity.kind == mmorpg_core::EntityKind::Player
        })
        .map(|entity| entity.position)
        .ok_or_else(|| "Missing own authoritative position".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Option<Options>, ClientError> {
        Options::parse(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn start_names_the_zone_host_world_hosts() {
        let greyhaven = parsed(&[]).unwrap().unwrap();
        assert_eq!(greyhaven.zone_id, ZoneId::new(1));
        assert!(greyhaven.url.ends_with("/zone-1"));
        let isendale = parsed(&["--start", "isendale"]).unwrap().unwrap();
        assert_eq!(isendale.zone_id, ZoneId::new(2));
        assert!(isendale.url.ends_with("/zone-2"));
        assert!(parsed(&["--start", "nowhere"]).is_err());
        assert!(parsed(&["--start", "isendale", "--zone", "1"]).is_err());
    }
    #[test]
    fn options_fail_closed_on_unknown_or_invalid_configuration() {
        for args in [
            vec!["--unknown"],
            vec!["--url", "http://localhost"],
            vec!["--certificate"],
            vec!["--zone", "invalid"],
            vec!["--frames", "0"],
            vec!["--class", "bard"],
            vec!["--class"],
            vec!["--sex", "other"],
        ] {
            assert!(Options::parse(args.into_iter().map(str::to_owned)).is_err());
        }
    }
}
