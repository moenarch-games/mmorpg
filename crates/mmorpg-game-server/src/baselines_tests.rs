//! A restored baseline is the world a full replay gives, and no crash or damaged file
//! loses it. Real zones are played through game-server's runtime: characters fight, die,
//! loot and log out.
use super::*;
use game_server::{
    MatchHostRecoveryConfig, MatchRuntime, SessionLease, prepare_live_match_host_for_recovery,
};
use mmorpg_core::{
    CharacterLocation, ClassChoice, CreatureLife, EntityRef, LootClaim, PLAYER_HALF_EXTENTS_UNITS,
    ZoneCommand, ZoneId, ZoneSimulation,
};
use std::sync::Arc;

const ZONE: ZoneId = mmorpg_greyhaven::GREYHAVEN_ZONE;
const GRACE: u64 = 10_000;
/// Farm rats a level 5 character beats, and a bandit that beats a level 1 one.
const RATS: [u32; 3] = [200, 202, 204];

type Runtime = MatchRuntime<ZoneGameServerAdapter>;

fn adapter(seed: u64) -> ZoneGameServerAdapter {
    ZoneGameServerAdapter::with_world_seed(ZONE, mmorpg_greyhaven::content_for_zone(ZONE), seed)
        .unwrap()
}

fn id() -> MatchId {
    crate::zone_match_id(ZONE).unwrap()
}

fn new_token() -> ReconnectToken {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let mut token = [255; 16];
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    token[..8].copy_from_slice(&next.to_be_bytes());
    ReconnectToken(token)
}

struct Bot {
    lease: SessionLease,
    sequence: u32,
    character: String,
    fights: bool,
}

/// One played world. The bots choose their commands from the zone's state alone, so two
/// runtimes in the same state get the same inputs.
struct Played {
    seed: u64,
    live: Runtime,
    bots: Vec<Bot>,
}

/// What a run went through, so a test cannot pass over an uneventful world.
#[derive(Debug, Default)]
struct Events {
    kills: usize,
    deaths: usize,
    loot: usize,
}

impl Played {
    fn new(seed: u64) -> Self {
        let mut played = Self {
            seed,
            live: MatchRuntime::new_with_replay_capture(adapter(seed), GRACE),
            bots: Vec::new(),
        };
        for _ in 0..3 {
            played.live.advance_tick().unwrap();
        }
        for (index, creature) in RATS.into_iter().enumerate() {
            // Necromancers: a creature that is hit by their Corruption dies of it.
            played.join_as(8, &format!("fighter-{index}"), creature, 10, true);
        }
        played.join("victim", deadly(), 1, true);
        played.join("leaver", RATS[0], 5, false);
        played.join("idler", RATS[2], 5, false);
        played
    }

    fn join(&mut self, name: &str, creature: u32, level: u8, fights: bool) {
        self.join_as(1, name, creature, level, fights);
    }

    fn join_as(&mut self, class: u32, name: &str, creature: u32, level: u8, fights: bool) {
        let lease = self.live.admit(new_token()).unwrap();
        let content = mmorpg_greyhaven::content_for_zone(ZONE);
        let at = content
            .creature_spawns()
            .iter()
            .find(|spawn| spawn.id.get() == creature)
            .unwrap()
            .position;
        let mut scratch = ZoneSimulation::with_content(ZONE, Arc::clone(&content)).unwrap();
        scratch
            .create_character(1, ClassChoice::from_appearance(class).unwrap())
            .unwrap();
        let mut record = scratch
            .capture_character(1, CharacterId::new(name).unwrap())
            .unwrap();
        record.level = level;
        record.health = mmorpg_core::unit::player_max_health(level);
        let [x, z] = [
            at[0] + 90,
            at[1] + 70 * i32::try_from(self.bots.len() % 3).unwrap(),
        ];
        record.location = CharacterLocation {
            zone_id: ZONE,
            position: [x, scratch.stand_y(x, z, PLAYER_HALF_EXTENTS_UNITS), z],
            facing: 0,
        };
        self.live
            .submit_host_input(
                lease.player_id,
                &ZoneGameServerAdapter::character_admission_input(&record).unwrap(),
            )
            .unwrap();
        self.live.advance_tick().unwrap();
        assert!(
            self.live
                .simulation()
                .character_id(lease.player_id)
                .is_some(),
            "{name} is in the world"
        );
        self.bots.push(Bot {
            lease,
            sequence: 0,
            character: name.into(),
            fights,
        });
    }

