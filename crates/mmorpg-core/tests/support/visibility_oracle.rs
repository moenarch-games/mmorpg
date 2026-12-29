//! Exhaustive XZ semantics. This development-only reference never uses index
//! buckets. It covers zones whose units are all players (no creatures or
//! NPCs), which the interest workloads and sequences use.
use mmorpg_core::unit::{health_percent, player_damage, player_max_health};
use mmorpg_core::{
    CanonicalPlayerSnapshot, CanonicalZoneSnapshot, EntityFlags, EntityKind, EntityRef,
    EntitySnapshot, INTEREST_RADIUS_UNITS, MAX_VISIBLE_ENTITIES, ViewerState, ZoneSnapshot,
};

/// Every player within the inclusive radius: the observer first, its target
/// next, then by `(squared XZ distance, kind, id)`, keeping at most the
/// relevance cap.
pub fn exhaustive_projection(
    canonical: &CanonicalZoneSnapshot,
    observer: &CanonicalPlayerSnapshot,
) -> ZoneSnapshot {
    assert!(
        canonical.creatures.is_empty(),
        "the oracle covers players only"
    );
    let distance_squared = |candidate: &CanonicalPlayerSnapshot| {
        let (candidate_at, observer_at) = (
            mmorpg_core::physics::to_units(candidate.position),
            mmorpg_core::physics::to_units(observer.position),
        );
        let dx = i128::from(candidate_at[0]) - i128::from(observer_at[0]);
        let dz = i128::from(candidate_at[2]) - i128::from(observer_at[2]);
        dx * dx + dz * dz
    };
    let viewer = EntityRef::Player(observer.player_id);
    let mut relevant: Vec<_> = canonical
        .players
        .iter()
        .filter(|candidate| distance_squared(candidate) <= i128::from(INTEREST_RADIUS_UNITS).pow(2))
        .collect();
    relevant.sort_by_key(|candidate| {
        let entity = EntityRef::Player(candidate.player_id);
        let class = if entity == viewer {
            0
        } else if observer.combat.target == Some(entity) {
            1
        } else {
            2
        };
        (class, distance_squared(candidate), candidate.player_id)
    });
    let combat = &observer.combat;
    let target_of_target = match combat.target {
        Some(EntityRef::Player(target)) => canonical
            .players
            .iter()
            .find(|player| player.player_id == target)
            .and_then(|player| player.combat.target),
        _ => None,
    };
    ZoneSnapshot {
        doors: canonical
            .doors
            .iter()
            .map(|door| mmorpg_core::DoorView {
                door: door.door,
                open: door.open,
            })
            .collect(),
        loot: None,
        // The oracle's workloads fire no projectiles.
        projectiles: Vec::new(),
        // … and break no props (#288).
        debris: Vec::new(),
        loads: Vec::new(),
        content_revision: canonical.content_revision,
        acknowledged_sequence: observer.last_sequence,
        viewer_id: observer.player_id,
        inventory_revision: observer.inventory_revision,
        inventory: Some(observer.inventory.clone()),
        equipment: Some(observer.equipment),
        // The oracle's content has no quests.
        quests: Some(mmorpg_core::QuestSheet {
            class: combat.abilities.class.map(|choice| choice.class),
            level: combat.level,
            ..Default::default()
        }),
        zone_id: canonical.zone_id,
        tick: canonical.tick,
        viewer: ViewerState {
            fight: None,
            training: None,
            claimed_encounter: None,
            copper: observer.copper,
            experience: combat.experience,
            experience_to_next_level: mmorpg_core::experience_to_next_level(combat.level).unwrap(),
            health: combat.health,
            max_health: max_health(observer),
            level: combat.level,
            dead: combat.health == 0,
            in_combat: combat.combat_timer > 0,
            weapon_drawn: combat.weapon_drawn,
            target: combat.target,
            // The oracle's players never choose a class.
            class: None,
            resource: None,
            cast: None,
            global_cooldown: 0,
            global_cooldown_total: 0,
            reset_cooldown: 0,
            hold: None,
            damage: {
                let bonus = observer.equipment.totals().damage_bonus(None);
                player_damage(combat.level).map(|end| end + bonus)
            },
            // Classless players never protect.
            guard: mmorpg_core::GuardView {
                raised: combat.abilities.guard.raised,
                protecting: false,
                broken: combat.abilities.guard.broken,
            },
            // Only Wardens have a melee stance.
            stance: None,
            combo: None,
            breath: mmorpg_core::water::BREATH_MAX_TICKS,
            // Only Clerics store harm (#936).
            reckoning: 0,
            mastery: observer.mastery,
            footing: combat.footing,
            // The canonical body's exact velocity in subunits per tick, as the zone projects it.
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            velocity: observer
                .velocity
                .map(|axis| (axis * mmorpg_core::physics::SUBUNITS_PER_UNIT as f32).round() as i32),
            waystones: observer.waystones.clone(),
            discoveries: observer.discoveries.clone(),
            rares: observer.rares.clone(),
            // The workloads buy nothing from a limited offer (#1589).
            vendor_limits: Vec::new(),
        },
        cooldowns: Vec::new(),
        auras: Vec::new(),
        target_of_target,
        target_detail: mmorpg_core::TargetDetail::default(),
        events: combat.events.clone(),
        chat: Vec::new(),
        entities: relevant
            .into_iter()
            .take(MAX_VISIBLE_ENTITIES)
            .map(|candidate| EntitySnapshot {
                kind: EntityKind::Player,
                id: candidate.player_id,
                appearance: 0,
                position: mmorpg_core::physics::to_units(candidate.position),
                velocity: mmorpg_core::physics::to_units(candidate.velocity)
                    .map(|component| component.clamp(-128, 127) as i8),
                facing: candidate.facing,
                level: candidate.combat.level,
                health_percent: health_percent(candidate.combat.health, max_health(candidate)),
                flags: EntityFlags {
                    dead: candidate.combat.health == 0,
                    in_combat: candidate.combat.combat_timer > 0,
                    weapon_drawn: candidate.combat.weapon_drawn,
                    weapon: Some(weapon(candidate)),
                    named_weapon: candidate
                        .equipment
                        .item(mmorpg_core::EquipmentSlot::MainHand)
                        .and_then(mmorpg_core::item_find)
                        .and_then(|find| find.named),
                    great_weapon: candidate
                        .equipment
                        .item(mmorpg_core::EquipmentSlot::MainHand)
                        .and_then(mmorpg_core::GreatWeapon::of_item),
                    off_hand: candidate
                        .equipment
                        .item(mmorpg_core::EquipmentSlot::OffHand)
                        .is_some(),
                    airborne: candidate.combat.landing.airborne,
                    targets_viewer: candidate.player_id != observer.player_id
                        && candidate.combat.target == Some(viewer),
                    ..EntityFlags::default()
                },
            })
            .collect(),
        pieces: Vec::new(),
        depleted_veins: Vec::new(),
        seals: Vec::new(),
        wards: Vec::new(),
        summoned: Vec::new(),
        traps: Vec::new(),
        raid: None,
        party: None,
        depths_loot: None,
        fight_poses: Vec::new(),
        foe_poses: Vec::new(),
        looks: Vec::new(),
    }
}

/// Level health plus the equipped stamina's bonus.
fn max_health(player: &CanonicalPlayerSnapshot) -> u32 {
    player_max_health(player.combat.level) + player.equipment.totals().bonus_health()
}

/// The classless player's melee family: its main-hand weapon's, else bare hands (#914).
fn weapon(player: &CanonicalPlayerSnapshot) -> mmorpg_core::WeaponFamily {
    player
        .equipment
        .item(mmorpg_core::EquipmentSlot::MainHand)
        .and_then(mmorpg_core::item_template)
        .and_then(|template| template.weapon)
        .unwrap_or(mmorpg_core::WeaponFamily::Unarmed)
}
