//! Feed ordinary commands through the shared match runtime, including the actual session
//! context used for projection. Only the starting characters and geography are fixtures.

#[path = "../../mmorpg-core/tests/support/arena.rs"]
mod arena;

use mmorpg_core::{
    CharacterId, CharacterRecord, ClassChoice, CreatureId, EntityRef, PartyMember, PartyRoster,
    PartyState, PlayerClass, Sex, ZoneCommand, ZoneEvent, ZoneId, ZoneSnapshot,
};
use mmorpg_protocol::{decode_snapshot, encode_command};

use crate::ZoneGameServerAdapter;
use game_server::{MatchRuntime, RECONNECT_TOKEN_BYTES, ReconnectToken, SessionLease};

const FIRST: CreatureId = CreatureId::new(1);
const PACK: CreatureId = CreatureId::new(2);
const SECOND: CreatureId = CreatureId::new(3);

fn token(value: u8) -> ReconnectToken {
    ReconnectToken([value; RECONNECT_TOKEN_BYTES])
}

struct Host {
    runtime: MatchRuntime<ZoneGameServerAdapter>,
    leases: [SessionLease; 4],
    sequences: [u32; 4],
}

impl Host {
    fn new(shared: bool) -> Self {
        let zone = ZoneId::new(9);
        let content = arena::arena(
            vec![
                arena::wolf(180, [1, 1]),
                mmorpg_core::CreatureTemplate {
                    id: arena::BOAR,
                    ..arena::brawler(180, [1, 1])
                },
            ],
            vec![
                arena::spawn(FIRST.get(), arena::WOLF, [-300, 160]),
                arena::spawn(
                    PACK.get(),
                    arena::WOLF,
                    if shared { [-930, 160] } else { [-3300, 160] },
                ),
                arena::spawn(
                    SECOND.get(),
                    arena::BOAR,
                    if shared { [-300, 570] } else { [-300, 3500] },
                ),
            ],
            Vec::new(),
        );
        let content = std::sync::Arc::new(
            std::sync::Arc::unwrap_or_clone(content)
                .with_creature_abilities(Vec::new())
                .unwrap(),
        );
        let mut runtime = MatchRuntime::new(
            ZoneGameServerAdapter::with_content(zone, content.clone()).unwrap(),
            60,
        );
        let leases = std::array::from_fn(|index| runtime.admit(token(index as u8 + 1)).unwrap());
        for (index, (class, position)) in [
            (PlayerClass::Arcanist, [-300, 90, 0]),
            (PlayerClass::Arcanist, [-190, 90, 0]),
            (PlayerClass::Cleric, [-305, 90, 750]),
            (PlayerClass::Warden, [-425, 90, 750]),
        ]
        .into_iter()
        .enumerate()
        {
            let position = if shared || index == 0 {
                position
            } else {
                [5000 + index as i32 * 100, 90, 0]
            };
            let id = CharacterId::new(format!("encounter-{index}")).unwrap();
            let choice = ClassChoice {
                class,
                sex: Sex::Male,
            };
            let mut record = CharacterRecord::fresh(zone, content.clone(), choice, id).unwrap();
            record.level = 2;
            record.resource = class.resource().max(2);
            record.location.position = position;
            runtime
                .submit_host_input(
                    leases[index].player_id,
                    &ZoneGameServerAdapter::character_admission_input(&record).unwrap(),
                )
                .unwrap();
        }
        Self {
            runtime,
            leases,
            sequences: [0; 4],
        }
    }

    fn view(&self, actor: usize) -> ZoneSnapshot {
        decode_snapshot(
            &self
                .runtime
                .snapshot_for(self.leases[actor].player_id)
                .unwrap()
                .payload,
        )
        .unwrap()
    }

    fn send(&mut self, actor: usize, command: ZoneCommand) {
        self.sequences[actor] += 1;
        let lease = &self.leases[actor];
        self.runtime
            .submit_command(
                lease.player_id,
                lease.connection_epoch,
                self.sequences[actor],
                &encode_command(command),
            )
            .unwrap();
    }

    fn party(&mut self, actors: [usize; 2], id: u64, revision: u32) {
        let state = PartyState {
            revision: u64::from(revision),
            roster: Some(PartyRoster {
                party: id,
                version: revision,
                members: actors
                    .into_iter()
                    .map(|actor| PartyMember {
                        name: format!("Player {actor}"),
                        player: Some(self.leases[actor].player_id),
                        online: true,
                    })
                    .collect(),
            }),
            invite: None,
        };
        let input = super::party_input(&state).unwrap();
        for actor in actors {
            self.runtime
                .submit_host_input(self.leases[actor].player_id, &input)
                .unwrap();
        }
    }

    fn cast(&mut self, actor: usize, ability: u32, target: Option<EntityRef>) {
        let facing = target.map(|target| {
            arena::aim_at(
                self.runtime.simulation().zone(),
                self.leases[actor].player_id,
                target,
            )
            .unwrap()
            .0
        });
        self.send(actor, ZoneCommand::SelectTarget(target));
        self.send(
            actor,
            ZoneCommand::UseAbility {
                ability,
                target,
                facing,
            },
        );
    }

    fn hit(&mut self, actor: usize, ability: u32, target: CreatureId) {
        let target = EntityRef::Creature(target);
        self.cast(actor, ability, Some(target));
        self.until(actor, |view| view.events.iter().any(|event| matches!(event, ZoneEvent::DamageDealt { target: victim, .. } if *victim == target)));
    }