    fn log_out(&mut self, name: &str) {
        let player = self
            .bots
            .iter()
            .find(|bot| bot.character == name)
            .unwrap()
            .lease
            .player_id;
        self.live.submit_host_input(player, &[1, 2]).unwrap();
        self.bots.retain(|bot| bot.character != name);
    }

    fn command(live: &mut Runtime, bot: &mut Bot, command: ZoneCommand) {
        bot.sequence += 1;
        live.submit_command(
            bot.lease.player_id,
            bot.lease.connection_epoch,
            bot.sequence,
            &mmorpg_protocol::encode_command(command),
        )
        .unwrap();
    }

    /// Every fourth tick each fighter walks to its nearest living creature and fights it,
    /// loots what fell beside it, or releases when dead.
    fn play(&mut self, ticks: u64, events: &mut Events) {
        for _ in 0..ticks {
            if self.live.current_tick().is_multiple_of(4) {
                let state = self.live.simulation().zone().snapshot().unwrap();
                for bot in self.bots.iter_mut().filter(|bot| bot.fights) {
                    let Some(player) = state
                        .players
                        .iter()
                        .find(|player| player.player_id == bot.lease.player_id)
                    else {
                        continue;
                    };
                    if player.combat.health == 0 {
                        // Stays a corpse for a while, then returns.
                        if state.tick.is_multiple_of(120) {
                            events.deaths += 1;
                            Self::command(&mut self.live, bot, ZoneCommand::ReleaseSpirit);
                        }
                        continue;
                    }
                    let here = mmorpg_core::physics::to_units(player.position);
                    let offset = |at: [f32; 3]| {
                        let at = mmorpg_core::physics::to_units(at);
                        (at[0] - here[0], at[2] - here[2])
                    };
                    let distance = |at: [f32; 3]| {
                        let (dx, dz) = offset(at);
                        i64::from(dx).pow(2) + i64::from(dz).pow(2)
                    };
                    let content = mmorpg_greyhaven::content_for_zone(ZONE);
                    let nearest = |alive: bool| {
                        state
                            .creatures
                            .iter()
                            .zip(content.creature_spawns())
                            .filter(|(creature, spawn)| {
                                (creature.life == CreatureLife::Alive) == alive
                                    && !matches!(creature.life, CreatureLife::Despawned { .. })
                                    && content
                                        .creature_template(spawn.template)
                                        .is_some_and(|template| template.prop().is_none())
                            })
                            .map(|(creature, _)| creature)
                            .min_by_key(|creature| {
                                (distance(creature.position), creature.creature_id)
                            })
                    };
                    if let Some(corpse) = nearest(false)
                        && let CreatureLife::Corpse { died_at } = corpse.life
                        && distance(corpse.position) < 100_i64.pow(2)
                        && state.tick.is_multiple_of(20)
                    {
                        let claim = LootClaim {
                            creature: corpse.creature_id,
                            died_at,
                        };
                        events.loot += 1;
                        Self::command(&mut self.live, bot, ZoneCommand::Loot(claim));
                    }
                    let Some(foe) = nearest(true) else { continue };
                    let (dx, dz) = offset(foe.position);
                    let facing = mmorpg_core::trig::yaw_from_vector(dx, dz).unwrap_or(0);
                    let near = distance(foe.position) < 60_i64.pow(2);
                    if state.tick.is_multiple_of(80) && player.combat.level > 1 {
                        Self::command(
                            &mut self.live,
                            bot,
                            ZoneCommand::UseAbility {
                                ability: mmorpg_core::ability::ids::CORRUPTION.get(),
                                target: Some(EntityRef::Creature(foe.creature_id)),
                                facing: Some(facing),
                            },
                        );
                    }
                    if player.combat.target != Some(EntityRef::Creature(foe.creature_id)) {
                        Self::command(
                            &mut self.live,
                            bot,
                            ZoneCommand::SelectTarget(Some(EntityRef::Creature(foe.creature_id))),
                        );
                    }
                    let command = if near && player.forward == 0 {
                        ZoneCommand::Swing { facing, aim: None }
                    } else {
                        ZoneCommand::Move {
                            forward: i8::from(!near),
                            strafe: 0,
                            facing,
                        }
                    };
                    Self::command(&mut self.live, bot, command);
                }
            }
            let alive = self.alive();
            self.live.advance_tick().unwrap();
            events.kills += alive.saturating_sub(self.alive());
        }
    }

    fn alive(&self) -> usize {
        self.live
            .simulation()
            .zone()
            .snapshot()
            .unwrap()
            .creatures
            .iter()
            .filter(|creature| creature.life == CreatureLife::Alive)
            .count()
    }

