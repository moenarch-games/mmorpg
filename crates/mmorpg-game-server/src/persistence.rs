//! Production persistence composition (TECH-003/004/005). Storage never owns game rules.
mod backend;
mod checkpoints;
mod global_worker;
mod serving;
pub(crate) use serving::serve_trusted_lan_host;
pub use serving::{
    HandoffSettings, migrate_postgres_schemas, repair_postgres_directories,
    serve_postgres_character_host, upgrade_postgres_world,
};
mod hosted;
mod operator;
#[cfg(feature = "postgres")]
pub(crate) mod postgres;
#[cfg(test)]
mod recovery_tests;
mod replication;
#[cfg(test)]
mod transfer_tests;
mod turns;
mod upgrade;
#[cfg(test)]
mod upgrade_tests;
mod wal;
pub use wal::{Logged, SelectiveWork, WalWork, classify, evidence_frame, evidence_outcome_frame};
mod zone_lifecycle;

use mmorpg_characters::CharacterLease;
use mmorpg_core::CharacterRecord;
use std::{collections::BTreeSet, error::Error, fmt};

/// Stable entitlement identity, authored from durable world/character identities.
#[derive(Clone, Debug)]
pub struct GrantId {
    value: String,
    reward: Option<mmorpg_core::RewardKey>,
}
impl PartialEq for GrantId {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}
impl Eq for GrantId {}
impl PartialOrd for GrantId {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for GrantId {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.value.cmp(&other.value)
    }
}
impl GrantId {
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidGrantId> {
        let value = value.into();
        if value.is_empty()
            || value.len() > 256
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_:./".contains(&byte))
        {
            return Err(InvalidGrantId);
        }
        Ok(Self {
            value,
            reward: None,
        })
    }
    pub(crate) fn for_reward(
        world: &str,
        zone: mmorpg_core::ZoneId,
        character: &mmorpg_core::CharacterId,
        key: mmorpg_core::RewardKey,
    ) -> Result<Self, InvalidGrantId> {
        key.validate().map_err(|_| InvalidGrantId)?;
        let mut id = Self::reward_id(world, zone, character, key)?;
        id.reward = Some(key);
        Ok(id)
    }
    fn reward_id(
        world: &str,
        zone: mmorpg_core::ZoneId,
        character: &mmorpg_core::CharacterId,
        key: mmorpg_core::RewardKey,
    ) -> Result<Self, InvalidGrantId> {
        use mmorpg_core::RewardKey;
        let suffix = match key {
            RewardKey::KillExperience { creature, life } => {
                format!("creature/{}/{life}/experience", creature.get())
            }
            RewardKey::KillObjective {
                creature,
                life,
                quest,
                objective,
            } => format!(
                "creature/{}/{life}/quest/{}/{objective}",
                creature.get(),
                quest.get()
            ),
            RewardKey::LootMoney { creature, life } => {
                format!("creature/{}/{life}/money", creature.get())
            }
            RewardKey::LootItem { creature, life } => {
                format!("creature/{}/{life}/item", creature.get())
            }
            RewardKey::LootQuestItem {
                creature,
                life,
                item,
            } => format!(
                "creature/{}/{life}/quest-item/{}",
                creature.get(),
                item.get()
            ),
            RewardKey::QuestCompletion { quest } => {
                return Self::new(format!(
                    "character/{}/quest/{}/complete",
                    character.as_str(),
                    quest.get()
                ));
            }
            RewardKey::RaidParticipation { incident } => format!("raid/{incident}/participation"),
            RewardKey::RaidDefence { incident } => format!("raid/{incident}/defence"),
            RewardKey::CartDefence { incident } => format!("cart/{incident}/defence"),
            RewardKey::Discovery { area } => format!("discovery/{}", area.get()),
            RewardKey::Cache { cache } => format!("cache/{cache}"),
            RewardKey::Rare { rare } => format!("rare/{rare}"),
        };
        if key.world_owned() {
            Self::new(format!("world/{world}/zone/{}/{suffix}", zone.get()))
        } else {
            Self::new(format!(
                "character/{}/world/{world}/zone/{}/{suffix}",
                character.as_str(),
                zone.get()
            ))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.value
    }
    pub(crate) fn reward_key(&self) -> Option<mmorpg_core::RewardKey> {
        self.reward
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidGrantId;
impl fmt::Display for InvalidGrantId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid durable grant identity")
    }
}
impl Error for InvalidGrantId {}

/// Already-authorized core facts. No reward calculation occurs in storage.
#[derive(Clone)]
pub(crate) struct CharacterWrite {
    pub lease: CharacterLease,
    pub expected_revision: u64,
    pub record: CharacterRecord,
    pub grants: BTreeSet<GrantId>,
    pub release: bool,
}

/// A handoff one tick begins (#1139): its source zone froze the character
/// held under `lease` toward `to` with `transfer`.
#[derive(Clone)]
pub(crate) struct HandoffBegin {
    pub lease: CharacterLease,
    pub transfer: mmorpg_core::CharacterTransfer,
    pub to: mmorpg_characters::LeaseHolder,
}

/// The transfer steps one tick commits with its journal row and character
/// writes, under the same zone-grant fence (#1139).
#[derive(Clone, Default)]
pub(crate) struct TickTransfers {
    /// Taken-back handoffs, cancelled before any write.
    pub cancels: Vec<(mmorpg_core::CharacterId, mmorpg_core::TransferId)>,
    pub begins: Vec<HandoffBegin>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{CharacterId, CreatureId, QuestId, RewardKey, ZoneId};
    #[test]
    fn grant_identity_separates_world_entitlements_and_personal_progression() {
        let first = CharacterId::new("first").unwrap();
        let second = CharacterId::new("second").unwrap();
        let creature = CreatureId::new(1);
        let money = RewardKey::LootMoney { creature, life: 2 };
        let xp = RewardKey::KillExperience { creature, life: 2 };
        let zone = ZoneId::new(1);
        assert_eq!(
            GrantId::for_reward("world-a", zone, &first, money).unwrap(),
            GrantId::for_reward("world-a", zone, &second, money).unwrap()
        );
        assert_ne!(
            GrantId::for_reward("world-a", zone, &first, xp).unwrap(),
            GrantId::for_reward("world-a", zone, &second, xp).unwrap()
        );
        let quest = RewardKey::QuestCompletion {
            quest: QuestId::new(1),
        };
        assert_eq!(
            GrantId::for_reward("world-a", zone, &first, quest).unwrap(),
            GrantId::for_reward("world-b", ZoneId::new(2), &first, quest).unwrap()
        );
    }
}
