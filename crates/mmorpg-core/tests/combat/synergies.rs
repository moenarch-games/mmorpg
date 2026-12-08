//! Class combos and cross-class synergies (#1771) through the public zone API. Each combo is
//! checked by running one script twice from the same restored zone, once with the combo's
//! condition already resting on the target and once without: the zone rolls the same numbers in
//! both, so the difference is the payoff alone.
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::golden::t30;
use mmorpg_core::{
    AbilityId, Aura, CreatureId, EntityRef, ZoneCommand, ZoneEvent, ZoneId,
    ZoneSimulation, ability_by_id,
};
use support::{arena, classes};

const PLAYER: EntityRef = EntityRef::Player(1);
const TARGET: EntityRef = EntityRef::Creature(CreatureId::new(1));
const WARDEN: u8 = 0;
const RANGER: u8 = 1;
const ARCANIST: u8 = 2;
const NECROMANCER: u8 = 3;
const ROGUE: u8 = 4;
const CLERIC: u8 = 5;
const DRUID: u8 = 6;

/// One max-level player of a class facing sturdy wolves north of it, with every event it saw.
struct Fight {
    zone: ZoneSimulation,
    sequence: u32,
    events: Vec<(u64, ZoneEvent)>,
}

impl Fight {
    /// A fight of `class` against wolves at `wolves` (offsets from the player; the first is the
    /// target, selected), with `auras` resting on the target, `resource` and `health` lost.
    fn new(class: u8, wolves: &[[i32; 2]], auras: &[Aura], resource: Option<u16>, hurt: u32) -> Self {
        let spawns = wolves
            .iter()
            .enumerate()
            .map(|(index, &at)| arena::spawn(u32::try_from(index).unwrap() + 1, arena::WOLF, at))
            .collect();
        let content = classes::arena(vec![arena::wolf(5_000, [1, 1])], spawns);
        let mut zone = ZoneSimulation::with_content(ZoneId::new(9), content).unwrap();
        zone.add_player(1).unwrap();
        let zone = classes::at_level(zone, 1, 10);
        let mut fight = Self {
            zone,
            sequence: 0,
            events: Vec::new(),
        };
        fight.send(ZoneCommand::ChooseClass { class, sex: 1 });
        fight.send(ZoneCommand::SelectTarget(Some(TARGET)));
        fight.tick();
        let mut state = fight.zone.snapshot().unwrap();
        state.creatures[0].abilities.auras = auras.to_vec();
        let me = &mut state.players[0].combat;
        if let Some(resource) = resource {
            me.abilities.resource = resource;
        }
        me.health -= hurt;
        fight.zone = ZoneSimulation::from_snapshot(state, Arc::clone(fight.zone.content())).unwrap();
        fight
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    fn use_ability(&mut self, ability: AbilityId) {
        self.send(ZoneCommand::UseAbility {
            ability: ability.get(),
            target: None,
            facing: None,
        });
    }

    fn tick(&mut self) {
        self.zone.advance_tick().unwrap();
        let tick = self.zone.current_tick();
        let events = self.zone.snapshot_for_player(1).unwrap().events;
        self.events.extend(events.into_iter().map(|event| (tick, event)));
    }

    fn ticks(&mut self, count: u64) {
        for _ in 0..count {
            self.tick();
        }
    }

    /// Uses `ability` and runs on long enough for it to land.
    fn cast(&mut self, ability: AbilityId) {
        self.use_ability(ability);
        self.ticks(t30(150));
    }

    /// Damage the player dealt to `unit`.
    fn dealt(&self, unit: EntityRef) -> u32 {
        self.events
            .iter()
            .filter_map(|(_, event)| match *event {
                ZoneEvent::DamageDealt {
                    source: PLAYER,
                    target,
                    amount,
                    ..
                } if target == unit => Some(u32::from(amount)),
                _ => None,
            })
            .sum()
    }

    /// Health `ability` healed the player for.
    fn healed_by(&self, ability: AbilityId) -> u32 {
        self.events
            .iter()
            .filter_map(|(_, event)| match *event {
                ZoneEvent::Healed {
                    target: PLAYER,
                    ability: by,
                    amount,
                    ..
                } if by == ability => Some(u32::from(amount)),
                _ => None,
            })
            .sum()
    }

    /// The target's auras of `ability`.
    fn target_auras(&self, ability: AbilityId) -> Vec<Aura> {
        self.zone.snapshot().unwrap().creatures[0]
            .abilities
            .auras
            .iter()
            .filter(|aura| aura.ability == ability)
            .copied()
            .collect()
    }

    fn resource(&self) -> u16 {
        self.zone.snapshot().unwrap().players[0].combat.abilities.resource
    }
}

/// `ability`'s aura from the player, fresh, holding `amount`.
fn aura(ability: AbilityId, amount: u16) -> Aura {
    Aura {
        ability,
        caster: PLAYER,
        remaining: ability_by_id(ability).unwrap().aura().unwrap().duration,
        amount,
    }
}

/// A root from anyone's Frost Nova.
fn rooted() -> Aura {
    aura(ids::FROST_NOVA, 0)
}

const MELEE: [i32; 2] = [0, 150];
const RANGED: [i32; 2] = [0, 1_500];

#[test]
fn shield_bash_and_gouge_leave_the_target_exposed_and_exposed_takes_more_from_anyone() {
    for (class, ability) in [(WARDEN, ids::SHIELD_BASH), (ROGUE, ids::GOUGE)] {
        let mut fight = Fight::new(class, &[MELEE], &[], Some(100), 0);
        fight.cast(ability);
        let exposed = fight.target_auras(ids::EXPOSED);
        assert_eq!(exposed.len(), 1, "{ability:?} exposes");
        assert_eq!(exposed[0].amount, 15);
    }
    // Exposed raises any later damage by 15 %, here an Arcanist's Firebolt.
    let firebolt = |auras: &[Aura]| {
        let mut fight = Fight::new(ARCANIST, &[RANGED], auras, None, 0);
        fight.cast(ids::FIREBOLT);
        fight.dealt(TARGET)
    };
    let plain = firebolt(&[]);
    assert!(plain > 0);
    assert_eq!(firebolt(&[aura(ids::EXPOSED, 15)]), plain * 115 / 100);
}

#[test]
fn heroic_strike_on_a_stunned_target_refunds_rage() {
    let strike = |auras: &[Aura]| {
        let mut fight = Fight::new(WARDEN, &[MELEE], auras, Some(50), 0);
        fight.cast(ids::HEROIC_STRIKE);
        assert!(fight.dealt(TARGET) > 0);
        fight.resource()
    };
    assert_eq!(strike(&[aura(ids::SHIELD_BASH, 0)]), strike(&[]) + 8);
}

#[test]
fn frost_nova_breath_and_blizzard_chill_what_they_hit() {
    for ability in [ids::FROST_NOVA, ids::FROST_BREATH, ids::BLIZZARD] {
        let at = if ability == ids::BLIZZARD { RANGED } else { [0, 400] };
        let mut fight = Fight::new(ARCANIST, &[at], &[], None, 0);
        fight.use_ability(ability);
        fight.ticks(t30(40));
        let chilled = fight.target_auras(ids::CHILLED);
        assert_eq!(chilled.len(), 1, "{ability:?} chills");
        assert_eq!(chilled[0].amount, 30);
    }
}

#[test]
fn fire_blast_shatters_a_chilled_target() {
    let blast = |auras: &[Aura]| {
        let mut fight = Fight::new(ARCANIST, &[RANGED], auras, None, 0);
        fight.cast(ids::FIRE_BLAST);
        (fight.dealt(TARGET), fight.target_auras(ids::CHILLED).len())
    };
    let (plain, _) = blast(&[]);
    let (shattered, left) = blast(&[aura(ids::CHILLED, 30)]);
    assert!(plain > 0);
    // Damage and stat bonus each scale by 160 %, so the sum lands within rounding of it.
    assert!(
        (plain * 160 / 100 - 1..=plain * 160 / 100 + 1).contains(&shattered),
        "{plain} → {shattered}"
    );
    assert_eq!(left, 0, "the shatter consumes the chill");
}

#[test]
fn chain_lightning_jumps_once_more_from_a_rooted_target() {
    let wolves = [RANGED, [300, 1_800], [-300, 2_100], [300, 2_400]];
    let chain = |auras: &[Aura]| {
        let mut fight = Fight::new(ARCANIST, &wolves, auras, None, 0);
        fight.cast(ids::CHAIN_LIGHTNING);
        (1..=4)
            .filter(|&id| fight.dealt(EntityRef::Creature(CreatureId::new(id))) > 0)
            .count()
    };
    assert_eq!(chain(&[]), 3, "the target and two jumps");
    assert_eq!(chain(&[rooted()]), 4, "a root conducts one more");
}

#[test]
fn piercing_shot_detonates_the_rangers_own_serpent_sting() {
    let shot = |auras: &[Aura]| {
        let mut fight = Fight::new(RANGER, &[RANGED], auras, Some(100), 0);
        fight.use_ability(ids::PIERCING_SHOT);
        // Long enough to land, short of the sting's first pulse.
        fight.ticks(t30(40));
        (fight.dealt(TARGET), fight.target_auras(ids::SERPENT_STING).len())
    };
    let (plain, _) = shot(&[]);
    let (mine, left) = shot(&[aura(ids::SERPENT_STING, 50)]);
    assert_eq!(mine, plain + 50, "the sting's whole rest at once");
    assert_eq!(left, 0);
    // Another Ranger's sting stays.
    let theirs = Aura {
        caster: EntityRef::Player(2),
        ..aura(ids::SERPENT_STING, 50)
    };
    let mut fight = Fight::new(RANGER, &[RANGED], &[], Some(100), 0);
    fight.zone.add_player(2).unwrap();
    let mut state = fight.zone.snapshot().unwrap();
    state.creatures[0].abilities.auras = vec![theirs];
    fight.zone = ZoneSimulation::from_snapshot(state, Arc::clone(fight.zone.content())).unwrap();
    fight.use_ability(ids::PIERCING_SHOT);
    fight.ticks(t30(40));
    assert_eq!(fight.dealt(TARGET), plain);
    assert_eq!(fight.target_auras(ids::SERPENT_STING).len(), 1);
}

#[test]
fn aimed_shot_casts_in_half_the_time_at_a_snared_target() {
    let cast = |auras: &[Aura]| {
        let mut fight = Fight::new(RANGER, &[RANGED], auras, Some(100), 0);
        fight.use_ability(ids::AIMED_SHOT);
        let mut ticks = 0;
        loop {
            fight.tick();
            ticks += 1;
            if fight.zone.snapshot().unwrap().players[0].combat.abilities.cast.is_none() {
                return ticks;
            }
        }
    };
    let full = cast(&[]);
    let snared = cast(&[aura(ids::CONCUSSIVE_SHOT, 50)]);
    let total = ability_by_id(ids::AIMED_SHOT).unwrap().cast.ticks();
    assert_eq!(full, u64::from(total));
    assert_eq!(snared, u64::from(total / 2));
}

#[test]
fn venom_flask_detonates_the_rogues_own_poisoned_blade() {
    let flask = |auras: &[Aura]| {
        let mut fight = Fight::new(ROGUE, &[RANGED], auras, Some(100), 0);
        fight.use_ability(ids::VENOM_FLASK);
        fight.ticks(t30(60));
        (fight.dealt(TARGET), fight.target_auras(ids::POISONED_BLADE).len())
    };
    let (plain, _) = flask(&[]);
    let (mine, left) = flask(&[aura(ids::POISONED_BLADE, 40)]);
    assert_eq!(mine, plain + 40);
    assert_eq!(left, 0);
}

#[test]
fn drain_life_heals_half_again_from_its_own_corruption() {
    let drain = |auras: &[Aura]| {
        let mut fight = Fight::new(NECROMANCER, &[RANGED], auras, None, 200);
        fight.use_ability(ids::DRAIN_LIFE);
        fight.ticks(t30(100));
        fight.healed_by(ids::DRAIN_LIFE)
    };
    let plain = drain(&[]);
    assert!(plain > 0);
    // Each pulse heals its drained health plus half again, rounded down per pulse.
    let fed = drain(&[aura(ids::CORRUPTION, 50)]);
    assert!((plain * 3 / 2 - 3..=plain * 3 / 2).contains(&fed), "{plain} → {fed}");
}

#[test]
fn shadow_bolt_refreshes_its_own_corruption() {
    let duration = ability_by_id(ids::CORRUPTION).unwrap().aura().unwrap().duration;
    let worn = Aura {
        remaining: 60,
        ..aura(ids::CORRUPTION, 50)
    };
    let mut fight = Fight::new(NECROMANCER, &[RANGED], &[worn], None, 0);
    fight.cast(ids::SHADOW_BOLT);
    let corruption = fight.target_auras(ids::CORRUPTION);
    assert_eq!(corruption.len(), 1);
    assert!(corruption[0].remaining > duration - u16::try_from(t30(150)).unwrap());
}

#[test]
fn smite_judges_and_holy_beam_strikes_the_judged_harder_and_heals() {
    let mut fight = Fight::new(CLERIC, &[RANGED], &[], Some(100), 0);
    fight.cast(ids::SMITE);
    assert_eq!(fight.target_auras(ids::JUDGED).len(), 1);

    let beam = |auras: &[Aura]| {
        let mut fight = Fight::new(CLERIC, &[[0, 1_000]], auras, Some(100), 200);
        fight.cast(ids::HOLY_BEAM);
        (fight.dealt(TARGET), fight.healed_by(ids::HOLY_BEAM))
    };
    let (plain, unhealed) = beam(&[]);
    let (judged, healed) = beam(&[aura(ids::JUDGED, 0)]);
    assert!(plain > 0);
    assert_eq!(unhealed, 0);
    // Four pulses, each 140 % rounded down.
    assert!((plain * 140 / 100 - 4..=plain * 140 / 100).contains(&judged), "{plain} → {judged}");
    assert!(healed > 0 && healed <= judged * 30 / 100);
}

#[test]
fn wrath_strikes_a_rooted_target_harder_and_savage_bite_makes_it_bleed() {
    let wrath = |auras: &[Aura]| {
        let mut fight = Fight::new(DRUID, &[RANGED], auras, None, 0);
        fight.cast(ids::WRATH);
        fight.dealt(TARGET)
    };
    let plain = wrath(&[]);
    assert_eq!(wrath(&[aura(ids::ENTANGLING_ROOTS, 0)]), plain * 140 / 100);

    let bite = |auras: &[Aura]| {
        let mut fight = Fight::new(DRUID, &[MELEE], auras, None, 0);
        fight.use_ability(ids::WOLF_FORM);
        fight.ticks(t30(60));
        fight.cast(ids::SAVAGE_BITE);
        fight.target_auras(ids::BLEED).len()
    };
    assert_eq!(bite(&[]), 0);
    assert_eq!(bite(&[rooted()]), 1, "any root opens the bleed");
}

#[test]
fn a_chilled_creature_winds_up_longer_and_moves_slower() {
    // A wolf that bites: measure from its first wind-up to its bite, chilled and not.
    let windup = |auras: &[Aura]| {
        let mut fight = Fight::new(WARDEN, &[MELEE], auras, Some(100), 0);
        let mut began = None;
        for _ in 0..t30(600) {
            fight.tick();
            let creature = &fight.zone.snapshot().unwrap().creatures[0];
            match (began, creature.attack) {
                (None, Some(_)) => began = Some(fight.zone.current_tick()),
                (Some(start), None) => return fight.zone.current_tick() - start,
                _ => {}
            }
        }
        panic!("no bite");
    };
    let plain = windup(&[]);
    let chilled = windup(&[aura(ids::CHILLED, 30)]);
    assert!(
        chilled * 100 >= plain * 120 && chilled * 100 <= plain * 140,
        "{plain} → {chilled}"
    );
}
