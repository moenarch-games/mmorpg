//! Westmere Tarn (#1019, slice 7): Brann's cut and bitten nets inspected (80), the bitten net's
//! weight found on the tarn's deep bed only by diving (81), Old Tarnjaw raised by Brann's lure at
//! the beck's mouth and killed (82), the Crown Track sketched on the climbed lookout rock's crown
//! (83), Dunn the angler tracked and led home (84), Drifter Ivo's lead heard only by those the
//! hunters trust or their friends, with the stash found without him too (85), and the lodge held
//! through a night, kept only after dusk, then its nets mended (86).
//!
//! Every step is a server-checked command or the zone's own tick; refusals change nothing, each
//! objective is credited once, and every `stand_at` restores the zone from its canonical snapshot,
//! so recovery carries the lure's risen creature, the escort and the lodge's raid state.
use crate::support::{arena, classes};

use std::collections::BTreeMap;
use std::sync::Arc;

use mmorpg_core::{
    CharacterId, CharacterLocation, CreatureLife, EntityRef, ErrorCode, EvidenceId, ItemId, NpcId,
    PartyMember, PartyRoster, PartyState, QuestId, QuestLog, RaidNotice, ZoneCommand, ZoneEvent,
    ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale::{self, quests, settlements, westmere};
use mmorpg_greyhaven::incidents::raid as tuning;

const GREYHAVEN: ZoneId = ZoneId::new(1);
const WARDEN: u8 = 0;
const BRANN: NpcId = quests::FISHER;
const DUNN: NpcId = westmere::ANGLER_DUNN;
const IVO: NpcId = westmere::DRIFTER_IVO;
/// The lodge is the content's third raid site, after Millbrook's barn and Ena's granary.
const LODGE_SITE: usize = 2;

struct World {
    zone: ZoneSimulation,
    sequences: BTreeMap<u32, u32>,
}

impl World {
    /// Wardens `(player, turned-in quests)` admitted at level 6 beside the Marshal.
    fn new(characters: &[(u32, Vec<QuestId>)]) -> Self {
        let content = greyhaven_vale::content();
        let mut zone = ZoneSimulation::with_content(GREYHAVEN, Arc::clone(&content)).unwrap();
        for (player, completed) in characters {
            let mut donor = ZoneSimulation::with_content(GREYHAVEN, Arc::clone(&content)).unwrap();
            donor.add_player(*player).unwrap();
            let mut donor = classes::at_level(donor, *player, 6);
            donor
                .apply_command(
                    *player,
                    1,
                    ZoneCommand::ChooseClass {
                        class: WARDEN,
                        sex: 0,
                    },
                )
                .unwrap();
            donor.advance_tick().unwrap();
            let mut record = donor.capture_character(*player, id(*player)).unwrap();
            record.quests = QuestLog {
                completed: completed.iter().copied().collect(),
                ..QuestLog::default()
            };
            let [x, z] = content
                .npc(quests::npc_named("Marshal Elden Greywatch"))
                .unwrap()
                .position;
            record.location = CharacterLocation {
                zone_id: GREYHAVEN,
                position: [x + 100, 90, z + 100],
                facing: 0,
            };
            zone.admit_character(*player, &record).unwrap();
        }
        zone.advance_tick().unwrap();
        Self {
            zone,
            sequences: characters.iter().map(|c| (c.0, 10)).collect(),
        }
    }

    fn send(&mut self, player: u32, command: ZoneCommand) -> Vec<ZoneEvent> {
        let sequence = self.sequences.entry(player).or_default();
        *sequence += 1;
        self.zone.apply_command(player, *sequence, command).unwrap();
        self.zone.advance_tick().unwrap();
        self.zone.snapshot_for_player(player).unwrap().events
    }

    fn accept(&mut self, player: u32, quest: QuestId) {
        self.beside(player, BRANN);
        let events = self.send(
            player,
            ZoneCommand::AcceptQuest {
                npc: BRANN,
                quest: quest.get(),
            },
        );
        assert_eq!(refusal(&events), None, "accepting {quest:?}: {events:?}");
    }

    fn turn_in(&mut self, player: u32, quest: QuestId) {
        self.beside(player, BRANN);
        let events = self.send(
            player,
            ZoneCommand::CompleteQuest {
                npc: BRANN,
                quest: quest.get(),
                choice: 0,
            },
        );
        assert_eq!(refusal(&events), None, "turning in {quest:?}: {events:?}");
        assert!(self.log(player).is_completed(quest));
    }

    fn restore(&mut self, change: impl FnOnce(&mut mmorpg_core::CanonicalZoneSnapshot)) {
        let mut state = self.zone.snapshot().unwrap();
        change(&mut state);
        let content = Arc::clone(self.zone.content());
        self.zone = ZoneSimulation::from_snapshot(state, content).unwrap();
    }

    /// Moves `player`'s body to have its feet at `[x, feet, z]` and advances a tick.
    fn place(&mut self, player: u32, [x, feet, z]: [i32; 3]) {
        self.restore(|state| {
            let record = state
                .players
                .iter_mut()
                .find(|record| record.player_id == player)
                .unwrap();
            record.position = [x as f32, (feet + 90) as f32, z as f32];
            record.velocity = [0.0; 3];
        });
        self.zone.advance_tick().unwrap();
    }

    /// Moves `player`'s body to stand on the ground at `[x, z]` and advances a tick.
    fn stand_at(&mut self, player: u32, [x, z]: [i32; 2]) {
        let feet = self.zone.content().definition().ground_at(x, z);
        self.place(player, [x, feet, z]);
    }

    fn beside(&mut self, player: u32, npc: NpcId) {
        let [x, z] = self.zone.npc_placement(npc).unwrap().position;
        self.stand_at(player, [x + 100, z + 100]);
    }

    fn act(&mut self, player: u32, npc: NpcId) -> Vec<ZoneEvent> {
        self.beside(player, npc);
        self.send(player, ZoneCommand::QuestAction { npc })
    }

    fn spot(&self, spot: EvidenceId) -> [i32; 3] {
        self.zone.content().evidence_spot(spot).unwrap().at
    }

    fn inspect(&mut self, player: u32, spot: EvidenceId) -> Vec<ZoneEvent> {
        let at = self.spot(spot);
        self.stand_at(player, [at[0], at[2]]);
        self.send(player, ZoneCommand::Inspect { spot: spot.get() })
    }

    fn log(&self, player: u32) -> QuestLog {
        self.zone
            .capture_character(player, id(player))
            .unwrap()
            .quests
    }

    fn progress(&self, player: u32, quest: QuestId) -> Vec<u8> {
        let objectives = self.zone.content().quest(quest).unwrap().objectives.len();
        self.log(player).entry(quest).unwrap().progress[..objectives].to_vec()
    }

    fn carries(&self, player: u32, item: ItemId) -> u32 {
        self.zone
            .capture_character(player, id(player))
            .unwrap()
            .inventory
            .count(item)
    }

    fn creature(&self) -> mmorpg_core::CanonicalCreatureSnapshot {
        self.zone
            .snapshot()
            .unwrap()
            .creatures
            .into_iter()
            .find(|record| record.creature_id == westmere::TARNJAW)
            .unwrap()
    }

    fn party(&mut self, members: &[u32]) {
        let state = PartyState {
            revision: 5,
            roster: Some(PartyRoster {
                party: 42,
                version: 1,
                members: members
                    .iter()
                    .map(|&player| PartyMember {
                        name: format!("Member {player}"),
                        player: Some(player),
                        online: true,
                    })
                    .collect(),
            }),
            invite: None,
        };
        for &player in members {
            assert!(self.zone.apply_party_state(player, state.clone()).unwrap());
        }
    }
}

fn id(player: u32) -> CharacterId {
    CharacterId::new(format!("westmere-{player}")).unwrap()
}

fn refusal(events: &[ZoneEvent]) -> Option<ErrorCode> {
    events.iter().find_map(|event| match event {
        ZoneEvent::Error { code, .. } => Some(*code),
        _ => None,
    })
}

/// Quests 1 to 32 (the opening, the region and the hamlets, *Southwood Hunt* among them) turned
/// in, and `extra`.
fn region_done(extra: &[u32]) -> Vec<QuestId> {
    (1..=32)
        .chain(extra.iter().copied())
        .map(QuestId::new)
        .collect()
}

#[test]
fn westmeres_spots_and_people_stand_where_authored() {
    let content = greyhaven_vale::content();
    let ground = |at: [i32; 3]| content.definition().ground_at(at[0], at[2]);
    let tarn = content
        .waters()
        .iter()
        .find(|water| water.name.contains("Westmere"))
        .unwrap();
    // The weight lies deeper than a floating swimmer's feet reach, so only a dive finds it.
    let bed = content
        .evidence_spot(quests::spot_named("the tarn's deep bed"))
        .unwrap();
    assert!(bed.hidden());
    assert!((bed.at[1] - ground(bed.at)).abs() <= 50);
    let floating = tarn.surface - mmorpg_core::water::FLOAT_DEPTH_UNITS;
    assert!(floating - bed.at[1] > mmorpg_core::EVIDENCE_HEIGHT_UNITS);
    // The lookout rock's crown is on its generated rock, out of reach from the ground round it,
    // and the rock climbs.
    let crown = content
        .evidence_spot(quests::spot_named("the lookout rock's crown"))
        .unwrap();
    assert!(crown.at[1] - ground(crown.at) > 2 * mmorpg_core::EVIDENCE_HEIGHT_UNITS);
    let rock = greyhaven_vale::fort::dressing_meshes()
        .into_iter()
        .find(|mesh| mesh.id == 65_270)
        .unwrap();
    let top = rock.vertices.iter().map(|v| v[1]).max().unwrap() + rock.position[1];
    assert!(
        (crown.at[1] - top).abs() <= 50,
        "crown {crown:?}, rock top {top}"
    );
    assert!(greyhaven_vale::fort::dressing_grips().contains(&(65_270, mmorpg_core::Grip::Rock)));
    // The lodge's hall is the raid site's objective.
    assert_eq!(
        settlements::building(westmere::LODGE),
        Some(settlements::Building::House)
    );
    // The new items are worth nothing to a vendor.
    for item in [
        quests::item_named("Brann's Net Weight"),
        quests::TARN_LURE,
        quests::item_named("Crown Track Sketch"),
        quests::item_named("Netcutter's Hook"),
    ] {
        assert_eq!(
            mmorpg_greyhaven::item_value(item).map(|value| value.category),
            Some(mmorpg_core::ItemCategory::Quest)
        );
    }
}

#[test]
fn brann_s_nets_are_read_and_their_weight_found_only_by_diving() {
    let mut world = World::new(&[(1, region_done(&[]))]);
    world.accept(1, quests::quest_named("Brann's Torn Nets"));
    for spot in [
        quests::spot_named("the cut net on the drying frame"),
        quests::spot_named("the bitten net on Brann's stake"),
    ] {
        let events = world.inspect(1, spot);
        assert_eq!(refusal(&events), None, "{events:?}");
    }
    assert_eq!(
        world.progress(1, quests::quest_named("Brann's Torn Nets")),
        vec![1, 1]
    );
    // Once only: a second look is no longer needed.
    assert_eq!(
        refusal(&world.inspect(1, quests::spot_named("the cut net on the drying frame"))),
        Some(ErrorCode::InvalidQuest)
    );
    world.turn_in(1, quests::quest_named("Brann's Torn Nets"));

    world.accept(1, quests::quest_named("The Weight Beneath"));
    let bed = world.spot(quests::spot_named("the tarn's deep bed"));
    // Floating at the surface over it is too far up.
    let surface = world
        .zone
        .content()
        .waters()
        .iter()
        .find(|water| water.contains(bed[0], bed[2]))
        .unwrap()
        .surface;
    world.place(
        1,
        [
            bed[0],
            surface - mmorpg_core::water::FLOAT_DEPTH_UNITS,
            bed[2],
        ],
    );
    let events = world.send(1, ZoneCommand::Inspect { spot: 37 });
    assert_eq!(refusal(&events), Some(ErrorCode::OutOfRange));
    assert_eq!(
        world.carries(1, quests::item_named("Brann's Net Weight")),
        0
    );
    // Down on the bed it is found.
    let events = world.inspect(1, quests::spot_named("the tarn's deep bed"));
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(
        world.carries(1, quests::item_named("Brann's Net Weight")),
        1
    );
    world.turn_in(1, quests::quest_named("The Weight Beneath"));
    assert_eq!(
        world.carries(1, quests::item_named("Brann's Net Weight")),
        0
    );
}

#[test]
fn brann_s_lure_raises_old_tarnjaw_whose_kill_completes_something_in_the_deep() {
    let mut world = World::new(&[(1, region_done(&[80, 81])), (2, region_done(&[]))]);
    // Reserved: it is out of the world until the bait raises it.
    assert_ne!(world.creature().life, CreatureLife::Alive);
    // No lure, no cast.
    assert_eq!(
        refusal(&world.inspect(2, quests::BECK_MOUTH_STAKE)),
        Some(ErrorCode::MissingMaterials)
    );
    world.accept(1, quests::quest_named("Something in the Deep"));
    assert_eq!(world.carries(1, quests::TARN_LURE), 1);
    world.send(1, ZoneCommand::SetWeaponDrawn(false));
    let events = world.inspect(1, quests::BECK_MOUTH_STAKE);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(world.zone.lure(quests::BECK_MOUTH_STAKE).is_some());
    // It rises and goes for the caster; the lure stays in the bag for a later cast.
    assert_eq!(world.creature().life, CreatureLife::Alive);
    assert_eq!(world.carries(1, quests::TARN_LURE), 1);
    for _ in 0..200 {
        world.zone.advance_tick().unwrap();
    }
    // Nearly beaten, it falls to the player's blows; the kill is the quest's.
    world.restore(|state| {
        state
            .creatures
            .iter_mut()
            .find(|record| record.creature_id == westmere::TARNJAW)
            .unwrap()
            .health = 1;
    });
    let at = world.creature().position;
    world.stand_at(1, [at[0].round() as i32 + 120, at[2].round() as i32]);
    let target = EntityRef::Creature(westmere::TARNJAW);
    world.send(1, ZoneCommand::SelectTarget(Some(target)));
    for _ in 0..600 {
        if world.creature().life != CreatureLife::Alive {
            break;
        }
        match arena::swing_at(&world.zone, 1, target) {
            Some(swing) => {
                world.send(1, swing);
            }
            None => world.zone.advance_tick().unwrap(),
        }
    }
    assert_ne!(world.creature().life, CreatureLife::Alive);
    assert_eq!(
        world.progress(1, quests::quest_named("Something in the Deep")),
        vec![1]
    );
    world.send(1, ZoneCommand::SetWeaponDrawn(false));
    world.turn_in(1, quests::quest_named("Something in the Deep"));
    // It never rises again on its own.
    for _ in 0..u64::from(mmorpg_core::long_ticks_from_ms(120_000)) + 100 {
        world.zone.advance_tick().unwrap();
    }
    assert_ne!(world.creature().life, CreatureLife::Alive);
}

#[test]
fn the_crown_track_is_sketched_only_on_the_climbed_rock_s_crown() {
    let mut world = World::new(&[(1, region_done(&[]))]);
    world.accept(1, quests::quest_named("The Crown Track"));
    let crown = world.spot(quests::spot_named("the lookout rock's crown"));
    // At the rock's foot the crown is out of reach.
    world.stand_at(1, [crown[0] + 450, crown[2] + 300]);
    let events = world.send(1, ZoneCommand::Inspect { spot: 39 });
    assert_eq!(refusal(&events), Some(ErrorCode::OutOfRange));
    assert_eq!(
        world.carries(1, quests::item_named("Crown Track Sketch")),
        0
    );
    // Up on its crown the sketch is made.
    world.place(1, crown);
    let events = world.send(1, ZoneCommand::Inspect { spot: 39 });
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(
        world.carries(1, quests::item_named("Crown Track Sketch")),
        1
    );
    world.turn_in(1, quests::quest_named("The Crown Track"));
    assert_eq!(
        world.carries(1, quests::item_named("Crown Track Sketch")),
        0
    );
}

#[test]
fn the_lost_angler_is_tracked_then_led_home_to_the_lodge() {
    let mut world = World::new(&[(1, region_done(&[]))]);
    world.accept(1, quests::quest_named("The Lost Angler"));
    // He will not come before his trail is followed.
    assert_eq!(refusal(&world.act(1, DUNN)), Some(ErrorCode::InvalidQuest));
    for spot in [
        quests::spot_named("Dunn's creel on the north shore"),
        quests::spot_named("a cold fire up the beck's east side"),
    ] {
        let events = world.inspect(1, spot);
        assert_eq!(refusal(&events), None, "{events:?}");
    }
    let events = world.act(1, DUNN);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(world.zone.escort(DUNN).is_some());
    // Down through the woods east of the tarn, clear of the water, into the lodge's yard.
    let path = [
        [-77_500, -21_900],
        [-75_000, -12_000],
        [-72_000, -4_000],
        [-68_500, 2_800],
        [-66_500, 5_500],
    ];
    for leg in path.windows(2) {
        let (from, to) = (leg[0], leg[1]);
        let length = f64::from(to[0] - from[0]).hypot(f64::from(to[1] - from[1]));
        let strides = (length / 400.0).ceil() as i32;
        for stride in 1..=strides {
            world.stand_at(
                1,
                [
                    from[0] + (to[0] - from[0]) * stride / strides,
                    from[1] + (to[1] - from[1]) * stride / strides,
                ],
            );
            for _ in 0..200 {
                world.zone.advance_tick().unwrap();
            }
            if world.progress(1, quests::quest_named("The Lost Angler"))[2] == 1 {
                break;
            }
            assert!(world.zone.escort(DUNN).is_some(), "Dunn lost at {to:?}");
        }
    }
    for _ in 0..600 {
        world.zone.advance_tick().unwrap();
    }
    assert_eq!(
        world.progress(1, quests::quest_named("The Lost Angler")),
        vec![1, 1, 1]
    );
    world.turn_in(1, quests::quest_named("The Lost Angler"));
}

#[test]
fn ivo_tells_only_those_the_hunters_trust_and_the_stash_is_found_without_him_too() {
    // 1 hunted with Edric (Southwood Hunt, 24); 2 and 3 never did, and 3 is in 1's party.
    let stranger = || {
        (1..=32)
            .filter(|quest| *quest != 24)
            .chain([80])
            .map(QuestId::new)
            .collect::<Vec<_>>()
    };
    let mut world = World::new(&[(1, region_done(&[80])), (2, stranger()), (3, stranger())]);
    for player in 1..=3 {
        world.accept(player, quests::quest_named("A Familiar Face"));
    }
    // A stranger, whatever the class, is refused.
    assert_eq!(refusal(&world.act(2, IVO)), Some(ErrorCode::Distrusted));
    assert_eq!(
        world.progress(2, quests::quest_named("A Familiar Face")),
        vec![0, 0]
    );
    // The hunters' word is enough.
    let events = world.act(1, IVO);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(
        world.progress(1, quests::quest_named("A Familiar Face")),
        vec![1, 0]
    );
    // A trusted party mate beside Ivo speaks for 3.
    world.party(&[1, 3]);
    world.beside(1, IVO);
    let events = world.act(3, IVO);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(
        world.progress(3, quests::quest_named("A Familiar Face")),
        vec![1, 0]
    );
    // 2 finds the stash without the lead: the find completes the lead with it.
    let events = world.inspect(2, quests::spot_named("the net-cutters' stash"));
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.carries(2, quests::item_named("Netcutter's Hook")), 1);
    // The log stores the lead; the find is the hook in the bag.
    assert_eq!(
        world.progress(2, quests::quest_named("A Familiar Face")),
        vec![1, 0]
    );
    world.turn_in(2, quests::quest_named("A Familiar Face"));
    // 1 follows the lead to it.
    let events = world.inspect(1, quests::spot_named("the net-cutters' stash"));
    assert_eq!(refusal(&events), None, "{events:?}");
    world.turn_in(1, quests::quest_named("A Familiar Face"));
}