    /// This world as a host that starts from `image` has it, its players reconnected.
    fn restarted(&self, image: &RecoveryImage) -> Self {
        // As a start does, through the encoded file. A baseline needs no seed: it has its own.
        let image = RecoveryImage::decode(&image.encode().unwrap()).unwrap();
        let from_baseline = matches!(
            image.replay.records().first(),
            Some(ReplayRecord::Baseline { .. })
        );
        let fresh = adapter(if from_baseline { 0 } else { self.seed });
        let mut live = MatchRuntime::restore_from_recovery(fresh, image).unwrap();
        let bots = self
            .bots
            .iter()
            .map(|bot| Bot {
                lease: live
                    .reconnect(bot.lease.reconnect_token, new_token())
                    .unwrap(),
                sequence: bot.sequence,
                character: bot.character.clone(),
                fights: bot.fights,
            })
            .collect();
        Self {
            seed: self.seed,
            live,
            bots,
        }
    }
}

/// The spawn of a creature far above a level 1 character.
fn deadly() -> u32 {
    let content = mmorpg_greyhaven::content_for_zone(ZONE);
    content
        .creature_spawns()
        .iter()
        .find(|spawn| {
            content
                .creature_template(spawn.template)
                .is_some_and(|template| {
                    template.prop().is_none() && spawn.level_range(template)[0] >= 4
                })
        })
        .expect("the zone has a dangerous creature")
        .id
        .get()
}

/// Several worlds, with fights, a death, loot, a logged-out character and a session that
/// left: the state after a full replay of the history is the state a baseline and the
/// inputs after it give, and both go on alike under the same further inputs.
#[test]
fn a_baseline_and_the_inputs_after_it_equal_a_full_replay() {
    let mut seen = Events::default();
    for seed in [0x51, 0x52, 0x53] {
        let mut world = Played::new(seed);
        world.play(300, &mut seen);
        world.log_out("leaver");
        world.play(150, &mut seen);
        let genesis = {
            world.live.freeze_for_recovery();
            world.live.recovery_image().unwrap()
        };
        let mut replayed = world.restarted(&genesis);
        assert_eq!(
            replayed.live.snapshot().unwrap(),
            world.live.snapshot().unwrap()
        );

        // The same world on a host that cuts its history at a baseline.
        let mut cut = world.restarted(&genesis);
        cut.live.checkpoint_replay().unwrap();
        replayed.play(100, &mut Events::default());
        cut.play(100, &mut seen);
        let state = replayed.live.snapshot().unwrap();
        assert_eq!(cut.live.snapshot().unwrap(), state);
        cut.live.freeze_for_recovery();
        let short = cut.live.recovery_image().unwrap();
        assert!(matches!(
            short.replay.records().first(),
            Some(ReplayRecord::Baseline { .. })
        ));
        assert!(short.replay.records().len() < genesis.replay.records().len());

        // Baseline, then the inputs after it, against the replay from the first tick.
        let mut restored = cut.restarted(&short);
        assert_eq!(restored.live.snapshot().unwrap(), state);
        // A crash start, from a baseline alone.
        let bare = cut.live.checkpoint_replay().unwrap();
        let mut bare = cut.restarted(&bare);
        assert_eq!(bare.live.snapshot().unwrap(), state);
        for _ in 0..3 {
            replayed.play(50, &mut Events::default());
            restored.play(50, &mut Events::default());
            bare.play(50, &mut Events::default());
            let state = replayed.live.snapshot().unwrap();
            assert_eq!(restored.live.snapshot().unwrap(), state);
            assert_eq!(bare.live.snapshot().unwrap(), state);
        }
        let stored = restored
            .live
            .simulation()
            .capture_stored_characters()
            .unwrap();
        assert!(stored.iter().any(|one| one.parked), "the leaver is parked");
    }
    assert!(
        seen.kills > 0 && seen.deaths > 0 && seen.loot > 0,
        "{seen:?}"
    );
}

/// A save directory holding `images` as an earlier run's graceful stop left them.
struct Save(tempfile::TempDir);

impl Save {
    fn with(image: &RecoveryImage) -> Self {
        let save = Self(tempfile::tempdir().unwrap());
        save.place(image);
        save
    }

    fn place(&self, image: &RecoveryImage) {
        Baseline {
            images: [(id(), image.encode().unwrap())].into(),
            revisions: Revisions::new(),
            source: None,
        }
        .place(&self.recovery())
        .unwrap();
    }

    fn recovery(&self) -> PathBuf {
        self.0.path().join("recovery")
    }

