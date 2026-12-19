//! Greyhaven's local and network hosts both drive these commands through the zone.
use crate::support::{arena, classes};
use mmorpg_core::ability::ids;
use mmorpg_core::apprenticeship::{
    BROKEN_PATROL, GUARD_AT, RAID_AT, ROAD_GUARD, ROAD_RAIDER, SILENCE_THE_HORN,
    SOLDIERS_DISCIPLINE, YARD_MASTER,
};
use mmorpg_core::{
    AbilityId, CanonicalZoneSnapshot, CharacterId, CreatureId, EntityRef, ErrorCode, FightAim,
    FightInput, GREYHAVEN_ZONE, NpcId, QuestId, ZoneCommand, ZoneEvent, ZoneSimulation,
};
use std::sync::Arc;

struct Recruit {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Recruit {
    fn new(level: u8, previous: &[u32]) -> Self {
        Self::with_content(level, previous, mmorpg_core::greyhaven_vale::content())
    }

    fn with_content(level: u8, previous: &[u32], content: Arc<mmorpg_core::ZoneContent>) -> Self {
        let mut zone = ZoneSimulation::with_content(GREYHAVEN_ZONE, content).unwrap();
        zone.add_player(1).unwrap();
        let mut me = Self {
            zone: classes::at_level(zone, 1, level),
            sequence: 0,
        };
        me.send(ZoneCommand::ChooseClass { class: 0, sex: 0 });
        me.change(|state| {
            state.players[0]
                .quests
                .completed
                .extend(previous.iter().copied().map(QuestId::new))
        });
        me
    }

    fn fighter(level: u8, previous: &[u32]) -> Self {
        let content = mmorpg_core::greyhaven_vale::bind_fights(
            mmorpg_core::greyhaven_vale::content().as_ref().clone(),
            true,
        )
        .unwrap();
        Self::with_content(level, previous, Arc::new(content))
    }

    fn press(&mut self, target: EntityRef, input: FightInput) {
        let yaw = arena::aim_at(&self.zone, 1, target).unwrap().0;
        assert_ok(&self.send(ZoneCommand::Fight {
            input,
            aim: FightAim { yaw, pitch: 0 },
        }));
    }

    fn change(&mut self, f: impl FnOnce(&mut CanonicalZoneSnapshot)) {
        let mut state = self.zone.snapshot().unwrap();
        f(&mut state);
        self.zone = ZoneSimulation::from_snapshot(state, Arc::clone(self.zone.content())).unwrap();
    }

    fn stand(&mut self, [x, z]: [i32; 2]) {
        let y = self.zone.content().definition().ground_at(x, z) + 90;
        self.change(|s| {
            s.players[0].position = mmorpg_core::physics::from_units([x, y, z]);
            s.players[0].velocity = [0.0; 3];
        });
        self.zone.advance_tick().unwrap();
    }

    fn beside(&mut self, npc: NpcId) {
        let [x, z] = self.zone.npc_placement(npc).unwrap().position;
        self.stand([x - 110, z]);
        self.send(ZoneCommand::SetWeaponDrawn(false));
    }

    fn send(&mut self, cmd: ZoneCommand) -> Vec<ZoneEvent> {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, cmd).unwrap();
        self.zone.advance_tick().unwrap();
        self.zone.snapshot_for_player(1).unwrap().events
    }

    fn accept(&mut self, id: u32) {
        let npc = self.zone.content().quest(QuestId::new(id)).unwrap().giver;
        self.beside(npc);
        assert_ok(&self.send(ZoneCommand::AcceptQuest { npc, quest: id }));
    }

    fn start(&mut self, npc: NpcId) {
        self.beside(npc);
        assert_ok(&self.send(ZoneCommand::QuestAction { npc }));
    }

    fn cast(&mut self, id: AbilityId, target: CreatureId) -> Vec<ZoneEvent> {
        let unit = EntityRef::Creature(target);
        let facing = arena::aim_at(&self.zone, 1, unit).map(|p| p.0);
        self.send(ZoneCommand::UseAbility {
            ability: id.get(),
            target: Some(unit),
            facing,
        })
    }

    fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            self.zone.advance_tick().unwrap();
        }
    }

    fn progress(&self, id: u32) -> [u8; 3] {
        self.zone
            .snapshot_for_player(1)
            .unwrap()
            .quests
            .unwrap()
            .entries
            .iter()
            .find(|e| e.quest == QuestId::new(id))
            .unwrap()
            .progress
    }

    fn record(&self) -> mmorpg_core::CharacterRecord {
        self.zone
            .capture_character(1, CharacterId::new("warden-recruit").unwrap())
            .unwrap()
    }
}