    fn until(&mut self, actor: usize, matches: impl Fn(&ZoneSnapshot) -> bool) {
        let mut last = self.view(actor);
        for _ in 0..mmorpg_core::TICK_HZ * 5 {
            self.runtime.advance_tick().unwrap();
            last = self.view(actor);
            if matches(&last) {
                return;
            }
        }
        panic!(
            "expected hosted outcome at tick {}, last events: {:?}",
            last.tick, last.events
        );
    }
}

#[test]
fn a_connected_party_claim_withdraws_on_disconnect_and_on_cross_party_aoe() {
    mmorpg_greyhaven::install();
    use mmorpg_core::ability::ids::{FIREBOLT, FROST_NOVA, SMITE};
    let mut host = Host::new(true);
    host.hit(0, FIREBOLT.get(), FIRST);
    let solo = host
        .runtime
        .simulation()
        .zone()
        .claimed_encounter(FIRST)
        .unwrap();
    let original = host.view(0).viewer.claimed_encounter.unwrap();
    assert_eq!(solo.id, original);
    assert_eq!(solo.players, [host.leases[0].player_id]);
    assert_eq!(solo.creatures, [FIRST, PACK]);

    host.party([0, 1], 11, 1);
    host.party([2, 3], 12, 1);
    host.hit(1, FIREBOLT.get(), FIRST);
    assert_eq!(host.view(0).viewer.claimed_encounter, Some(original));
    assert_eq!(host.view(1).viewer.claimed_encounter, Some(original));
    assert!(
        host.runtime
            .disconnect(host.leases[1].player_id, host.leases[1].connection_epoch)
    );
    assert!(
        host.runtime
            .simulation()
            .zone()
            .claimed_encounter(FIRST)
            .is_ok(),
        "a character in reconnect grace is still in the simulation"
    );
    assert!(host.view(0).viewer.claimed_encounter.is_none());
    host.leases[1] = host.runtime.reconnect(token(2), token(8)).unwrap();
    assert_eq!(host.view(0).viewer.claimed_encounter, Some(original));

    let changed = super::party_input(&PartyState {
        revision: 2,
        roster: None,
        invite: None,
    })
    .unwrap();
    host.runtime
        .submit_host_input(host.leases[1].player_id, &changed)
        .unwrap();
    assert!(host.view(0).viewer.claimed_encounter.is_none());
    host.party([0, 1], 11, 3);
    assert_eq!(host.view(0).viewer.claimed_encounter, Some(original));

    host.hit(2, SMITE.get(), SECOND);
    let second = host.view(2).viewer.claimed_encounter.unwrap();
    assert_ne!(second, original);
    host.cast(1, FROST_NOVA.get(), None);
    let hit_by = host.leases[1].player_id;
    host.until(1, |view| {
        [FIRST, SECOND].into_iter().all(|id| view.events.iter().any(|event| {
            matches!(event, ZoneEvent::DamageDealt { source: EntityRef::Player(player), target: EntityRef::Creature(target), .. } if *player == hit_by && *target == id)
        }))
    });
    assert!(host.view(0).viewer.claimed_encounter.is_none());
    assert!(host.view(2).viewer.claimed_encounter.is_none());
    let canonical = host.runtime.simulation().zone().snapshot().unwrap();
    assert_eq!(
        canonical.creatures[0].tapped_by,
        Some(host.leases[0].player_id)
    );
    assert_eq!(
        canonical.creatures[2].tapped_by,
        Some(host.leases[2].player_id)
    );
    assert!(
        canonical
            .players
            .iter()
            .all(|record| record.combat.experience == 0 && record.copper == 0)
    );
}

#[test]
fn an_outside_heal_withdraws_the_claim_without_changing_reward_ownership() {
    mmorpg_greyhaven::install();
    use mmorpg_core::ability::ids::{FIREBOLT, RENEW};
    let mut host = Host::new(true);
    host.party([0, 1], 11, 1);
    host.party([2, 3], 12, 1);
    host.hit(0, FIREBOLT.get(), FIRST);
    assert!(host.view(0).viewer.claimed_encounter.is_some());
    let recipient = EntityRef::Player(host.leases[0].player_id);
    host.cast(2, RENEW.get(), Some(recipient));
    host.until(0, |view| {
        view.events
            .iter()
            .any(|event| matches!(event, ZoneEvent::Healed { target, .. } if *target == recipient))
    });
    assert!(host.view(0).viewer.claimed_encounter.is_none());
    let zone = host.runtime.simulation().zone();
    assert_eq!(
        zone.snapshot().unwrap().creatures[0].tapped_by,
        Some(host.leases[0].player_id)
    );
}

#[test]
fn a_solo_wolf_withdraws_its_claim_when_it_leashes() {
    mmorpg_greyhaven::install();
    let mut host = Host::new(false);
    host.hit(0, mmorpg_core::ability::ids::FIREBOLT.get(), FIRST);
    let zone = host.runtime.simulation().zone();
    let claim = zone.claimed_encounter(FIRST).unwrap();
    assert_eq!(claim.creatures, [FIRST]);
    let before = host.runtime.snapshot().unwrap();
    for _ in 0..3 {
        assert_eq!(host.view(0).viewer.claimed_encounter, Some(claim.id));
    }
    assert_eq!(host.runtime.snapshot().unwrap(), before);
    host.send(0, arena::walk(32_768));
    for _ in 0..mmorpg_core::TICK_HZ * 20 {
        host.runtime.advance_tick().unwrap();
        let state = host.runtime.simulation().zone().snapshot().unwrap();
        if state.creatures[0].tapped_by.is_none() {
            assert!(state.creatures[0].claimed_at.is_none());
            assert!(host.view(0).viewer.claimed_encounter.is_none());
            return;
        }
    }
    panic!("the wolf did not release its claim after the player left its leash");
}
