//! The Core Vale's evidence quests (#1019): Hilda sends a player back to the Wolfrun cart to
//! inspect its cut sacks, bait and Redbrand marker one by one. Inspection is a server-checked
//! intent: out of reach, unknown or unneeded evidence is refused and changes nothing, each
//! objective is credited once, and the credit survives a canonical snapshot and a saved
//! character like any stored quest progress.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CharacterId, CharacterLocation, ErrorCode, EvidenceId, QuestEntry, QuestLog, QuestObjective,
    ZoneCommand, ZoneEvent, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale::{self, quests};
use support::classes;

const GREYHAVEN: ZoneId = ZoneId::new(1);

struct Player {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Player {
    fn send(&mut self, command: ZoneCommand) -> Vec<ZoneEvent> {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
        self.zone.advance_tick().unwrap();
        self.zone.snapshot_for_player(1).unwrap().events
    }

    fn inspect(&mut self, spot: EvidenceId) -> Vec<ZoneEvent> {
        self.send(ZoneCommand::Inspect { spot: spot.get() })
    }

    /// Moves the player's body to stand at `[x, z]`, as walking there would.
    fn stand_at(&mut self, [x, z]: [i32; 2]) {
        let y = self.zone.content().definition().ground_at(x, z) + 90;
        let mut state = self.zone.snapshot().unwrap();
        state.players[0].position = [x as f32, y as f32, z as f32];
        let content = Arc::clone(self.zone.content());
        self.zone = ZoneSimulation::from_snapshot(state, content).unwrap();
        self.zone.advance_tick().unwrap();
    }

    /// Stands beside the evidence's spot, within its reach.
    fn beside_evidence(&mut self, spot: EvidenceId) {
        let at = self.zone.content().evidence_spot(spot).unwrap().at;
        self.stand_at([at[0] + 60, at[2] + 60]);
    }

    fn beside(&mut self, npc: mmorpg_core::NpcId) {
        let [x, z] = self.zone.npc_placement(npc).unwrap().position;
        self.stand_at([x + 150, z + 150]);
    }

    fn log(&self) -> QuestLog {
        self.zone
            .capture_character(1, CharacterId::new("reader").unwrap())
            .unwrap()
            .quests
    }

    fn progress(&self, quest: mmorpg_core::QuestId) -> [u8; mmorpg_core::MAX_QUEST_OBJECTIVES] {
        self.log().entry(quest).unwrap().progress
    }
}

fn refusal(events: &[ZoneEvent]) -> Option<ErrorCode> {
    events.iter().find_map(|event| match event {
        ZoneEvent::Error { code, .. } => Some(*code),
        _ => None,
    })
}

/// A level 3 character with the saved quest `log`, beside the Tanner.
fn reader_with(log: QuestLog) -> Player {
    let mut donor = ZoneSimulation::with_content(GREYHAVEN, greyhaven_vale::content()).unwrap();
    donor.add_player(1).unwrap();
    let mut donor = classes::at_level(donor, 1, 3);
    donor
        .apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 0 })
        .unwrap();
    donor.advance_tick().unwrap();
    let mut record = donor
        .capture_character(1, CharacterId::new("reader").unwrap())
        .unwrap();
    record.quests = log;
    let content = greyhaven_vale::content();
    let [x, z] = content
        .npc(quests::npc_named("Tanner Hilda Brook"))
        .unwrap()
        .position;
    record.location = CharacterLocation {
        zone_id: GREYHAVEN,
        position: [x + 100, 90, z + 100],
        facing: 0,
    };
    let mut zone = ZoneSimulation::with_content(GREYHAVEN, content).unwrap();
    zone.admit_character(1, &record).unwrap();
    zone.advance_tick().unwrap();
    let mut player = Player { zone, sequence: 10 };
    player.beside(quests::npc_named("Tanner Hilda Brook"));
    player
}

/// One who has brought Hilda her sacks back (*The Wolfrun Cart*).
fn reader() -> Player {
    reader_with(QuestLog {
        taught: Default::default(),
        entries: Vec::new(),
        completed: [quests::quest_named("The Wolfrun Cart")].into(),
        outcomes: Default::default(),
    })
}