#[track_caller]
fn assert_ok(events: &[ZoneEvent]) {
    assert!(
        !events.iter().any(|e| matches!(e, ZoneEvent::Error { .. })),
        "{events:?}"
    );
}
fn refused(events: &[ZoneEvent], reason: ErrorCode) -> bool {
    events
        .iter()
        .any(|e| matches!(e,ZoneEvent::Error{code,..} if *code==reason))
}

#[test]
fn broken_patrol_requires_the_recruits_actual_rush_and_knockback() {
    let mut me = Recruit::new(3, &[SOLDIERS_DISCIPLINE.get(), SILENCE_THE_HORN.get()]);
    me.change(|s| {
        s.players[0]
            .quests
            .taught
            .extend([ids::SHIELD_BASH, ids::HEROIC_STRIKE]);
    });
    assert_eq!(me.zone.snapshot_for_player(1).unwrap().viewer.fight, None);
    me.accept(BROKEN_PATROL.get());
    me.start(ROAD_GUARD);
    // A walk into reach and a real point-blank Charge move the raider, without earning the rescue.
    me.stand([RAID_AT[0] - 140, RAID_AT[1]]);
    let retry = me.zone.snapshot().unwrap();
    assert_ok(&me.cast(ids::CHARGE, ROAD_RAIDER));
    me.ticks(30);
    assert_eq!(me.progress(BROKEN_PATROL.get())[0], 0);
    // A Shield Bash uses the very same knockback distance. It cannot supply the Charge result.
    me.zone = ZoneSimulation::from_snapshot(retry.clone(), Arc::clone(me.zone.content())).unwrap();
    me.change(|s| s.players[0].combat.abilities.resource = 50);
    assert_ok(&me.cast(ids::SHIELD_BASH, ROAD_RAIDER));
    me.ticks(30);
    assert_eq!(me.progress(BROKEN_PATROL.get())[0], 0);
    me.zone = ZoneSimulation::from_snapshot(retry, Arc::clone(me.zone.content())).unwrap();
    me.stand([RAID_AT[0] - 950, RAID_AT[1]]);
    assert_ok(&me.cast(ids::CHARGE, ROAD_RAIDER));
    assert_eq!(me.progress(BROKEN_PATROL.get())[0], 0);
    // Restore in mid-rush, then drive the physical impact to completion.
    me.ticks(10);
    me.change(|_| {});
    me.ticks(72);
    let at = me
        .zone
        .snapshot()
        .unwrap()
        .creatures
        .iter()
        .find(|c| c.creature_id == ROAD_RAIDER)
        .unwrap()
        .position;
    assert!(
        (at[0] - GUARD_AT[0] as f32).hypot(at[2] - GUARD_AT[1] as f32) > 300.0,
        "raider: {at:?}"
    );
    assert_eq!(me.progress(BROKEN_PATROL.get())[0], 1);
    assert!(!me.record().quests.taught.contains(&ids::CHARGE));
    let ender = me.zone.content().quest(BROKEN_PATROL).unwrap().ender;
    me.beside(ender);
    let before_pay = me.record().copper;
    assert_ok(&me.send(ZoneCommand::CompleteQuest {
        npc: ender,
        quest: BROKEN_PATROL.get(),
        choice: 0,
    }));
    let completed = me.record();
    assert!(!completed.quests.taught.contains(&ids::CHARGE));
    assert_eq!(completed.copper, before_pay + 30);
    assert!(refused(
        &me.send(ZoneCommand::CompleteQuest {
            npc: ender,
            quest: BROKEN_PATROL.get(),
            choice: 0
        }),
        ErrorCode::InvalidQuest
    ));
    let mut joined =
        ZoneSimulation::with_content(GREYHAVEN_ZONE, Arc::clone(me.zone.content())).unwrap();
    joined.admit_character(2, &completed).unwrap();
    assert!(
        joined
            .snapshot_for_player(2)
            .unwrap()
            .viewer
            .fight
            .is_none()
    );
}

#[test]
fn the_charged_sword_moves_the_raider_clear_of_the_guard() {
    let mut me = Recruit::fighter(3, &[SOLDIERS_DISCIPLINE.get(), SILENCE_THE_HORN.get()]);
    me.accept(BROKEN_PATROL.get());
    me.start(ROAD_GUARD);
    me.stand([RAID_AT[0] - 140, RAID_AT[1]]);
    let target = EntityRef::Creature(ROAD_RAIDER);
    me.press(target, FightInput::Hold);
    let full = me.zone.fight_view(1).unwrap().tiers.last().unwrap().0;
    me.ticks(u32::from(full));
    me.press(target, FightInput::Release);
    assert_eq!(me.progress(BROKEN_PATROL.get())[0], 0);
    me.ticks(60);
    assert_eq!(me.progress(BROKEN_PATROL.get())[0], 1);
}

