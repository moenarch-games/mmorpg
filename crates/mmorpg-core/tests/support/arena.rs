//! Minimal combat content for deterministic tests (TEST-010): flat ground,
//! spawn slots along +X from the origin, a graveyard to the south (−Z) and
//! only the creatures and NPCs a test asks for. Shared with
//! `mmorpg-protocol` tests through `#[path]`.
#![allow(dead_code)]

use std::sync::Arc;

use mmorpg_core::{
    CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn, CreatureTemplate,
    CreatureTemplateId, FightAim, FightInput, Npc, NpcId, NpcRole, SpawnGrid, StaticCollider,
    ZoneAreas, ZoneCommand, ZoneContent, ZoneDefinition,
};

pub const WOLF: CreatureTemplateId = CreatureTemplateId::new(1);
pub const BOAR: CreatureTemplateId = CreatureTemplateId::new(2);
pub const GRAVEYARD: [i32; 2] = [0, -3_000];
/// Yaw 0 faces +Z, where tests place creatures.
pub const NORTHWARD: u16 = 0;

/// A level-1 wolf: aggressive, 60-tick swings, 60 s respawn.
pub fn wolf(health: u32, damage: [u16; 2]) -> CreatureTemplate {
    CreatureTemplate {
        id: WOLF,
        name: "Test Wolf".into(),
        family: CreatureFamily::Wolf,
        behaviour: CreatureBehaviour::Aggressive,
        min_level: 1,
        max_level: 1,
        elite: false,
        health,
        health_per_level: 0,
        damage,
        damage_per_level: 0,
        swing_ticks: mmorpg_core::golden::t30(60) as _,
        respawn_ticks: mmorpg_core::golden::t30(1_800) as _,
        half_extents: [40, 45, 40],
    }
}

/// A [`wolf`] of a family that swings the moment it may, without a beast's wind-up (#889).
pub fn brawler(health: u32, damage: [u16; 2]) -> CreatureTemplate {
    CreatureTemplate {
        name: "Test Brawler".into(),
        family: CreatureFamily::Marauder,
        ..wolf(health, damage)
    }
}

/// A neutral level-1 boar.
pub fn boar() -> CreatureTemplate {
    CreatureTemplate {
        id: BOAR,
        name: "Test Boar".into(),
        family: CreatureFamily::Boar,
        behaviour: CreatureBehaviour::Neutral,
        damage: [2, 3],
        ..wolf(40, [2, 3])
    }
}

pub fn spawn(id: u32, template: CreatureTemplateId, position: [i32; 2]) -> CreatureSpawn {
    CreatureSpawn {
        id: CreatureId::new(id),
        template,
        position,
        facing: 0,
        wander_radius: 0,
        levels: None,
    }
}

pub fn npc(id: u32, position: [i32; 2]) -> Npc {
    Npc {
        id: NpcId::new(id),
        name: "Test Guard".into(),
        role: NpcRole::Guard,
        level: 10,
        position,
        facing: 0,
    }
}

/// [`npc`] in `role`.
pub fn resident(id: NpcId, role: NpcRole, position: [i32; 2]) -> Npc {
    Npc {
        role,
        ..npc(id.get(), position)
    }
}

/// 200 m of flat ground with gravity; spawn slot 0 is the origin.
pub fn ground() -> ZoneDefinition {
    ground_with([0, 0], Vec::new())
}

/// [`ground`] with spawn slot 0 at `origin` and `colliders` standing on it.
pub fn ground_with(origin: [i32; 2], colliders: Vec<StaticCollider>) -> ZoneDefinition {
    let floor = StaticCollider {
        id: 1,
        position: [0, -50, 0],
        half_extents: [10_000, 50, 10_000],
    };
    ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin,
            columns: 32,
            spacing: 100,
        },
        std::iter::once(floor).chain(colliders).collect(),
    )
    .expect("test ground is valid")
}

/// One sturdy neutral wolf (creature 1) at `at` on [`ground`], without creature abilities.
pub fn neutral_wolf(health: u32, at: [i32; 2]) -> ZoneContent {
    neutral_wolves(health, &[at])
}

/// [`neutral_wolf`] at each of `spots`.
pub fn neutral_wolves(health: u32, spots: &[[i32; 2]]) -> ZoneContent {
    let template = CreatureTemplate {
        behaviour: CreatureBehaviour::Neutral,
        ..wolf(health, [1, 1])
    };
    let spawns = (1..).zip(spots).map(|(id, &at)| spawn(id, WOLF, at));
    Arc::unwrap_or_clone(arena(vec![template], spawns.collect(), Vec::new()))
        .with_creature_abilities(Default::default())
        .unwrap()
}

pub fn arena(
    templates: Vec<CreatureTemplate>,
    spawns: Vec<CreatureSpawn>,
    npcs: Vec<Npc>,
) -> Arc<ZoneContent> {
    Arc::new(
        ZoneContent::new(
            ground(),
            ZoneAreas::default(),
            templates,
            spawns,
            npcs,
            GRAVEYARD,
        )
        .expect("test arena is valid"),
    )
}
/// [`ground`] with nobody on it, where players fight each other (#679).
pub fn free_for_all() -> ZoneContent {
    Arc::unwrap_or_clone(arena(Vec::new(), Vec::new(), Vec::new()))
        .with_creature_abilities(Vec::new())
        .unwrap()
        .with_player_combat(mmorpg_core::PlayerCombatPolicy::FreeForAll)
}

pub fn walk(facing: u16) -> ZoneCommand {
    ZoneCommand::Move {
        forward: 1,
        strafe: 0,
        facing,
    }
}