    fn baselines(&self) -> Vec<PathBuf> {
        files(&self.recovery()).unwrap().into_values().collect()
    }

    /// What `serve` does with the bundle once it is about to serve.
    fn consume(&self) {
        fs::remove_dir_all(self.recovery()).unwrap();
    }

    fn start(&self) -> std::result::Result<Restored, RestoreError> {
        self.start_with(&|_| Ok(None))
    }

    fn start_with(&self, committed: &Committed<'_>) -> std::result::Result<Restored, RestoreError> {
        let recovery = self.recovery();
        runtime().block_on(restore(&recovery, &[id()], committed, |ended| {
            let directory = recovery.clone();
            async move {
                Ok(prepare_live_match_host_for_recovery(
                    vec![id()],
                    move |id: &MatchId| -> std::result::Result<_, String> {
                        let mut adapter = adapter(SEED);
                        adapter.end_sessions_on_recovery(&ended_in(&ended, id));
                        Ok(adapter)
                    },
                    1,
                    GRACE,
                    MatchHostRecoveryConfig { directory },
                )
                .await?)
            }
        }))
    }

    /// Every file of the save with its bytes.
    fn contents(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut found = BTreeMap::new();
        let mut pending = vec![self.0.path().to_owned()];
        while let Some(directory) = pending.pop() {
            for entry in fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    found.insert(path.clone(), fs::read(&path).unwrap());
                }
            }
        }
        found
    }
}

const SEED: u64 = 0x1111;

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| tokio::runtime::Runtime::new().unwrap())
}

fn state_of(restored: &Restored) -> SimulationSnapshot {
    runtime()
        .block_on(
            restored
                .prepared
                .host()
                .inspect(&id(), |runtime| runtime.snapshot()),
        )
        .unwrap()
        .unwrap()
}

/// A world's whole history, as every build before baselines saved it, and its last state.
fn old_save(ticks: u64) -> (RecoveryImage, SimulationSnapshot) {
    let mut world = Played::new(SEED);
    world.play(ticks, &mut Events::default());
    world.log_out("leaver");
    world.play(8, &mut Events::default());
    world.live.freeze_for_recovery();
    (
        world.live.recovery_image().unwrap(),
        world.live.snapshot().unwrap(),
    )
}

/// A quiet world: enough for the crash cases, which are about files.
fn quiet(ticks: u64) -> (RecoveryImage, SimulationSnapshot) {
    let mut live = MatchRuntime::new_with_replay_capture(adapter(SEED), GRACE);
    live.admit(ReconnectToken([1; 16])).unwrap();
    for _ in 0..ticks {
        live.advance_tick().unwrap();
    }
    live.freeze_for_recovery();
    (live.recovery_image().unwrap(), live.snapshot().unwrap())
}

/// The one image in a stored file.
fn stored_image(path: &Path) -> RecoveryImage {
    Baseline::read(path).unwrap().decoded().unwrap()[&id()].clone()
}

/// The world of `restored` after `ticks` more ticks, stored as the serving host would: its
/// baseline and the inputs after it.
fn play_on(restored: Restored, ticks: u64, save: &Save) -> SimulationSnapshot {
    let image = stored_image(&save.baselines().pop().unwrap());
    let known = Known::from(&image);
    let mut live = MatchRuntime::restore_from_recovery(adapter(0), image).unwrap();
    for _ in 0..ticks {
        live.advance_tick().unwrap();
    }
    let image = image_of(live.replay_log().unwrap(), &known).unwrap();
    assert!(image.replay.records().len() > 1);
    let mut baselines = restored.baselines;
    baselines
        .store(&[(id(), image)].into(), &Revisions::new(), None)
        .unwrap();
    baselines.prune().unwrap();
    live.snapshot().unwrap()
}

#[test]
fn a_save_with_its_whole_history_is_carried_over_and_never_replayed_again() {
    let (history, expected) = old_save(120);
    let save = Save::with(&history);
    let before = save.contents();
    let restored = save.start().unwrap();
    assert_eq!(state_of(&restored), expected);
    // The original is untouched until serving consumes it, and the baseline is on disk.
    for (path, bytes) in &before {
        assert_eq!(&fs::read(path).unwrap(), bytes);
    }
    let [stored] = save.baselines().try_into().unwrap();
    assert_eq!(
        stored_image(&stored).replay.records().len(),
        1,
        "no history is carried over"
    );
    drop(restored);

    // A death between storing the baseline and consuming the original: the baseline is
    // used, not the history; the last choice stays until the next baseline is proven.
    let restored = save.start().unwrap();
    assert_eq!(state_of(&restored), expected);
    let placed = RecoveryImage::read_file(&save.recovery().join("zone-1.recovery")).unwrap();
    assert_eq!(placed.replay.records().len(), 1);
    assert!(!exists(&aside(&save.recovery())).unwrap());
    drop(restored);

    // A death while serving, after the original is gone.
    save.consume();
    assert_eq!(state_of(&save.start().unwrap()), expected);
}