#[test]
fn courtyard_drills_accept_weapon_contacts_and_the_four_slot_strike() {
    use mmorpg_core::apprenticeship::SPARRING_PARTNER;
    let mut me = Recruit::fighter(1, &[]);
    let quest = SOLDIERS_DISCIPLINE.get();
    me.accept(quest);
    me.start(YARD_MASTER);
    me.stand([-530, 1040]);
    let target = EntityRef::Creature(SPARRING_PARTNER);
    me.press(target, FightInput::Basic);
    for _ in 0..180 {
        me.ticks(1);
        let view = me.zone.fight_view(1).unwrap();
        if view.bar[0] >= view.slots[1].cost && me.progress(quest)[0] == 1 {
            break;
        }
    }
    me.press(target, FightInput::BasicUp);
    assert_eq!(me.progress(quest), [1, 0, 0]);
    me.ticks(60);
    me.press(target, FightInput::Ability(1));
    me.ticks(50);
    assert_eq!(me.progress(quest), [1, 1, 0]);
}

#[test]
fn courtyard_rage_and_strike_earn_pay_without_granting_a_technique() {
    use mmorpg_core::apprenticeship::SPARRING_PARTNER;
    let mut me = Recruit::new(1, &[]);
    me.accept(SOLDIERS_DISCIPLINE.get());
    me.start(YARD_MASTER);
    me.stand([-530, 1040]);
    let target = EntityRef::Creature(SPARRING_PARTNER);
    assert_eq!(me.zone.snapshot_for_player(1).unwrap().viewer.fight, None);
    for _ in 0..10 {
        let facing = arena::aim_at(&me.zone, 1, target).unwrap().0;
        assert_ok(&me.send(ZoneCommand::Swing { facing, aim: None }));
        me.ticks(75);
        if me
            .zone
            .snapshot_for_player(1)
            .unwrap()
            .viewer
            .resource
            .unwrap()
            .value
            >= 15
            && me.progress(SOLDIERS_DISCIPLINE.get())[0] == 1
        {
            break;
        }
    }
    assert_eq!(me.progress(SOLDIERS_DISCIPLINE.get()), [1, 0, 0]);
    assert_ok(&me.cast(ids::HEROIC_STRIKE, SPARRING_PARTNER));
    assert_eq!(me.progress(SOLDIERS_DISCIPLINE.get()), [1, 1, 0]);
    assert!(!me.record().quests.taught.contains(&ids::HEROIC_STRIKE));
    // The lesson is over: the partner stands down instead of following the recruit to the
    // Marshal (#1584), combat lingers out, and Reset Character is no longer refused.
    let ender = NpcId::new(1);
    me.beside(ender);
    me.ticks(400);
    me.assert_spar_over();
    assert_ok(&me.send(ZoneCommand::ResetCharacter));
    me.beside(ender);
    let before_pay = me.record().copper;
    assert_ok(&me.send(ZoneCommand::CompleteQuest {
        npc: ender,
        quest: SOLDIERS_DISCIPLINE.get(),
        choice: 0,
    }));
    assert!(!me.record().quests.taught.contains(&ids::HEROIC_STRIKE));
    assert_eq!(me.record().copper, before_pay + 10);
}

impl Recruit {
    fn creature(&self, id: CreatureId) -> mmorpg_core::CanonicalCreatureSnapshot {
        self.zone
            .snapshot()
            .unwrap()
            .creatures
            .into_iter()
            .find(|c| c.creature_id == id)
            .unwrap()
    }

    fn swing(&mut self, id: CreatureId) {
        let target = EntityRef::Creature(id);
        let facing = arena::aim_at(&self.zone, 1, target).unwrap().0;
        assert_ok(&self.send(ZoneCommand::Swing { facing, aim: None }));
    }