#[test]
fn reading_the_wolfrun_carts_signs_one_by_one_completes_cut_sacks_red_rags() {
    let mut player = reader();
    // The cart's evidence counts for nobody before the quest: inspecting it is refused.
    player.beside_evidence(quests::spot_named("the cut sacks"));
    assert_eq!(
        refusal(&player.inspect(quests::spot_named("the cut sacks"))),
        Some(ErrorCode::InvalidQuest)
    );

    player.beside(quests::npc_named("Tanner Hilda Brook"));
    let events = player.send(ZoneCommand::AcceptQuest {
        npc: quests::npc_named("Tanner Hilda Brook"),
        quest: quests::quest_named("Cut Sacks, Red Rags").get(),
    });
    assert_eq!(refusal(&events), None, "{events:?}");
    // From the Outpost the cart's sacks are out of reach, and unknown evidence is no target.
    assert_eq!(
        refusal(&player.inspect(quests::spot_named("the cut sacks"))),
        Some(ErrorCode::OutOfRange)
    );
    assert_eq!(
        refusal(&player.inspect(EvidenceId::new(999))),
        Some(ErrorCode::InvalidTarget)
    );
    assert_eq!(
        player.progress(quests::quest_named("Cut Sacks, Red Rags")),
        [0, 0, 0]
    );

    // At the sacks, inspecting them credits only their objective, once.
    player.beside_evidence(quests::spot_named("the cut sacks"));
    let events = player.inspect(quests::spot_named("the cut sacks"));
    assert!(
        events.contains(&ZoneEvent::QuestProgress {
            quest: quests::quest_named("Cut Sacks, Red Rags"),
            objective: 0,
            count: 1,
        }),
        "{events:?}"
    );
    assert_eq!(
        player.progress(quests::quest_named("Cut Sacks, Red Rags")),
        [1, 0, 0]
    );
    assert_eq!(
        refusal(&player.inspect(quests::spot_named("the cut sacks"))),
        Some(ErrorCode::InvalidQuest)
    );
    assert_eq!(
        player.progress(quests::quest_named("Cut Sacks, Red Rags")),
        [1, 0, 0]
    );

    // The credit is stored progress: a canonical snapshot and a saved character carry it.
    let state = player.zone.snapshot().unwrap();
    let content = Arc::clone(player.zone.content());
    player.zone = ZoneSimulation::from_snapshot(state, content).unwrap();
    assert_eq!(
        player.progress(quests::quest_named("Cut Sacks, Red Rags")),
        [1, 0, 0]
    );
    let mut player = reader_with(player.log());
    assert_eq!(
        player.progress(quests::quest_named("Cut Sacks, Red Rags")),
        [1, 0, 0]
    );

    for (index, spot) in [
        (1, quests::spot_named("the bait rack")),
        (2, quests::spot_named("the red-ragged marker")),
    ] {
        player.beside_evidence(spot);
        let events = player.inspect(spot);
        assert_eq!(refusal(&events), None, "{events:?}");
        assert_eq!(
            player.progress(quests::quest_named("Cut Sacks, Red Rags"))[index],
            1
        );
    }

    player.beside(quests::npc_named("Tanner Hilda Brook"));
    let events = player.send(ZoneCommand::CompleteQuest {
        npc: quests::npc_named("Tanner Hilda Brook"),
        quest: quests::quest_named("Cut Sacks, Red Rags").get(),
        choice: 0,
    });
    assert_eq!(refusal(&events), None, "{events:?}");
    let log = player.log();
    assert!(
        log.completed
            .contains(&quests::quest_named("Cut Sacks, Red Rags")),
        "{log:?}"
    );
    // Hilda's two leads open: the bait's trail and her ledger.
    for quest in [
        quests::quest_named("The Bait Trail"),
        quests::quest_named("The Tanner's Ledger"),
    ] {
        let events = player.send(ZoneCommand::AcceptQuest {
            npc: quests::npc_named("Tanner Hilda Brook"),
            quest: quest.get(),
        });
        assert_eq!(refusal(&events), None, "{events:?}");
    }
    assert_eq!(
        player.log().entries,
        [
            QuestEntry {
                quest: quests::quest_named("The Bait Trail"),
                progress: [0, 0, 0],
            },
            QuestEntry {
                quest: quests::quest_named("The Tanner's Ledger"),
                progress: [0, 0, 0],
            },
        ]
    );
}

/// The ledger quest mixes evidence with a talk: Hilda's ledger at her stall, Osric at Millbrook
/// and the tally on his delivery crates, then back to Hilda.
#[test]
fn the_tanners_ledger_is_read_at_both_ends_of_the_millbrook_road() {
    let mut player = reader_with(QuestLog {
        taught: Default::default(),
        entries: vec![QuestEntry {
            quest: quests::quest_named("The Tanner's Ledger"),
            progress: [0, 0, 0],
        }],
        completed: [
            quests::quest_named("The Wolfrun Cart"),
            quests::quest_named("Cut Sacks, Red Rags"),
        ]
        .into(),
        outcomes: Default::default(),
    });
    player.beside_evidence(quests::spot_named("Hilda's ledger"));
    assert_eq!(
        refusal(&player.inspect(quests::spot_named("Hilda's ledger"))),
        None
    );
    player.beside(quests::npc_named("Farmer Osric Mill"));
    player.beside_evidence(quests::spot_named("Millbrook's delivery tally"));
    assert_eq!(
        refusal(&player.inspect(quests::spot_named("Millbrook's delivery tally"))),
        None
    );
    assert_eq!(
        player.progress(quests::quest_named("The Tanner's Ledger")),
        [1, 1, 1]
    );
    player.beside(quests::npc_named("Tanner Hilda Brook"));
    let events = player.send(ZoneCommand::CompleteQuest {
        npc: quests::npc_named("Tanner Hilda Brook"),
        quest: quests::quest_named("The Tanner's Ledger").get(),
        choice: 0,
    });
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(
        player
            .log()
            .is_completed(quests::quest_named("The Tanner's Ledger"))
    );
}