#[test]
fn a_fresh_world_is_stored_before_it_serves() {
    let save = Save(tempfile::tempdir().unwrap());
    let restored = save.start().unwrap();
    let fresh = state_of(&restored);
    assert_eq!(fresh.tick, 0);
    assert_eq!(save.baselines().len(), 1);
    let later = play_on(restored, 5, &save);
    assert_eq!(later.tick, 5);
    // Killed: no bundle was ever written.
    assert!(!save.recovery().exists());
    assert_eq!(state_of(&save.start().unwrap()), later);
}

#[test]
fn a_damaged_newest_baseline_falls_back_to_the_one_before_it() {
    let (image, first) = quiet(10);
    let save = Save::with(&image);
    let second = play_on(save.start().unwrap(), 7, &save);
    save.consume();
    let newest = save.baselines().pop().unwrap();
    let whole = fs::read(&newest).unwrap();
    let mut flipped = whole.clone();
    flipped[whole.len() / 2] ^= 1;
    let before = save.contents();
    for damaged in [&whole[..whole.len() - 1], &whole[..40], &[], &flipped] {
        fs::write(&newest, damaged).unwrap();
        assert_eq!(state_of(&save.start().unwrap()), first);
        // Undo that start.
        save.consume();
        for path in save.baselines() {
            fs::remove_file(path).unwrap();
        }
        for (path, bytes) in &before {
            fs::write(path, bytes).unwrap();
        }
    }
    assert_eq!(state_of(&save.start().unwrap()), second);
}

/// Every prefix of a baseline file is recognised as cut off, wherever a crash stops it, and
/// so is every changed byte of its header and seal.
#[test]
fn a_cut_or_changed_baseline_is_never_taken_for_a_whole_one() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("one.baseline");
    let baseline = Baseline {
        images: [(id(), vec![7; 300])].into(),
        revisions: [((id(), 3), 9)].into(),
        source: Some("source".into()),
    };
    let whole = baseline.encode().unwrap();
    fs::write(&path, &whole).unwrap();
    let read = Baseline::read(&path).unwrap();
    assert_eq!(read.images, baseline.images);
    assert_eq!(read.revisions, baseline.revisions);
    assert_eq!(read.source, baseline.source);
    for end in 0..whole.len() {
        fs::write(&path, &whole[..end]).unwrap();
        assert!(Baseline::read(&path).is_err(), "cut at {end}");
    }
    for at in 0..whole.len() {
        let mut changed = whole.clone();
        changed[at] ^= 0x40;
        fs::write(&path, changed).unwrap();
        assert!(Baseline::read(&path).is_err(), "changed at {at}");
    }
}

#[test]
fn a_leftover_temporary_file_is_ignored_and_removed() {
    let (image, _) = quiet(10);
    let save = Save::with(&image);
    let second = play_on(save.start().unwrap(), 7, &save);
    save.consume();
    // Killed while it wrote the next baseline.
    let newest = save.baselines().pop().unwrap();
    let leftover = newest.with_file_name("00000000000000000099.tmp");
    let whole = fs::read(&newest).unwrap();
    fs::write(&leftover, &whole[..whole.len() / 2]).unwrap();
    assert_eq!(state_of(&save.start().unwrap()), second);
    assert!(!leftover.exists());
}

#[test]
fn a_damaged_bundle_falls_back_to_the_newest_baseline_and_is_kept() {
    let (image, _) = quiet(10);
    let save = Save::with(&image);
    let second = play_on(save.start().unwrap(), 7, &save);
    save.consume();
    // The graceful stop's bundle, cut off on disk afterwards.
    save.place(&image);
    let file = save.recovery().join("zone-1.recovery");
    let whole = fs::read(&file).unwrap();
    fs::write(&file, &whole[..whole.len() - 9]).unwrap();
    let damaged = fs::read(&file).unwrap();
    assert_eq!(state_of(&save.start().unwrap()), second);
    let kept = sibling(&save.recovery(), ".unloadable-1");
    assert_eq!(fs::read(kept.join("zone-1.recovery")).unwrap(), damaged);
}

