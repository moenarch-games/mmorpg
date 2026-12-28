//! Shepherd Lise's flock (#1019, slice 4b): her missing ewe tracked by its wool and hoofprints and
//! driven into her fold (53), and a night watch over the fold with bait and a snare laid at its
//! hedges (55).
//!
//! Every step is a server-checked command or tick; each objective is credited once, and every
//! `stand_at` restores the zone from its canonical snapshot, so recovery carries the driven stray
//! and the running watch.
use super::quest_world::{World, refusal, region_done};
use crate::support::creature;

use mmorpg_core::{
    EntityKind, ErrorCode, EvidenceId, ItemId, NpcId, QuestId, StrayState, ZoneCommand,
};
use mmorpg_greyhaven::greyhaven_vale::{flock, quests};

const LISE: NpcId = flock::SHEPHERD_LISE;
const EWE: NpcId = flock::STRAY_EWE;
fn mutton_item() -> ItemId {
    quests::item_named("Tainted Mutton")
}
fn snare_item() -> ItemId {
    quests::item_named("Wolf Snare")
}
const WOOL: EvidenceId = EvidenceId::new(14);
const HOOFPRINTS: EvidenceId = EvidenceId::new(15);
const BAIT_GAP: EvidenceId = EvidenceId::new(16);
const SNARE_GAP: EvidenceId = EvidenceId::new(17);
fn missing_ewe_quest() -> QuestId {
    quests::quest_named("The Missing Ewe")
}
fn hedges_quest() -> QuestId {
    quests::quest_named("The Hedges at Dusk")
}

impl World {
    /// The wolves' records before any watch, reserved off the world.
    fn prowlers(&self) -> Vec<mmorpg_core::CanonicalCreatureSnapshot> {
        flock::PROWLERS
            .iter()
            .map(|&wolf| creature(&self.zone, wolf))
            .collect()
    }

    fn ewe_at(&self) -> [i32; 2] {
        self.zone.npc_placement(EWE).unwrap().position
    }

    /// Drives the ewe toward `+z` from 3 m behind it for at most `rounds` half-seconds, until it
    /// is penned; whether it was.
    fn drive_south(&mut self, player: u32, rounds: usize) -> bool {
        for _ in 0..rounds {
            let [x, z] = self.ewe_at();
            self.stand_at(player, [x, z - 300]);
            for _ in 0..30 {
                self.zone.advance_tick().unwrap();
            }
            if self
                .zone
                .stray(EWE)
                .is_some_and(|stray| stray.rests_until > 0)
            {
                return true;
            }
        }
        false
    }

    /// Lays the bait and the snare, then starts the watch at Lise.
    fn start_watch(&mut self, player: u32) {
        assert_eq!(refusal(&self.inspect(player, BAIT_GAP)), None);
        assert_eq!(refusal(&self.inspect(player, SNARE_GAP)), None);
        self.beside(player, LISE);
        let events = self.send(player, ZoneCommand::QuestAction { npc: LISE });
        assert_eq!(refusal(&events), None, "{events:?}");
        assert!(self.zone.watch().is_some());
    }

    /// Every wolf of the running watch stood and lies dead or gone; the next tick ends it.
    fn slay_prowlers(&mut self, reserved: &[mmorpg_core::CanonicalCreatureSnapshot]) {
        self.restore(|state| {
            state.watch.as_mut().unwrap().stood = 0b1111;
            for record in &mut state.creatures {
                if let Some(gone) = reserved
                    .iter()
                    .find(|gone| gone.creature_id == record.creature_id)
                {
                    *record = gone.clone();
                }
            }
        });
        self.zone.advance_tick().unwrap();
        assert!(self.zone.watch().unwrap().recovers_at > 0);
    }