    /// The sparring partner has let the recruit go, is back at its post, and the recruit is
    /// out of combat.
    #[track_caller]
    fn assert_spar_over(&self) {
        use mmorpg_core::apprenticeship::SPARRING_PARTNER;
        let partner = self.creature(SPARRING_PARTNER);
        assert!(partner.threat.is_empty(), "{:?}", partner.threat);
        let post = self
            .zone
            .content()
            .creature_spawn(SPARRING_PARTNER)
            .unwrap()
            .position;
        assert!(
            (partner.position[0] - post[0] as f32).hypot(partner.position[2] - post[1] as f32)
                < 200.0,
            "partner at {:?}, post {post:?}",
            partner.position
        );
        assert!(!self.zone.snapshot_for_player(1).unwrap().viewer.in_combat);
    }
}

#[test]
fn leaving_the_courtyard_mid_spar_ends_it() {
    use mmorpg_core::apprenticeship::SPARRING_PARTNER;
    let mut me = Recruit::new(1, &[]);
    me.accept(SOLDIERS_DISCIPLINE.get());
    me.start(YARD_MASTER);
    me.stand([-530, 1040]);
    me.swing(SPARRING_PARTNER);
    me.ticks(75);
    assert!(
        me.creature(SPARRING_PARTNER)
            .threat
            .iter()
            .any(|entry| entry.entity == EntityRef::Player(1))
    );
    assert!(refused(
        &me.send(ZoneCommand::ResetCharacter),
        ErrorCode::InCombat
    ));
    // 25 m from its post: inside a hostile creature's 40 m leash, outside the exercise ground.
    me.stand([-530, 3420]);
    me.ticks(400);
    me.assert_spar_over();
    assert_ok(&me.send(ZoneCommand::ResetCharacter));
    // The lesson itself is not lost: the recruit may come back and pick it up.
    assert_eq!(me.progress(SOLDIERS_DISCIPLINE.get())[1], 0);
}

#[test]
fn the_scouts_horn_can_be_interrupted_after_an_abandoned_lesson() {
    use mmorpg_core::apprenticeship::{REINFORCEMENT, SCOUT};
    let mut me = Recruit::new(2, &[SOLDIERS_DISCIPLINE.get()]);
    let id = SILENCE_THE_HORN.get();
    me.accept(id);
    me.start(NpcId::new(9));
    assert_ok(&me.send(ZoneCommand::AbandonQuest { quest: id }));
    assert_eq!(me.zone.snapshot_for_player(1).unwrap().viewer.fight, None);
    me.accept(id);
    me.start(NpcId::new(9));
    me.stand([3_550, 2_500]);
    // Rage for the bash comes without blows: a critical one staggers the scout out of the call
    // it began (#1627), and an interrupted call is put off for its whole cooldown.
    let mut state = me.zone.snapshot().unwrap();
    for player in &mut state.players {
        player.combat.abilities.resource = 100;
    }
    me.zone = ZoneSimulation::from_snapshot(state, Arc::clone(me.zone.content())).unwrap();
    // Sitting out an uninterrupted call is ordinary combat. The provoking blow lands before
    // the call begins.
    me.swing(SCOUT);
    me.ticks(250);
    assert_eq!(me.progress(id), [0; 3]);
    me.start(NpcId::new(9));
    me.stand([3_550, 2_500]);
    me.swing(SCOUT);
    for _ in 0..90 {
        if me.creature(SCOUT).abilities.cast.is_some() {
            break;
        }
        me.ticks(1);
    }
    assert_eq!(
        me.creature(SCOUT).abilities.cast.unwrap().ability,
        ids::SIGNAL_HORN
    );
    assert_ok(&me.cast(ids::SHIELD_BASH, SCOUT));
    assert_eq!(me.progress(id), [1, 0, 0]);
    assert!(me.creature(REINFORCEMENT).threat.is_empty());
}

#[test]
fn the_farm_demands_real_damage_healing_and_a_two_raider_leap_landing() {
    use mmorpg_core::apprenticeship::{FARM_RAIDERS, STAND_YOUR_GROUND};
    let mut me = Recruit::new(
        4,
        &[
            SOLDIERS_DISCIPLINE.get(),
            SILENCE_THE_HORN.get(),
            BROKEN_PATROL.get(),
        ],
    );
    let id = STAND_YOUR_GROUND.get();
    me.accept(id);
    me.start(NpcId::new(4));
    let [foe, _] = FARM_RAIDERS;
    me.stand([6_440, 3_540]);
    for _ in 0..6 {
        me.swing(foe);
        me.ticks(100);
        if me
            .zone
            .snapshot_for_player(1)
            .unwrap()
            .viewer
            .resource
            .unwrap()
            .value
            >= 20
            && me.progress(id)[0] == 1
        {
            break;
        }
    }
    assert_eq!(me.progress(id), [1, 0, 0]);
    assert_ok(&me.send(ZoneCommand::UseAbility {
        ability: ids::RALLYING_CRY.get(),
        target: None,
        facing: None,
    }));
    me.ticks(100);
    assert_eq!(me.progress(id), [1, 1, 0]);
    let at = mmorpg_core::physics::to_units(me.creature(foe).position);
    me.stand([at[0] - 780, at[2]]);
    assert_ok(&me.send(ZoneCommand::UseAbility {
        ability: ids::HEROIC_LEAP.get(),
        target: None,
        facing: Some(mmorpg_core::trig::facing::EAST),
    }));
    assert_eq!(me.progress(id), [1, 1, 0]);
    me.ticks(165);
    assert_eq!(me.progress(id), [1, 1, 1]);
}