pub fn stand(facing: u16) -> ZoneCommand {
    ZoneCommand::Move {
        forward: 0,
        strafe: 0,
        facing,
    }
}

/// The facing from `player` toward `target` and their XZ distance in the player's projection,
/// as a player turns to aim (#517); `None` while either is out of view.
pub fn aim_at(
    zone: &mmorpg_core::ZoneSimulation,
    player: u32,
    target: mmorpg_core::EntityRef,
) -> Option<(u16, i64)> {
    let view = zone.snapshot_for_player(player).ok()?;
    let at = |entity: mmorpg_core::EntityRef| {
        view.entities
            .iter()
            .find(|unit| unit.entity() == entity)
            .map(|unit| unit.position)
    };
    let (me, unit) = (at(mmorpg_core::EntityRef::Player(player))?, at(target)?);
    let (dx, dz) = (unit[0] - me[0], unit[2] - me[2]);
    let facing = mmorpg_core::trig::yaw_from_vector(dx, dz).unwrap_or(0);
    Some((facing, i64::from(dx).pow(2) + i64::from(dz).pow(2)))
}

/// A player pressing attack at `target` (#517): a swing toward it while it stands within the
/// player's standing strike reach in its projection (#1249: where the weapon reaches), a step
/// toward a living one just beyond (within the general melee reach), otherwise nothing,
/// as a player closes the last step and swings once the target is in front of them. In a zone of
/// the fresh fighting rules the attack is the basic input, aimed at the target's centre and held
/// until the target is dead.
pub fn swing_at(
    zone: &mmorpg_core::ZoneSimulation,
    player: u32,
    target: mmorpg_core::EntityRef,
) -> Option<ZoneCommand> {
    let (facing, distance) = aim_at(zone, player, target)?;
    let strike = i64::from(strike_reach(zone, player));
    let fresh = zone.content().fight_rules().is_some();
    let reach = i64::from(mmorpg_core::unit::PLAYER_REACH_UNITS);
    let dead = zone.snapshot_for_player(player).ok().is_some_and(|view| {
        view.entities
            .iter()
            .any(|unit| unit.entity() == target && unit.flags.dead)
    });
    // Stepping forward: a step in (or the player's own walk) that a swing stops first, so it
    // is a standing one.
    let stepping = zone.snapshot().ok().is_some_and(|state| {
        state
            .players
            .iter()
            .any(|p| p.player_id == player && p.forward > 0)
    });
    if distance > reach.pow(2) {
        None
    } else if dead {
        // A corpse: no step toward it; one in reach is swung at as before.
        if stepping {
            Some(stand(facing))
        } else if fresh {
            fight_at(zone, player, target, FightInput::BasicUp)
        } else {
            (distance <= strike.pow(2)).then_some(ZoneCommand::Swing { facing, aim: None })
        }
    } else if distance > strike.pow(2) {
        Some(walk(facing))
    } else if stepping {
        Some(stand(facing))
    } else if fresh {
        fight_at(zone, player, target, FightInput::Basic)
    } else {
        Some(ZoneCommand::Swing { facing, aim: None })
    }
}

/// Lets go of the basic attack [`swing_at`] holds under the fresh fighting rules, as before a
/// weapon is put away.
pub fn let_go() -> ZoneCommand {
    ZoneCommand::Fight {
        input: FightInput::BasicUp,
        aim: FightAim::default(),
    }
}

/// Class slot `slot` of the fresh fighting rules, aimed at `target` as [`fight_at`] aims.
pub fn slot_at(
    zone: &mmorpg_core::ZoneSimulation,
    player: u32,
    target: mmorpg_core::EntityRef,
    slot: u8,
) -> Option<ZoneCommand> {
    fight_at(zone, player, target, FightInput::Ability(slot))
}

/// `input` of the fresh fighting rules, aimed from `player`'s centre at `target`'s in the player's
/// projection; `None` while either is out of view.
pub fn fight_at(
    zone: &mmorpg_core::ZoneSimulation,
    player: u32,
    target: mmorpg_core::EntityRef,
    input: FightInput,
) -> Option<ZoneCommand> {
    let view = zone.snapshot_for_player(player).ok()?;
    let at = |entity: mmorpg_core::EntityRef| {
        let mut units = view.entities.iter();
        units
            .find(|unit| unit.entity() == entity)
            .map(|unit| unit.position)
    };
    let aim = FightAim::between(at(mmorpg_core::EntityRef::Player(player))?, at(target)?)?;
    Some(ZoneCommand::Fight { input, aim })
}

/// The shortest reach of `player`'s standing chain strikes with its projected weapon family, a
/// little inside it so a target at the edge is surely covered.
pub fn strike_reach(zone: &mmorpg_core::ZoneSimulation, player: u32) -> i32 {
    let family = zone
        .snapshot_for_player(player)
        .ok()
        .and_then(|view| {
            view.entities
                .iter()
                .find(|unit| unit.entity() == mmorpg_core::EntityRef::Player(player))
                .and_then(|unit| unit.flags.weapon)
        })
        .unwrap_or(mmorpg_core::WeaponFamily::Unarmed);
    let row = mmorpg_core::FamilyMelee::of(family);
    row.chain
        .iter()
        .map(|strike| strike.reach_units)
        .min()
        .unwrap_or(0)
        - 10
}

/// The player turns in place to face `target` (#517), keeping still; `stand(0)` while it is out
/// of view.
pub fn face(
    zone: &mmorpg_core::ZoneSimulation,
    player: u32,
    target: mmorpg_core::EntityRef,
) -> ZoneCommand {
    stand(aim_at(zone, player, target).map_or(0, |(facing, _)| facing))
}