    /// The projected health of sheep `npc` as `player` sees it.
    fn sheep_health(&self, player: u32, npc: NpcId) -> Option<u8> {
        self.zone
            .snapshot_for_player(player)
            .unwrap()
            .entities
            .iter()
            .find(|entity| entity.kind == EntityKind::Npc && entity.id == npc.get())
            .map(|entity| entity.health_percent)
    }
}

#[test]
fn the_missing_ewe_is_tracked_by_its_trail_and_driven_into_the_fold() {
    let mut world = World::new(&[(1, region_done(&[]))]);
    world.accept(1, LISE, missing_ewe_quest());
    assert_eq!(refusal(&world.inspect(1, WOOL)), None);
    assert_eq!(refusal(&world.inspect(1, HOOFPRINTS)), None);
    assert_eq!(world.progress(1, missing_ewe_quest()), vec![1, 1, 0]);
    // At her post she shies south from a player north of her.
    let post = world.ewe_at();
    world.stand_at(1, [post[0], post[1] - 300]);
    for _ in 0..30 {
        world.zone.advance_tick().unwrap();
    }
    let moved = world.ewe_at();
    assert!(moved[1] > post[1] + 100, "{post:?} -> {moved:?}");
    assert_eq!(world.zone.stray(EWE).unwrap().driver, Some(1));
    // Driven down the hamlet's east side from above the fold, she ends in it.
    world.restore(|state| {
        state.strays = vec![StrayState {
            npc: EWE,
            position: [15_000, 44_600],
            facing: 0,
            velocity: [0, 0],
            driver: None,
            still: 0,
            rests_until: 0,
        }];
    });
    assert!(
        world.drive_south(1, 40),
        "ewe stopped at {:?}",
        world.ewe_at()
    );
    let (min, max) = flock::FOLD;
    let penned = world.ewe_at();
    assert!((min[0]..=max[0]).contains(&penned[0]) && (min[1]..=max[1]).contains(&penned[1]));
    assert_eq!(world.progress(1, missing_ewe_quest()), vec![1, 1, 1]);
    // Penned, she no longer shies, and Lise takes the news.
    let [x, z] = penned;
    world.stand_at(1, [x, z - 200]);
    assert_eq!(world.ewe_at(), penned);
    let events = world.turn_in(1, LISE, missing_ewe_quest(), 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    // After her rest she slips out to where she was found, for the next shepherd's helper.
    let tick = world.zone.current_tick();
    world.restore(|state| state.strays[0].rests_until = tick + 1);
    world.zone.advance_tick().unwrap();
    assert!(world.zone.stray(EWE).is_none());
    assert_eq!(world.ewe_at(), post);
}

#[test]
fn a_stray_left_alone_bolts_back_to_where_it_was_found() {
    let mut world = World::new(&[(1, region_done(&[]))]);
    world.accept(1, LISE, missing_ewe_quest());
    let post = world.ewe_at();
    world.stand_at(1, [post[0], post[1] - 300]);
    for _ in 0..10 {
        world.zone.advance_tick().unwrap();
    }
    assert_ne!(world.ewe_at(), post);
    // Left alone, she waits; her driver walked off to Lise.
    world.beside(1, LISE);
    let still = world.zone.stray(EWE).unwrap().still;
    assert!(still > 0);
    world.restore(|state| {
        state.strays[0].still = mmorpg_greyhaven::incidents::flock().stray_timeout_ticks - 1
    });
    let mut events = Vec::new();
    for _ in 0..3 {
        world.zone.advance_tick().unwrap();
        events.extend(world.zone.snapshot_for_player(1).unwrap().events);
    }
    assert_eq!(refusal(&events), Some(ErrorCode::StrayBolted));
    assert!(world.zone.stray(EWE).is_none());
    assert_eq!(world.ewe_at(), post);
    assert_eq!(world.progress(1, missing_ewe_quest()), vec![0, 0, 0]);
}

#[test]
fn the_hedges_at_dusk_holds_when_two_ewes_stand_and_credits_the_party_on_watch() {
    let mut world = World::new(&[(1, region_done(&[53])), (2, region_done(&[53]))]);
    let reserved = world.prowlers();
    world.accept(1, LISE, hedges_quest());
    world.accept(2, LISE, hedges_quest());
    // Lise's supplies are worth nothing to a vendor.
    assert_eq!(world.carries(1, mutton_item()), 1);
    assert_eq!(world.carries(1, snare_item()), 1);
    assert_eq!(
        mmorpg_greyhaven::item_value(mutton_item()).map(|value| value.category),
        Some(mmorpg_core::ItemCategory::Quest)
    );
    assert_eq!(
        mmorpg_greyhaven::item_value(snare_item()).map(|value| value.category),
        Some(mmorpg_core::ItemCategory::Quest)
    );
    // The watch waits for the bait and the snare.
    world.beside(1, LISE);
    let events = world.send(1, ZoneCommand::QuestAction { npc: LISE });
    assert_eq!(refusal(&events), Some(ErrorCode::InvalidQuest));
    world.start_watch(1);
    assert_eq!(world.carries(1, mutton_item()), 0);
    assert_eq!(world.carries(1, snare_item()), 0);
    assert_eq!(world.progress(1, hedges_quest()), vec![1, 1, 0]);
    // Laid bait survives a reload of the character.
    let record = world.character(1);
    assert_eq!(
        record.quests.entry(hedges_quest()).unwrap().progress[..2],
        [1, 1]
    );
    // A second ask while it runs is refused; the first two wolves stood at once.
    let events = world.send(1, ZoneCommand::QuestAction { npc: LISE });
    assert_eq!(refusal(&events), Some(ErrorCode::FlockUnsettled));
    let watch = world.zone.watch().unwrap().clone();
    assert_eq!(watch.stood, 0b0011);
    assert_eq!(watch.flock, vec![40; 3]);
    assert_eq!(world.sheep_health(1, flock::FLOCK[0]), Some(100));
    // The second player keeps watch without laying anything: their watch objective waits for
    // their own bait and snare, so it is not credited.
    world.stand_at(2, [15_000, 46_900]);
    // The last wolf falls with two of three standing.
    world.restore(|state| state.watch.as_mut().unwrap().flock = vec![0, 12, 40]);
    world.slay_prowlers(&reserved);
    assert!(world.zone.watch().unwrap().recovers_at > 0);
    assert_eq!(world.progress(1, hedges_quest()), vec![1, 1, 1]);
    assert_eq!(world.sheep_health(1, flock::FLOCK[0]), Some(1));
    assert_eq!(world.progress(2, hedges_quest()), vec![0, 0, 0]);
    let events = world.turn_in(1, LISE, hedges_quest(), 0);
    assert_eq!(refusal(&events), None, "{events:?}");
}

#[test]
fn a_party_mate_with_bait_laid_shares_the_watch() {
    let mut world = World::new(&[(1, region_done(&[53])), (2, region_done(&[53]))]);
    let reserved = world.prowlers();
    world.accept(1, LISE, hedges_quest());
    world.accept(2, LISE, hedges_quest());
    assert_eq!(refusal(&world.inspect(2, BAIT_GAP)), None);
    assert_eq!(refusal(&world.inspect(2, SNARE_GAP)), None);
    world.start_watch(1);
    world.stand_at(2, [15_000, 46_900]);
    world.slay_prowlers(&reserved);
    assert_eq!(world.progress(1, hedges_quest()), vec![1, 1, 1]);
    assert_eq!(world.progress(2, hedges_quest()), vec![1, 1, 1]);
}

#[test]
fn prowlers_are_held_at_their_gap_then_bite_the_flock() {
    let mut world = World::new(&[(1, region_done(&[53]))]);
    world.accept(1, LISE, hedges_quest());
    world.start_watch(1);
    // The player keeps away at Lise's door, so nobody draws the wolves off.
    world.stand_at(1, [12_400, 47_400]);
    let watch = world.zone.content().watch().unwrap().clone();
    // A wolf at its gap is held there by the bait ...
    let wolf = watch.prowlers[0];
    let ground = world
        .zone
        .content()
        .definition()
        .ground_at(wolf.gap[0], wolf.gap[1]);
    world.restore(|state| {
        let record = state
            .creatures
            .iter_mut()
            .find(|record| record.creature_id == wolf.creature)
            .unwrap();
        record.position = [wolf.gap[0] as f32, (ground + 40) as f32, wolf.gap[1] as f32];
        record.velocity = [0.; 3];
    });
    for _ in 0..10 {
        world.zone.advance_tick().unwrap();
    }
    let held = world.zone.watch().unwrap().held[0];
    assert!(
        held > 0 && held < mmorpg_greyhaven::incidents::flock().gap_hold_ticks,
        "{held}"
    );
    // ... then goes for the nearest ewe and bites.
    let sheep = flock::FLOCK[0];
    let at = world.zone.npc_placement(sheep).unwrap().position;
    let ground = world.zone.content().definition().ground_at(at[0], at[1]);
    world.restore(|state| {
        state.watch.as_mut().unwrap().held[0] = mmorpg_greyhaven::incidents::flock().gap_hold_ticks;
        let record = state
            .creatures
            .iter_mut()
            .find(|record| record.creature_id == wolf.creature)
            .unwrap();
        record.position = [(at[0] + 100) as f32, (ground + 40) as f32, at[1] as f32];
        record.velocity = [0.; 3];
    });
    for _ in 0..5 {
        world.zone.advance_tick().unwrap();
    }
    let flock_health = world.zone.watch().unwrap().flock.clone();
    assert!(flock_health[0] < 40, "{flock_health:?}");
    assert!(world.sheep_health(1, sheep).unwrap() < 100);
}

#[test]
fn a_fallen_flock_fails_the_watch_and_it_is_tried_again_once_the_ewes_are_up() {
    let mut world = World::new(&[(1, region_done(&[53]))]);
    world.accept(1, LISE, hedges_quest());
    world.start_watch(1);
    world.stand_at(1, [15_000, 46_900]);
    let snapshot = world.zone.snapshot_for_player(1).unwrap();
    assert!(snapshot.entities.iter().any(|entity| {
        entity.kind == EntityKind::Creature && entity.id == flock::PROWLERS[0].get()
    }));
    world.restore(|state| state.watch.as_mut().unwrap().flock = vec![0, 0, 40]);
    world.zone.advance_tick().unwrap();
    let events = world.zone.snapshot_for_player(1).unwrap().events;
    assert_eq!(refusal(&events), Some(ErrorCode::FlockFell));
    assert_eq!(world.progress(1, hedges_quest()), vec![1, 1, 0]);
    // The wolves still about slink off.
    let snapshot = world.zone.snapshot_for_player(1).unwrap();
    assert!(
        !snapshot.entities.iter().any(|entity| {
            entity.kind == EntityKind::Creature
                && flock::PROWLERS.iter().any(|wolf| wolf.get() == entity.id)
        }),
        "a prowler stayed"
    );
    // Not again while the ewes are down ...
    world.beside(1, LISE);
    let events = world.send(1, ZoneCommand::QuestAction { npc: LISE });
    assert_eq!(refusal(&events), Some(ErrorCode::FlockUnsettled));
    // ... but once they are up, and the wolves are gone.
    let tick = world.zone.current_tick();
    world.restore(|state| {
        state.watch.as_mut().unwrap().recovers_at = tick + 1;
    });
    world.zone.advance_tick().unwrap();
    assert!(world.zone.watch().is_none());
    let events = world.send(1, ZoneCommand::QuestAction { npc: LISE });
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.zone.watch().unwrap().flock, vec![40; 3]);
}