#[test]
fn the_oath_starts_aldos_crossing_without_fenford_prerequisites_and_cleaves_its_ambush() {
    use mmorpg_core::apprenticeship::{STAND_YOUR_GROUND, WARDENS_OATH};
    use mmorpg_core::greyhaven_vale::fenford::{CARTER_ALDO, REED_BANDITS};
    let mut me = Recruit::new(
        6,
        &[
            SOLDIERS_DISCIPLINE.get(),
            SILENCE_THE_HORN.get(),
            BROKEN_PATROL.get(),
            STAND_YOUR_GROUND.get(),
        ],
    );
    me.change(|state| {
        state.players[0].quests.taught.extend([
            ids::HEROIC_STRIKE,
            ids::SHIELD_BASH,
            ids::CHARGE,
            ids::RALLYING_CRY,
            ids::HEROIC_LEAP,
        ])
    });
    let id = WARDENS_OATH.get();
    me.accept(id);
    me.start(CARTER_ALDO);
    assert!(me.zone.crossing_run(CARTER_ALDO).is_some());
    me.ticks(u32::from(mmorpg_core::ticks_from_ms(6_000)));
    // Keep near Aldo as the two reed ambushers move in to attack his cargo.
    for _ in 0..25 {
        let cart = me.zone.npc_placement(CARTER_ALDO).unwrap().position;
        me.stand([cart[0] - 80, cart[1] + 100]);
        me.ticks(15);
        let [a, b] =
            REED_BANDITS.map(|foe| mmorpg_core::physics::to_units(me.creature(foe).position));
        if (a[0] - b[0]).pow(2) + (a[2] - b[2]).pow(2) <= 280 * 280 {
            break;
        }
    }
    let at = mmorpg_core::physics::to_units(me.creature(REED_BANDITS[0]).position);
    me.stand([at[0] - 90, at[2]]);
    for _ in 0..4 {
        me.swing(REED_BANDITS[0]);
        me.ticks(70);
        if me
            .zone
            .snapshot_for_player(1)
            .unwrap()
            .viewer
            .resource
            .unwrap()
            .value
            >= 20
        {
            break;
        }
    }
    assert_ok(&me.cast(ids::CLEAVE, REED_BANDITS[0]));
    assert_eq!(me.progress(id), [1, 0, 0]);
    let crossing = me.zone.content().crossing(CARTER_ALDO).unwrap().clone();
    for attack in 0..80 {
        if me.zone.crossing_run(CARTER_ALDO).unwrap().rests_until > 0 {
            break;
        }
        if let Some(foe) = crossing
            .raiders
            .iter()
            .map(|raider| raider.creature)
            .find(|&foe| me.creature(foe).life == mmorpg_core::CreatureLife::Alive)
        {
            let at = mmorpg_core::physics::to_units(me.creature(foe).position);
            me.stand([at[0] - 120, at[2]]);
            if me
                .zone
                .snapshot_for_player(1)
                .unwrap()
                .viewer
                .resource
                .unwrap()
                .value
                >= 15
            {
                me.cast(ids::HEROIC_STRIKE, foe);
            }
            me.swing(foe);
        } else {
            let dest = crossing.route.last().unwrap();
            me.stand([dest[0] - 110, dest[1]]);
        }
        me.ticks(80);
        assert!(
            me.zone.snapshot_for_player(1).unwrap().viewer.health > 0,
            "fell at swing {attack}"
        );
    }
    assert_eq!(me.progress(id), [1, 1, 0]);
    let marshal = NpcId::new(1);
    me.beside(marshal);
    let before_pay = me.record().copper;
    assert_ok(&me.send(ZoneCommand::CompleteQuest {
        npc: marshal,
        quest: id,
        choice: 0,
    }));
    assert!(!me.record().quests.taught.contains(&ids::CLEAVE));
    assert_eq!(me.record().copper, before_pay + 50);
}