#[test]
fn a_start_that_died_while_it_tried_a_baseline_is_undone_first() {
    let (image, first) = quiet(10);
    let save = Save::with(&image);
    drop(save.start().unwrap());
    // The bundle was set aside and a baseline copied in its place, whole or in part.
    let recovery = save.recovery();
    fs::rename(&recovery, aside(&recovery)).unwrap();
    assert_eq!(state_of(&save.start().unwrap()), first);
    fs::rename(&recovery, aside(&recovery)).unwrap();
    save.place(&image);
    assert_eq!(state_of(&save.start().unwrap()), first);
    assert!(!aside(&recovery).exists());
    // Died while it consumed the bundle, before and while deleting it.
    let consumed = sibling(&recovery, ".consumed");
    fs::rename(&recovery, &consumed).unwrap();
    assert_eq!(state_of(&save.start().unwrap()), first);
    fs::rename(&recovery, &consumed).unwrap();
    fs::remove_file(consumed.join("manifest")).unwrap();
    assert_eq!(state_of(&save.start().unwrap()), first);
    assert!(!consumed.exists());
}

#[test]
fn a_save_that_does_not_load_is_left_as_it_was_and_never_replaced_by_a_fresh_world() {
    let (image, _) = quiet(10);
    let save = Save::with(&image);
    drop(play_on(save.start().unwrap(), 7, &save));
    for path in save.baselines() {
        fs::write(path, b"damaged").unwrap();
    }
    fs::write(save.recovery().join("zone-1.recovery"), b"damaged").unwrap();
    let before = save.contents();
    assert!(matches!(save.start(), Err(RestoreError::Load(_))));
    assert_eq!(save.contents(), before);
    // Without its bundle, too.
    save.consume();
    let before = save.contents();
    assert!(matches!(save.start(), Err(RestoreError::Load(_))));
    assert_eq!(save.contents(), before);
}

/// A character whose store record is newer than the baseline is not taken back with the
/// world: its session ends at the first tick and its next login reads the store. One whose
/// record the baseline's own pass wrote continues.
#[test]
fn characters_newer_than_the_baseline_are_not_taken_back() {
    let (history, _) = old_save(40);
    let save = Save::with(&history);
    let known = |revision: u64, level: u8| {
        move |id: &CharacterId| {
            let mut scratch =
                ZoneSimulation::with_content(ZONE, mmorpg_greyhaven::content_for_zone(ZONE))
                    .unwrap();
            scratch
                .create_character(1, ClassChoice::from_appearance(1).unwrap())
                .unwrap();
            let mut record = scratch.capture_character(1, id.clone()).unwrap();
            record.level = level;
            Ok((id.as_str() == "idler").then_some((revision, record)))
        }
    };
    // Carried over while the store holds revision 4.
    drop(save.start_with(&known(4, 5)).unwrap());
    save.consume();
    assert!(save.start_with(&known(5, 5)).unwrap().ended.is_empty());
    save.consume();
    // That start's baseline knows 5; two writes later the store has moved on.
    let restored = save.start_with(&known(7, 6)).unwrap();
    let players: Vec<_> = restored.ended.keys().map(|(_, player)| *player).collect();
    assert_eq!(players.len(), 1);
    let ended = restored.ended.clone();
    drop(restored);
    // The start that ended it may die before the first tick: the next one still knows.
    save.consume();
    assert_eq!(save.start_with(&known(7, 6)).unwrap().ended, ended);
}

/// Only the two newest files and the newest one known to load stay, however long the host
/// runs, and its own history starts again at each new baseline.
#[test]
fn the_save_does_not_grow_with_the_age_of_the_world() {
    let (image, _) = quiet(10);
    let save = Save::with(&image);
    let restored = save.start().unwrap();
    let host = restored.prepared.host();
    let mut baselines = restored.baselines;
    let first = save.baselines();
    for _ in 0..5 {
        baselines.store_due(&host, runtime().handle(), Revisions::new);
        assert!(save.baselines().len() <= NEWEST_KEPT + 1);
        assert_eq!(
            save.baselines()[0],
            first[0],
            "the file known to load stays"
        );
    }
    let mut sizes = BTreeSet::new();
    for round in 1..=20 {
        baselines.cut_at -= CUT_INTERVAL;
        baselines.store_due(&host, runtime().handle(), Revisions::new);
        let files = save.baselines();
        assert!(files.len() <= NEWEST_KEPT);
        assert_eq!(baselines.loads, 6 + round);
        sizes.insert(fs::metadata(files.last().unwrap()).unwrap().len());
        let records = runtime()
            .block_on(host.inspect(&id(), |runtime| {
                runtime.replay_log().unwrap().records().len()
            }))
            .unwrap();
        assert_eq!(records, 1);
    }
    assert!(sizes.last().unwrap() - sizes.first().unwrap() < 64);
}