#[test]
fn the_tarns_quiet_night_is_kept_only_after_dusk_then_the_nets_are_mended() {
    let mut world = World::new(&[(1, region_done(&[80, 85]))]);
    world.accept(1, quests::quest_named("The Tarn's Quiet Night"));
    // A new zone starts at 08:00: Brann keeps watch only after dusk.
    assert!(!mmorpg_core::is_night(mmorpg_core::time_of_day(
        world.zone.current_tick()
    )));
    assert_eq!(refusal(&world.act(1, BRANN)), Some(ErrorCode::NotNight));
    assert!(world.zone.raid_at(LODGE_SITE).unwrap().active.is_none());
    // After dusk the watch starts.
    let dusk = u64::from(mmorpg_core::DUSK - mmorpg_core::ZONE_START_TIME) + 10;
    world.restore(|state| state.tick = dusk);
    let events = world.act(1, BRANN);
    assert_eq!(refusal(&events), None, "{events:?}");
    let incident = world
        .zone
        .raid_at(LODGE_SITE)
        .unwrap()
        .active
        .clone()
        .unwrap();
    assert_eq!(incident.civilians, vec![westmere::HAND_HEALTH; 2]);
    // The lodge's last phase ends with one hand standing: it held.
    let tick = world.zone.current_tick();
    world.restore(|state| {
        let incident = state.site_raids[LODGE_SITE - 1].active.as_mut().unwrap();
        incident.phase = tuning().phases;
        incident.scaled_for = vec![1; usize::from(tuning().phases)];
        incident.phase_started = tick + 1 - u64::from(tuning().phase_ticks);
        incident.participants = vec![1];
        incident.civilians = vec![westmere::HAND_HEALTH, 0];
        state.site_raids[LODGE_SITE - 1].damage = 0;
    });
    world.zone.advance_tick().unwrap();
    let events = world.zone.snapshot_for_player(1).unwrap().events;
    assert!(
        events.iter().any(|event| matches!(
            event,
            ZoneEvent::Raid {
                notice: RaidNotice::Stood
            }
        )),
        "{events:?}"
    );
    assert_eq!(
        world.progress(1, quests::quest_named("The Tarn's Quiet Night")),
        vec![1, 0]
    );
    // The drying nets are mended afterwards.
    world.stand_at(1, [-69_950, 4_000]);
    let events = world.send(1, ZoneCommand::RaidAid { task: 0 });
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(
        world.progress(1, quests::quest_named("The Tarn's Quiet Night")),
        vec![1, 1]
    );
    world.turn_in(1, quests::quest_named("The Tarn's Quiet Night"));
}
