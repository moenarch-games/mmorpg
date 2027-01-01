//! A player as admission leaves it, for tests and workloads that place players themselves.
use mmorpg_core::{CanonicalPlayerCombat, CanonicalPlayerSnapshot};

/// Player `id` in spawn slot `slot`, standing still with its centre at `position` (units).
pub fn fresh_player(id: u32, slot: u16, position: [i32; 3]) -> CanonicalPlayerSnapshot {
    CanonicalPlayerSnapshot {
        copper: 0,
        player_id: id,
        position: mmorpg_core::physics::from_units(position),
        velocity: [0.0; 3],
        trim: mmorpg_core::physics::Trim::NONE,
        facing: 0,
        forward: 0,
        strafe: 0,
        jump_pending: false,
        rise: 0,
        breath: mmorpg_core::Breath::FULL,
        last_sequence: 0,
        spawn_slot: slot,
        inventory: mmorpg_core::Inventory::default(),
        inventory_revision: 1,
        equipment: mmorpg_core::Equipment::default(),
        combat: CanonicalPlayerCombat::default(),
        chat_ready_at: 0,
        chat: Vec::new(),
        quests: mmorpg_core::QuestLog::default(),
        waystones: mmorpg_core::WaystoneSet::EMPTY,
        discoveries: std::collections::BTreeSet::new(),
        mastery: mmorpg_core::WeaponMastery::default(),
        practice: Vec::new(),
        caches: std::collections::BTreeSet::new(),
        rares: std::collections::BTreeSet::new(),
        character: None,
        depths: mmorpg_core::DepthsRecord::default(),
        appearance: mmorpg_core::Appearance::DEFAULT,
        reset_cooldown: 0,
    }
}
