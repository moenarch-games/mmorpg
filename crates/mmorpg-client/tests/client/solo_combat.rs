//! Real native session/outbox/projection path against Greyhaven. A localhost delay relay can
//! sit between this client and the host without changing either world's tick schedule.

use std::{
    io::BufRead,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use mmorpg_client::{
    ClientError,
    network::ClientSession,
    session::{NetworkUpdate, PlayerInput, run_session},
};
use mmorpg_core::{
    CreatureId, EntityKind, EntityRef, MeleeStance, PlayerClass, Sex, ZoneEvent, ZoneId,
    ZoneSnapshot,
};
use mmorpg_greyhaven::greyhaven_vale;
use tokio::sync::{oneshot, watch};

use super::connected_world::{HostMode, LocalHost, next_snapshot};

struct Relay(Child);

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn delayed_url(url: &str, milliseconds: u16) -> Result<(String, Relay), ClientError> {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/combat-delay-relay.py");
    let mut address = url::Url::parse(url)?;
    let server = address
        .port()
        .ok_or("expected an explicit localhost port")?;
    let mut child = Relay(
        Command::new("python3")
            .arg(path)
            .arg("--server-port")
            .arg(server.to_string())
            .arg("--rtt-ms")
            .arg(milliseconds.to_string())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut line = String::new();
    std::io::BufReader::new(child.0.stdout.take().ok_or("no relay output")?)
        .read_line(&mut line)?;
    let started: serde_json::Value = serde_json::from_str(&line)?;
    let port = started["port"]
        .as_u64()
        .ok_or("relay did not publish its port")?;
    address.set_host(Some("127.0.0.1"))?;
    address
        .set_port(Some(u16::try_from(port)?))
        .map_err(|()| "bad relay port")?;
    Ok((address.into(), child))
}

fn at(snapshot: &ZoneSnapshot) -> [i32; 3] {
    snapshot.entities[0].position
}

const WOLF: EntityRef = EntityRef::Creature(CreatureId::new(108));

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Case {
    Hit,
    Moving,
    Miss,
    Denied,
    Stale,
    Dodge,
}

fn combat_case() -> Result<Case, ClientError> {
    match std::env::var("MMORPG_COMBAT_CASE")
        .as_deref()
        .unwrap_or("hit")
    {
        "hit" => Ok(Case::Hit),
        "moving" => Ok(Case::Moving),
        "miss" => Ok(Case::Miss),
        "denied" => Ok(Case::Denied),
        "stale" => Ok(Case::Stale),
        "dodge" => Ok(Case::Dodge),
        _ => Err("expected hit, moving, miss, denied, stale or dodge in MMORPG_COMBAT_CASE".into()),
    }
}

const CHARACTER: &str = "online-15140000000000000000000000000000";

fn seed_character(
    directory: &std::path::Path,
) -> Result<(mmorpg_core::CharacterId, mmorpg_core::ClassChoice), ClientError> {
    use mmorpg_characters::{CharacterStore, FileEntries, LeaseHolder};
    use mmorpg_core::{CharacterId, ClassChoice, PLAYER_HALF_EXTENTS_UNITS, ZoneSimulation};
    let zone_id = ZoneId::new(1);
    let mut zone = ZoneSimulation::with_content(zone_id, greyhaven_vale::content())?;
    let choice = ClassChoice {
        class: PlayerClass::Warden,
        sex: Sex::Male,
    };
    zone.create_character(1, choice)?;
    let id = CharacterId::new(CHARACTER)?;
    let mut record = zone.capture_character(1, id.clone())?;
    let [x, z] = zone
        .content()
        .creature_spawn(CreatureId::new(108))
        .unwrap()
        .position;
    let z = z + 520;
    record.location.position = [x, zone.stand_y(x, z, PLAYER_HALF_EXTENTS_UNITS), z];
    record.location.facing = 32768;
    record
        .quests
        .taught
        .insert(mmorpg_core::ability::ids::HEROIC_STRIKE);
    record.resource = match combat_case()? {
        Case::Denied => 0,
        Case::Stale => 20,
        _ => 50,
    };
    let mut store = CharacterStore::new(FileEntries::open(directory.join("characters"))?);
    if store.committed(&id)?.is_some() {
        return Err("use a fresh directory for this combat fixture".into());
    }
    let acquired = store.acquire(
        &id,
        LeaseHolder {
            zone_id,
            zone_epoch: 1,
        },
    )?;
    store.release(&acquired.lease, Some(&record))?;
    Ok((id, choice))
}

#[test]
#[ignore = "writes a Warden record to the requested disposable fixture directory"]
fn seed_browser_character() -> Result<(), ClientError> {
    let path: PathBuf = std::env::var_os("MMORPG_COMBAT_CHARACTER_DIR")
        .ok_or("set MMORPG_COMBAT_CHARACTER_DIR to an empty fixture directory")?
        .into();
    seed_character(&path)?;
    Ok(())
}

async fn connect_fixture(
    milliseconds: u16,
) -> Result<(LocalHost, Relay, ClientSession, tempfile::TempDir), ClientError> {
    let id = ZoneId::new(1);
    let directory = tempfile::tempdir()?;
    let (character, choice) = seed_character(directory.path())?;
    let local = LocalHost::start_mode_with_grace(
        HostMode::Persistent(directory.path().to_owned()),
        id,
        3 * u64::from(mmorpg_core::TICK_HZ),
    );
    let (url, relay) = delayed_url(&local.url, milliseconds)?;
    let mut session = ClientSession::connect(
        &url,
        Some(&local.certificate),
        id,
        greyhaven_vale::content().revision(),
    )
    .await?;
    assert!(session.claim_character(&character, choice).await?);
    Ok((local, relay, session, directory))
}

/// One native hosted attempt under the selected real round trip. Run the same command with
/// MMORPG_BASELINE_COMBAT=1 to collect authority-only timing with identical hosting and inputs.
#[tokio::test]
#[ignore = "requires a localhost UDP delay relay and a real disposable zone host"]
async fn ordinary_solo_combat_over_webtransport() -> Result<(), ClientError> {
    let milliseconds: u16 = std::env::var("MMORPG_COMBAT_RTT_MS")
        .unwrap_or_else(|_| "150".into())
        .parse()?;
    let case = combat_case()?;
    let baseline = std::env::var_os("MMORPG_BASELINE_COMBAT").is_some();
    let (local, _relay, session, _directory) = connect_fixture(milliseconds).await?;
    let (input, control) = watch::channel(PlayerInput::default());
    let (publish, mut updates) = watch::channel(NetworkUpdate::Waiting);
    let (shutdown, stopped) = oneshot::channel();
    let client =
        tokio::spawn(async move { run_session(session, control, &publish, stopped).await });
    let exercise = tokio::time::timeout(Duration::from_secs(15), async {
        let (_, initial) = next_snapshot(&mut updates).await?;
        assert!(at(&initial)[0] < -8000, "claimed Warden position: {:?}", at(&initial));
        input.send_modify(|current| {
            current.target = Some(WOLF);
            current.selections += 1;
        });
        let mut retreating = false;
        let mut retreated = false;
        let (initial, wolf, body) = loop {
            let (_, snapshot) = next_snapshot(&mut updates).await?;
            let [x, _, z] = at(&snapshot);
            let Some(wolf) = snapshot.entities.iter().find(|e| e.kind == EntityKind::Creature && e.entity() == WOLF) else {
                continue;
            };
            let distance = x.abs_diff(wolf.position[0]).max(z.abs_diff(wolf.position[2]));
            let moving = wolf.velocity[0] != 0 || wolf.velocity[2] != 0;
            if case == Case::Moving {
                if distance < 190 && !retreating && !retreated {
                    retreating = true;
                    input.send_modify(|current| {
                        current.facing = mmorpg_core::trig::yaw_from_vector(wolf.position[0] - x, wolf.position[2] - z).unwrap_or_default();
                        current.facing = current.facing.wrapping_add(32768);
                        current.forward = 1;
                    });
                    continue;
                }
                if distance > 305 && retreating {
                    retreating = false;
                    retreated = true;
                    input.send_modify(|current| current.forward = 0);
                }
                if !retreated || !moving || distance > 275 {
                    continue;
                }
            } else if distance >= 190 {
                continue;
            }
            if snapshot.viewer.target == Some(WOLF)
                && snapshot.viewer.stance == Some(MeleeStance::Planted)
                && let NetworkUpdate::Snapshot { own_body: Some(body), .. } = &*updates.borrow()
            {
                break (Arc::clone(&snapshot), wolf.position, body.clone());
            }
        };
        let [x, _, z] = at(&initial);
        let facing = mmorpg_core::trig::yaw_from_vector(wolf[0] - x, wolf[2] - z).unwrap_or_default();
        let (mut projection_updates, mut body_updates) = (updates.clone(), body);
        let start = Instant::now();
        input.send_modify(|current| {
            current.facing = if case == Case::Miss { facing.wrapping_add(32768) } else { facing };
            current.swing_aim = 0;
            if case == Case::Stale {
                current.ability = mmorpg_core::ability::ids::HEROIC_STRIKE.get();
                current.ability_uses += 1;
            }
            if matches!(case, Case::Denied | Case::Stale) {
                current.interaction = Some(mmorpg_core::ZoneCommand::DirectedStrike {
                    ability: mmorpg_core::ability::ids::HEROIC_STRIKE.get(), facing,
                    aim: mmorpg_core::StrikeAim::new(mmorpg_core::StrikeSide::Centre, mmorpg_core::StrikeHeight::Low),
                });
                current.interactions += 1;
            } else {
                current.swings += 1;
            }
            if case == Case::Dodge {
                current.rolls += 1;
            }
        });
        let mut local_impact = None;
        let mut estimated_damage = None;
        let mut previewed = false;
        let mut actual_impact = None;
        let mut confirmed_damage = None;
        let mut confirmed_hits = 0;
        let mut refused = false;
        let mut whiff = false;
        let mut dodged = false;
        let mut latest = Arc::clone(&initial);
        loop {
            tokio::select! {
                observation = next_snapshot(&mut projection_updates) => {
                    let (_, projection) = observation?;
                    dodged |= projection.entities[0].flags.traversal == mmorpg_core::TraversalView::Rolling;
                    for event in &projection.events {
                        match *event {
                            ZoneEvent::DamageDealt { source: EntityRef::Player(id), target: WOLF, amount, .. }
                                if id == initial.viewer_id => {
                                    confirmed_hits += 1;
                                    confirmed_damage = Some(amount);
                                    actual_impact.get_or_insert_with(|| start.elapsed().as_millis());
                                }
                            ZoneEvent::AttackPerformed { source: EntityRef::Player(id), target: None }
                                if id == initial.viewer_id => whiff = true,
                            ZoneEvent::Error {
                                code: mmorpg_core::ErrorCode::NotEnoughResource | mmorpg_core::ErrorCode::NotReady, ..
                            } => refused = true,
                            _ => {}
                        }
                    }
                    latest = projection;
                },
                observation = body_updates.changed() => {
                    observation?;
                    let overlay = body_updates.borrow_and_update().map(|body| body.combat);
                    previewed |= overlay.is_some_and(|combat| combat.swing.is_some() && combat.resource.is_some());
                    if let Some(impact) = overlay.and_then(|combat| combat.impact) {
                        local_impact.get_or_insert_with(|| start.elapsed().as_millis());
                        estimated_damage = Some(impact.damage);
                    }
                },
                () = tokio::time::sleep_until(tokio::time::Instant::from_std(start + Duration::from_secs(2))) => break,
            }
        }
        let hp = |snapshot: &ZoneSnapshot| snapshot.entities.iter().find(|e| e.entity() == WOLF).map(|wolf| wolf.health_percent);
        println!("{}", serde_json::json!({
            "rttMs": milliseconds, "baseline": baseline, "case": format!("{case:?}"),
            "localImpactMs": local_impact, "confirmedImpactMs": actual_impact, "confirmedHits": confirmed_hits,
            "estimatedDamage": estimated_damage, "confirmedDamage": confirmed_damage,
            "initialHp": hp(&initial), "confirmedHp": hp(&latest),
            "tick": latest.tick, "experience": latest.viewer.experience,
            "resource": latest.viewer.resource.map(|resource| resource.value),
            "whiff": whiff, "refused": refused, "dodged": dodged, "previewed": previewed,
        }));
        match case {
            Case::Hit | Case::Moving => {
                assert_eq!(confirmed_hits, 1, "the zone must confirm one hit");
                if case == Case::Hit && !baseline && milliseconds > 0 {
                    assert!(local_impact.is_some_and(|local| local < actual_impact.unwrap()));
                }
                assert!(hp(&latest) < hp(&initial));
            }
            Case::Miss => {
                assert!(whiff);
                assert!(actual_impact.is_none() && local_impact.is_none());
            }
            Case::Denied => {
                assert!(refused);
                assert!(actual_impact.is_none() && local_impact.is_none());
            }
            Case::Stale => {
                assert!(refused);
                assert_eq!(confirmed_hits, 1, "only the first, accepted Heroic Strike deals harm");
                assert!(local_impact.is_none());
                assert_eq!(previewed, !baseline, "the directed attack starts against the stale view");
            }
            Case::Dodge => {
                assert!(dodged);
                assert!(local_impact.is_none());
            }
        }
        assert_eq!(latest.viewer.experience, initial.viewer.experience);
        assert!(body_updates.borrow().is_none_or(|body| body.combat.impact.is_none()));
        Ok::<(), ClientError>(())
    }).await;
    let _ = shutdown.send(());
    let _ = client.await;
    local.stop().await;
    exercise?
}

#[tokio::test]
#[ignore = "requires a localhost UDP delay relay and a real disposable zone host"]
async fn reconnect_does_not_repeat_the_solo_hit() -> Result<(), ClientError> {
    use mmorpg_core::{
        StrikeAim, StrikeHeight, StrikeSide, ZoneCommand, ability::ids::HEROIC_STRIKE,
    };

    let (local, _relay, mut session, _directory) = connect_fixture(150).await?;
    let hit = tokio::time::timeout(Duration::from_secs(8), async {
        let facing = loop {
            let projection = session.receive_snapshot().await?;
            let [x, _, z] = at(&projection);
            if let Some(wolf) = projection.entities.iter().find(|e| e.entity() == WOLF)
                && x.abs_diff(wolf.position[0])
                    .max(z.abs_diff(wolf.position[2]))
                    < 190
            {
                break mmorpg_core::trig::yaw_from_vector(
                    wolf.position[0] - x,
                    wolf.position[2] - z,
                )
                .unwrap_or_default();
            }
        };
        session
            .send_command(ZoneCommand::DirectedStrike {
                ability: HEROIC_STRIKE.get(),
                facing,
                aim: StrikeAim::new(StrikeSide::Centre, StrikeHeight::Low),
            })
            .await?;
        loop {
            let projection = session.receive_snapshot().await?;
            if viewer_hit(&projection) {
                return Ok::<_, ClientError>(projection);
            }
        }
    })
    .await??;
    let epoch = session.connection_epoch();
    session.disconnect().await;
    let resumed = session.reconnect().await?;
    assert_eq!(session.connection_epoch(), epoch + 1);
    assert_eq!(resumed.viewer_id, hit.viewer_id);
    assert!(resumed.tick > hit.tick);
    assert!(!viewer_hit(&resumed));
    assert_eq!(resumed.viewer.experience, hit.viewer.experience);
    for _ in 0..10 {
        assert!(!viewer_hit(&session.receive_snapshot().await?));
    }
    println!(
        "{}",
        serde_json::json!({
            "reconnectEpoch": session.connection_epoch(), "hitTick": hit.tick, "resumedTick": resumed.tick,
        })
    );
    session.release_character().await?;
    local.stop().await;
    Ok(())
}

fn viewer_hit(projection: &ZoneSnapshot) -> bool {
    projection.events.iter().any(|event| {
        matches!(*event,
        ZoneEvent::DamageDealt { source: EntityRef::Player(id), target: WOLF, .. }
            if id == projection.viewer_id)
    })
}