/// A file taken from a live zone: inputs a tick has not applied yet are left out, a session
/// that was there at the baseline keeps its token, one admitted since ends at once, one that
/// left since is gone, and the state is the zone's at its last tick.
#[test]
fn a_file_holds_the_last_tick_and_the_sessions_that_can_continue() {
    let mut world = Played::new(SEED);
    world.play(20, &mut Events::default());
    let known = Known::from(&world.live.checkpoint_replay().unwrap());
    world.log_out("leaver");
    world.join("late", RATS[1], 5, false);
    world.play(20, &mut Events::default());
    let state = world.live.snapshot().unwrap();
    let late = world.bots.pop().unwrap();
    for bot in &mut world.bots {
        let step = ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 0,
        };
        Played::command(&mut world.live, bot, step);
    }
    let log = world.live.replay_log().unwrap();
    let image = image_of(log, &known).unwrap();
    assert_eq!(image.current_tick, state.tick);
    assert!(image.replay.records().len() < log.records().len());
    // Every known session reconnects in here.
    let mut restored = world.restarted(&image);
    assert_eq!(restored.live.snapshot().unwrap(), state);
    assert!(
        restored
            .live
            .reconnect(late.lease.reconnect_token, new_token())
            .is_err()
    );
    for _ in 0..3 {
        restored.live.advance_tick().unwrap();
    }
    let characters = restored
        .live
        .simulation()
        .capture_stored_characters()
        .unwrap();
    let present = |name: &str| {
        characters
            .iter()
            .any(|one| one.record.character_id.as_str() == name)
    };
    assert!(!present("late"), "its character is free for its next login");
    assert!(present("idler"));
}

/// A Necromancer with four skeletons who then raises a fifth minion from a corpse. The live
/// zone allows it, but its snapshot does not restore. Returns the world before the fifth
/// rose, whose history starts at a baseline, and the same world after.
fn unrestorable() -> (Known, Runtime) {
    use mmorpg_core::ability::ids;
    let mut world = Played {
        seed: SEED,
        live: MatchRuntime::new_with_replay_capture(adapter(SEED), GRACE),
        bots: Vec::new(),
    };
    world.join_as(
        8,
        "necromancer",
        RATS[0],
        mmorpg_core::MAX_PLAYER_LEVEL,
        false,
    );
    let cast = |world: &mut Played, ability: mmorpg_core::AbilityId, target| {
        Played::command(
            &mut world.live,
            &mut world.bots[0],
            ZoneCommand::UseAbility {
                ability: ability.get(),
                target,
                facing: None,
            },
        );
    };
    let minions = |world: &Played| {
        world
            .live
            .simulation()
            .zone()
            .snapshot()
            .unwrap()
            .minions
            .len()
    };
    for count in 1..=4 {
        cast(&mut world, ids::RAISE_SKELETON, None);
        // Its cast and its cooldown.
        world.play(600, &mut Events::default());
        assert_eq!(minions(&world), count);
    }
    let known = Known::from(&world.live.checkpoint_replay().unwrap());
    let rat = EntityRef::Creature(mmorpg_core::CreatureId::new(RATS[0]));
    cast(&mut world, ids::CORRUPTION, Some(rat));
    let marked = |world: &Played| {
        let view = world
            .live
            .simulation()
            .zone()
            .snapshot_for_player(1)
            .unwrap();
        view.auras
            .iter()
            .any(|aura| aura.kind == mmorpg_core::AuraKind::Corpse)
    };
    for _ in 0..900 {
        if marked(&world) {
            break;
        }
        world.play(1, &mut Events::default());
    }
    assert!(marked(&world), "the corrupted rat leaves its corpse");
    // Once the global cooldown is over.
    for _ in 0..10 {
        if minions(&world) < 5 {
            cast(&mut world, ids::RAISE_DEAD, None);
            world.play(20, &mut Events::default());
        }
    }
    assert_eq!(minions(&world), 5);
    let state = world.live.snapshot().unwrap();
    assert!(
        check_restores(&id(), &state).is_err(),
        "this state restores now; this test needs another one that does not"
    );
    (known, world.live)
}