/// Every evidence spot a quest names is drawn: the world dressing places art within a metre of
/// it, standing on the ground there, so both clients show what the player inspects.
#[test]
fn every_evidence_spot_has_its_art_and_its_quest() {
    #[derive(serde::Deserialize)]
    struct Placement {
        id: String,
        position: [i32; 3],
    }
    #[derive(serde::Deserialize)]
    struct Dressing {
        placements: Vec<Placement>,
    }
    let placements: Vec<Placement> = [
        include_str!("../../../../content/greyhaven/dressing/wolfrun-cart.json"),
        include_str!("../../../../content/greyhaven/dressing/evidence.json"),
    ]
    .into_iter()
    .flat_map(|source| serde_json::from_str::<Dressing>(source).unwrap().placements)
    // Where the adopted terrain refinements stand the art (#1598: Greyhaven ground 4 moves the
    // drowned inscription's stone 4 m in with the shrine plaza's east edge, and its spot with
    // it), as both clients place it.
    .map(|mut placement| {
        if let Some(by) = greyhaven_vale::world_changes::moved_dressing(&placement.id) {
            placement.position = [0, 1, 2].map(|axis| placement.position[axis] + by[axis]);
        }
        placement
    })
    .collect();
    let content = greyhaven_vale::content();
    // The 32 quests before #1019, slice 1's three evidence quests, slice 2's seven (35, 37–42)
    // the first delivery, *The Last Sack* (43, #1077), slice 3a's farm defence (44–46), slice 3b's
    // shrine and ledger (47–50), slice 4a's farmland stories (51, 52, 54, 56–58), slice 4b's
    // flock (53, 55), slice 4c's missing family and granary (59–62), slice 5a's ring and
    // barrow (63–66), slice 5b's debt and Downs road (67–70), slice 6a's village and river (71,
    // 72, 74, 75, 77), slice 6b's crossings under threat (73, 76, 78, 79) and slice 7's Westmere
    // Tarn (80–86).
    assert_eq!(content.quests().len(), 91);
    assert_eq!(content.evidence().len(), 42);
    // The top of the climbable dressing rock a spot stands on (#1019, Westmere's lookout rock),
    // or the ground.
    let climbable: Vec<u32> = greyhaven_vale::fort::dressing_grips()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let rocks = greyhaven_vale::fort::dressing_meshes();
    let floor = |at: [i32; 3]| {
        rocks
            .iter()
            .filter(|mesh| climbable.contains(&mesh.id))
            .filter(|mesh| {
                let (dx, dz) = (mesh.position[0] - at[0], mesh.position[2] - at[2]);
                f64::from(dx).hypot(f64::from(dz)) <= 150.0
            })
            .map(|mesh| mesh.position[1] + mesh.vertices.iter().map(|v| v[1]).max().unwrap_or(0))
            .max()
            .unwrap_or_else(|| content.definition().ground_at(at[0], at[2]))
    };
    for spot in content.evidence() {
        let art = placements.iter().find(|placement| {
            let (dx, dz) = (
                f64::from(placement.position[0] - spot.at[0]),
                f64::from(placement.position[2] - spot.at[2]),
            );
            dx.hypot(dz) <= 100.0
        });
        // A hidden spot (#1019) has no art to give it away; the quest log's directions find it.
        assert_eq!(
            art.is_some(),
            !spot.hidden(),
            "{}: art within 1 m only when in plain sight",
            spot.name
        );
        let ground = floor(spot.at);
        assert!(
            (spot.at[1] - ground).abs() <= 50,
            "{} ({:?}) floats off the ground at {ground}",
            spot.name,
            art.map(|art| &art.id)
        );
        // A lure's casting stake (#1019) is cast at with a quest's supplied bait instead.
        let named = content.lure(spot.id).is_some()
            || content.quests().iter().any(|quest| {
                quest.objectives.iter().any(|objective| match *objective {
                    QuestObjective::Inspect { spot: named }
                    | QuestObjective::Transcribe { spot: named, .. }
                    | QuestObjective::Lay { spot: named, .. } => named == spot.id,
                    _ => false,
                })
            });
        assert!(
            named,
            "{}: no quest inspects, transcribes, lays or casts at it",
            spot.name
        );
    }
}