/// A live zone can be in a state its own snapshot does not restore from. The older baseline
/// and every input after it stay until it no longer is, so nothing is lost: not by a crash,
/// not by Stop World, not by the start after it.
#[test]
fn a_state_that_does_not_restore_keeps_the_history_that_leads_to_it() {
    let (known, mut live) = unrestorable();
    let state = live.snapshot().unwrap();

    // Killed in that state.
    let killed = image_of(live.replay_log().unwrap(), &known).unwrap();
    // Stopped in that state.
    live.freeze_for_recovery();
    let stopped = live.recovery_image().unwrap();
    for image in [killed, stopped] {
        let save = Save::with(&image);
        let restored = save.start().unwrap();
        assert_eq!(state_of(&restored), state);
        let host = restored.prepared.host();
        let mut baselines = restored.baselines;
        assert_eq!(save.baselines().len(), 1);
        let first = save.baselines().remove(0);
        assert!(stored_image(&first).replay.records().len() > 1);
        save.consume();
        // The host tries to move to a newer baseline and does not.
        for round in 1..=5 {
            baselines.cut_at -= CUT_INTERVAL;
            baselines.store_due(&host, runtime().handle(), Revisions::new);
            assert_eq!(baselines.failures, 0);
            assert_eq!(baselines.refused, 1 + round);
            assert!(save.baselines().contains(&first));
            assert_eq!(save.baselines().len(), (1 + round as usize).min(3));
        }
        drop(baselines);
        assert_eq!(state_of(&save.start().unwrap()), state);
    }
}

/// Should a baseline that does not restore be written all the same, the older file stays
/// and the start falls back to it.
#[test]
fn a_stored_baseline_that_does_not_restore_never_replaces_the_one_before_it() {
    let (image, first) = quiet(10);
    let save = Save::with(&image);
    let restored = save.start().unwrap();
    save.consume();
    let mut baselines = restored.baselines;
    let (_, mut live) = unrestorable();
    let broken = live.checkpoint_replay().unwrap();
    for _ in 0..4 {
        baselines
            .store(&[(id(), broken.clone())].into(), &Revisions::new(), None)
            .unwrap();
        baselines.prune().unwrap();
    }
    assert_eq!(save.baselines().len(), NEWEST_KEPT + 1);
    assert_eq!(state_of(&save.start().unwrap()), first);
}

/// The world and the character store of a killed host, through the real save pass: the
/// store is never ahead of the newest baseline, so every session continues and its record
/// is the world's. A record written after the last baseline that was stored stays.
#[test]
fn a_killed_hosts_characters_and_world_agree() {
    use crate::{DevCharacterService, DevCharacterStorage};
    let (history, expected) = old_save(60);
    let save = Save::with(&history);
    let _entered = runtime().enter();
    let characters = save.0.path().join("characters");
    let start = || {
        let mut storage = DevCharacterStorage::open(&characters).unwrap();
        let restored = save.start_with(&|id| storage.committed(id)).unwrap();
        let state = state_of(&restored);
        storage
            .restore_snapshot(&id(), &state.payload, &restored.ended)
            .unwrap();
        (storage, restored, state)
    };
    let (storage, restored, _) = start();
    let service = DevCharacterService::with_shared_storage(
        restored.prepared.host(),
        Arc::new(std::sync::Mutex::new(storage)),
    )
    .with_baselines(restored.baselines);
    for _ in 0..3 {
        assert!(service.save_all().unwrap().failed.is_empty());
    }
    // Killed: no final save, no bundle, the leases left behind.
    drop(service);
    drop(restored.prepared);
    save.consume();
    let (mut storage, restored, state) = start();
    assert_eq!(state, expected);
    assert!(restored.ended.is_empty(), "every session continues");
    let content = mmorpg_greyhaven::content_for_zone(ZONE);
    let stored = ZoneGameServerAdapter::stored_characters(&state.payload, content).unwrap();
    assert!(stored.len() >= 6 && stored.iter().any(|one| one.parked));
    for one in &stored {
        let (_, record) = storage
            .committed(&one.record.character_id)
            .unwrap()
            .unwrap();
        assert_eq!(record, one.record);
    }

    // Baselines could not be written while a character went on being saved.
    let (key, lease) = storage.leases.iter().next().unwrap();
    let (key, lease) = (key.clone(), lease.clone());
    let mut newer = (storage.committed(&lease.character_id).unwrap().unwrap()).1;
    newer.copper += 7;
    for _ in 0..3 {
        storage.store.commit(&lease, &newer).unwrap();
    }
    drop((storage, restored));
    save.consume();
    let (storage, restored, _) = start();
    assert_eq!(restored.ended.keys().collect::<Vec<_>>(), [&key]);
    let (_, record) = storage.committed(&lease.character_id).unwrap().unwrap();
    assert_eq!(record, newer, "the store's newer record stays");
}
