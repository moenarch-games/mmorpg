//! Deterministic entitlement receipts. The core decides whether a reward may be
//! applied; storage later commits the emitted IDs with the resulting character
//! facts. Durable character/world identity prefixes belong to the host adapter.
//!
//! Reward capacity never aborts a tick (#1112, Atlas 3.2.i1112). A reward a player asks
//! for (claiming corpse loot, turning in a quest) that does not fit is refused with
//! [`crate::ErrorCode::RewardsBusy`]; a cache or a discovery that does not fit simply waits,
//! like a cache behind a full bag. A reward the zone pays on its own (kill credit, raid and
//! cart payouts) that does not fit joins the canonical [`RewardHistory::deferred`] backlog and
//! is paid first thing in a later tick, oldest first.
//!
//! Incident receipts expire (#1128, Atlas 3.2.i1128). A raid or cart incident's receipt is
//! dropped once that incident can no longer pay: its number is below the zone's
//! [`IncidentFloors`], a pure function of canonical state. Like a creature's earlier lives, an
//! expired incident never recurs in a running authority, so a character's receipts stay bounded
//! by content plus the incidents still able to pay.
use crate::{AreaId, CreatureId, ItemId, MAX_PLAYERS_PER_ZONE, PlayerId, QuestId, ZoneError};
use std::collections::{BTreeMap, BTreeSet};

/// The receipts a zone reserves for each character it can hold (#1112): a full zone of
/// characters with this many receipts each fits the default bound.
pub const RECEIPTS_PER_CHARACTER: u32 = 256;
/// Default zone-wide receipt bound: [`RECEIPTS_PER_CHARACTER`] for each of the zone's
/// [`MAX_PLAYERS_PER_ZONE`] players.
pub const DEFAULT_MAX_KNOWN_RECEIPTS: u32 = MAX_PLAYERS_PER_ZONE as u32 * RECEIPTS_PER_CHARACTER;
/// Zone payouts one player can earn in a single tick at most (a raid's participation and
/// defence, a cart defence and a kill), so the default tick bound pays a full zone at once.
pub const ZONE_PAYOUTS_PER_PLAYER: u16 = 4;
/// Default per-tick grant bound: [`ZONE_PAYOUTS_PER_PLAYER`] for each of the zone's players.
pub const DEFAULT_MAX_TICK_GRANTS: u16 = MAX_PLAYERS_PER_ZONE as u16 * ZONE_PAYOUTS_PER_PLAYER;
/// Deferred zone payouts a zone holds at most: eight for each player it can hold. Only
/// limits configured below the defaults, or a zone whose receipt bound is exhausted, reach
/// it; a payout beyond it is withheld without consuming its receipt.
pub const MAX_DEFERRED_REWARDS: usize = MAX_PLAYERS_PER_ZONE * 8;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RewardKey {
    KillExperience {
        creature: CreatureId,
        life: u64,
    },
    KillObjective {
        creature: CreatureId,
        life: u64,
        quest: QuestId,
        objective: u8,
    },
    LootMoney {
        creature: CreatureId,
        life: u64,
    },
    LootItem {
        creature: CreatureId,
        life: u64,
    },
    LootQuestItem {
        creature: CreatureId,
        life: u64,
        item: ItemId,
    },
    QuestCompletion {
        quest: QuestId,
    },
    /// A night raid's participation reward (#531): once per incident and character.
    RaidParticipation {
        incident: u32,
    },
    /// A defended night raid's bonus (#916): once per incident and character.
    RaidDefence {
        incident: u32,
    },
    /// The first visit to a discovery area (#916): once per area and character.
    Discovery {
        area: AreaId,
    },
    /// An opened discovery cache (#913): once per cache and character.
    Cache {
        cache: u32,
    },
    /// Defending a merchant's cart from its ambush (#992): once per incident and character.
    CartDefence {
        incident: u32,
    },
    /// A rare enemy recorded in the journal (#1388): once per rare and character.
    Rare {
        rare: u32,
    },
}
impl RewardKey {
    #[must_use]
    pub const fn world_owned(self) -> bool {
        matches!(
            self,
            Self::LootMoney { .. } | Self::LootItem { .. } | Self::LootQuestItem { .. }
        )
    }
    /// Whether the zone pays this reward on its own, so it waits in the deferred backlog when
    /// its tick has no room (#1112).
    #[must_use]
    pub const fn zone_paid(self) -> bool {
        matches!(
            self,
            Self::KillExperience { .. }
                | Self::KillObjective { .. }
                | Self::RaidParticipation { .. }
                | Self::RaidDefence { .. }
                | Self::CartDefence { .. }
        )
    }
    #[must_use]
    pub const fn creature_life(self) -> Option<(CreatureId, u64)> {
        match self {
            Self::KillExperience { creature, life }
            | Self::KillObjective { creature, life, .. }
            | Self::LootMoney { creature, life }
            | Self::LootItem { creature, life }
            | Self::LootQuestItem { creature, life, .. } => Some((creature, life)),
            Self::QuestCompletion { .. }
            | Self::RaidParticipation { .. }
            | Self::RaidDefence { .. }
            | Self::Discovery { .. }
            | Self::Cache { .. }
            | Self::CartDefence { .. }
            | Self::Rare { .. } => None,
        }
    }
    pub fn validate(self) -> Result<(), ZoneError> {
        if self.creature_life().is_some_and(|(_, life)| life == 0) {
            return Err(ZoneError::new("reward creature life must be nonzero"));
        }
        match self {
            Self::KillObjective {
                quest, objective, ..
            } if quest.get() == 0 || usize::from(objective) >= crate::MAX_QUEST_OBJECTIVES => {
                Err(ZoneError::new("invalid reward quest objective"))
            }
            Self::QuestCompletion { quest } if quest.get() == 0 => {
                Err(ZoneError::new("invalid reward quest"))
            }
            Self::RaidParticipation { incident: 0 }
            | Self::RaidDefence { incident: 0 }
            | Self::CartDefence { incident: 0 } => {
                Err(ZoneError::new("invalid reward raid incident"))
            }
            Self::Cache { cache: 0 } => Err(ZoneError::new("invalid reward cache")),
            Self::Rare { rare: 0 } => Err(ZoneError::new("invalid reward rare")),
            _ => Ok(()),
        }
    }
}

/// The oldest raid and cart incidents that can still pay from a zone state on (#1128): an
/// incident below its floor can never pay again, so its receipts expire. A higher number is
/// still to come, or (after a weaker world restore) was paid before the restore and must stay
/// refused. Incident numbers belong to one zone of one world: the zone counts its raids and its
/// cart days itself, and the durable grant identity prefixes them with the world and zone.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IncidentFloors {
    /// The oldest raid incident still able to pay: the running one, or the last lost one while
    /// its aid tasks are open, otherwise the next one.
    pub raid: u32,
    /// The oldest cart day still able to pay: the coming tick's day until its ambush hold ends,
    /// otherwise the next day.
    pub cart: u32,
}
impl IncidentFloors {
    /// Whether `key` may still be paid: every key that is no incident's always may.
    #[must_use]
    pub const fn can_pay(self, key: RewardKey) -> bool {
        match key {
            RewardKey::RaidParticipation { incident } | RewardKey::RaidDefence { incident } => {
                incident >= self.raid
            }
            RewardKey::CartDefence { incident } => incident >= self.cart,
            _ => true,
        }
    }
    /// The expired receipts of each incident kind, as `from..below` key ranges: incident keys
    /// order by their number within their kind.
    fn expired_ranges(self) -> [(RewardKey, RewardKey); 3] {
        [
            (
                RewardKey::RaidParticipation { incident: 0 },
                RewardKey::RaidParticipation {
                    incident: self.raid,
                },
            ),
            (
                RewardKey::RaidDefence { incident: 0 },
                RewardKey::RaidDefence {
                    incident: self.raid,
                },
            ),
            (
                RewardKey::CartDefence { incident: 0 },
                RewardKey::CartDefence {
                    incident: self.cart,
                },
            ),
        ]
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct RewardGrant {
    pub player: PlayerId,
    pub key: RewardKey,
}

/// What a deferred zone payout pays once it fits (#1112). A kill objective pays nothing
/// here: its quest progress is re-read when it is paid.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct RewardPayout {
    pub experience: u32,
    pub copper: u32,
}

/// A zone payout that did not fit its tick (#1112). The backlog orders entries by the tick
/// they were earned in, then recipient and key, so a recovered zone pays them in exactly the
/// order the unbroken run does.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DeferredReward {
    pub since: u64,
    pub grant: RewardGrant,
    pub payout: RewardPayout,
}

/// Exact consumed receipts, this completed tick's newly granted receipts and the zone
/// payouts still waiting for room. Limits are supplied by host configuration and persisted
/// for deterministic replay. A bound never evicts a still-relevant ID and never fails a
/// tick: callers ask [`Self::fits`] first and refuse, wait or defer (#1112).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RewardHistory {
    pub max_known_ids: u32,
    pub max_tick_grants: u16,
    pub world: BTreeSet<RewardKey>,
    pub players: BTreeMap<PlayerId, BTreeSet<RewardKey>>,
    pub grants: BTreeSet<RewardGrant>,
    /// Zone payouts waiting for room, oldest first; at most [`MAX_DEFERRED_REWARDS`].
    pub deferred: BTreeSet<DeferredReward>,
}
impl RewardHistory {
    pub fn new(max_known_ids: u32, max_tick_grants: u16) -> Result<Self, ZoneError> {
        if max_known_ids == 0 || max_tick_grants == 0 {
            return Err(ZoneError::new("reward tracking limits must be nonzero"));
        }
        Ok(Self {
            max_known_ids,
            max_tick_grants,
            world: BTreeSet::new(),
            players: BTreeMap::new(),
            grants: BTreeSet::new(),
            deferred: BTreeSet::new(),
        })
    }
    #[must_use]
    pub fn known_count(&self) -> usize {
        self.world.len() + self.players.values().map(BTreeSet::len).sum::<usize>()
    }
    /// New receipts this tick can still record: the smaller of the tick's remaining grants
    /// and the zone's remaining receipts.
    #[must_use]
    pub fn room(&self) -> usize {
        let grants = usize::from(self.max_tick_grants).saturating_sub(self.grants.len());
        let known = (self.max_known_ids as usize).saturating_sub(self.known_count());
        grants.min(known)
    }
    /// Whether `receipts` new receipts fit this tick.
    #[must_use]
    pub fn fits(&self, receipts: usize) -> bool {
        self.room() >= receipts
    }
    #[must_use]
    pub fn allows(&self, player: PlayerId, key: RewardKey) -> bool {
        if key.world_owned() {
            !self.world.contains(&key)
        } else {
            !self
                .players
                .get(&player)
                .is_some_and(|keys| keys.contains(&key))
                && !self.is_deferred(player, key)
        }
    }
    /// Whether the payout already waits in the backlog. Only zone-paid keys can, so other
    /// lookups never scan it.
    fn is_deferred(&self, player: PlayerId, key: RewardKey) -> bool {
        key.zone_paid()
            && !self.deferred.is_empty()
            && self
                .deferred
                .iter()
                .any(|entry| entry.grant == RewardGrant { player, key })
    }
    /// Load already committed receipts before character activation. Loading does
    /// not emit a new grant and is idempotent across paged trusted inputs. A receipt
    /// beyond the zone's bound refuses the admission it belongs to (#1112).
    pub fn load(&mut self, player: PlayerId, key: RewardKey) -> Result<(), ZoneError> {
        key.validate()?;
        if player == 0 {
            return Err(ZoneError::new("reward recipient must be nonzero"));
        }
        if !self.allows(player, key) {
            return Ok(());
        }
        if self.known_count() >= self.max_known_ids as usize {
            return Err(ZoneError::new(
                "the zone's reward receipt bound cannot hold this character's stored receipts",
            ));
        }
        self.insert(player, key);
        Ok(())
    }
    fn insert(&mut self, player: PlayerId, key: RewardKey) {
        if key.world_owned() {
            self.world.insert(key);
        } else {
            self.players.entry(player).or_default().insert(key);
        }
    }
    /// Called only after the core has accepted the reward and checked [`Self::fits`], so
    /// an error here is a broken core invariant, never a capacity outcome.
    pub fn record(&mut self, player: PlayerId, key: RewardKey) -> Result<(), ZoneError> {
        if !self.allows(player, key) {
            return Err(ZoneError::new("reward already consumed"));
        }
        if !self.fits(1) {
            return Err(ZoneError::new("reward recorded without room"));
        }
        key.validate()?;
        if player == 0 {
            return Err(ZoneError::new("reward recipient must be nonzero"));
        }
        self.insert(player, key);
        self.grants.insert(RewardGrant { player, key });
        Ok(())
    }
    /// Queues a zone payout for a later tick. Beyond [`MAX_DEFERRED_REWARDS`] the payout is
    /// withheld without consuming its receipt; `false` then, so the caller tells its player
    /// (#1153).
    pub fn defer(
        &mut self,
        since: u64,
        player: PlayerId,
        key: RewardKey,
        payout: RewardPayout,
    ) -> bool {
        if self.deferred.len() >= MAX_DEFERRED_REWARDS {
            return false;
        }
        self.deferred.insert(DeferredReward {
            since,
            grant: RewardGrant { player, key },
            payout,
        });
        true
    }
    /// Records a departing player's waiting payout (#1153): it may exceed the tick's grant
    /// bound by up to [`MAX_DEFERRED_REWARDS`], the most a backlog can hold, so a logout or a
    /// handoff commits it with the player's last record instead of losing it. The zone's
    /// receipt bound still holds; `false` when it is full.
    fn record_departure(&mut self, player: PlayerId, key: RewardKey) -> Result<bool, ZoneError> {
        if !self.allows(player, key) {
            return Err(ZoneError::new("reward already consumed"));
        }
        if self.known_count() >= self.max_known_ids as usize
            || self.grants.len() >= usize::from(self.max_tick_grants) + MAX_DEFERRED_REWARDS
        {
            return Ok(false);
        }
        key.validate()?;
        self.insert(player, key);
        self.grants.insert(RewardGrant { player, key });
        Ok(true)
    }
    /// Clears the completed tick's grants. A receipt one of them emitted for an incident that
    /// can no longer pay expires with it (#1128): it stayed only so the tick's grants each had
    /// their receipt. Returns the receipts dropped.
    pub fn begin_tick(&mut self, floors: IncidentFloors) -> usize {
        let mut dropped = 0;
        for grant in std::mem::take(&mut self.grants) {
            if !floors.can_pay(grant.key)
                && self
                    .players
                    .get_mut(&grant.player)
                    .is_some_and(|keys| keys.remove(&grant.key))
            {
                dropped += 1;
            }
        }
        dropped
    }
    /// Drops every receipt of an incident below `floors` (#1128), except those this tick
    /// emitted, which expire as the next tick begins ([`Self::begin_tick`]). Returns the work:
    /// one visit per player with receipts plus one per dropped receipt.
    pub fn expire_incidents(&mut self, floors: IncidentFloors) -> usize {
        let Self {
            players, grants, ..
        } = self;
        let mut visited = 0;
        for (&player, keys) in players.iter_mut() {
            visited += 1;
            for (from, below) in floors.expired_ranges() {
                if keys.range(from..below).next().is_none() {
                    continue;
                }
                let expired: Vec<RewardKey> = keys
                    .range(from..below)
                    .copied()
                    .filter(|&key| !grants.contains(&RewardGrant { player, key }))
                    .collect();
                for key in expired {
                    keys.remove(&key);
                    visited += 1;
                }
            }
        }
        visited
    }
    /// Earlier lives can never recur in a running authority. Explicit weaker
    /// world restore must reload relevant durable receipts before activation.
    pub fn spawned(&mut self, creature: CreatureId, life: u64) {
        let keep = |key: &RewardKey| {
            !key.creature_life()
                .is_some_and(|(id, previous)| id == creature && previous < life)
        };
        self.world.retain(keep);
        for keys in self.players.values_mut() {
            keys.retain(keep);
        }
    }
    /// A departing player's receipts, grants and still deferred payouts leave with it; an
    /// unpaid payout never consumed its receipt.
    pub fn remove_player(&mut self, player: PlayerId) {
        self.players.remove(&player);
        self.grants.retain(|grant| grant.player != player);
        if !self.deferred.is_empty() {
            self.deferred.retain(|entry| entry.grant.player != player);
        }
    }
    pub fn validate(&self) -> Result<(), ZoneError> {
        if self.players.len() > crate::MAX_PLAYERS_PER_ZONE
            || self.max_known_ids == 0
            || self.max_tick_grants == 0
            || self.known_count() > self.max_known_ids as usize
            // A departure may pay a whole backlog past the tick's bound (#1153).
            || self.grants.len() > usize::from(self.max_tick_grants) + MAX_DEFERRED_REWARDS
            || self.deferred.len() > MAX_DEFERRED_REWARDS
        {
            return Err(ZoneError::new("invalid reward history limits"));
        }
        for key in &self.world {
            key.validate()?;
            if !key.world_owned() {
                return Err(ZoneError::new("personal reward in world receipt set"));
            }
        }
        for (player, keys) in &self.players {
            if *player == 0 {
                return Err(ZoneError::new("invalid reward history player"));
            }
            for key in keys {
                key.validate()?;
                if key.world_owned() {
                    return Err(ZoneError::new("world reward in personal receipt set"));
                }
            }
        }
        for grant in &self.grants {
            grant.key.validate()?;
            if grant.player == 0 || self.allows(grant.player, grant.key) {
                return Err(ZoneError::new("emitted reward has no consumed receipt"));
            }
        }
        let mut waiting = BTreeSet::new();
        for entry in &self.deferred {
            let RewardGrant { player, key } = entry.grant;
            key.validate()?;
            if player == 0
                || !key.zone_paid()
                || !waiting.insert(entry.grant)
                || self
                    .players
                    .get(&player)
                    .is_some_and(|keys| keys.contains(&key))
            {
                return Err(ZoneError::new("invalid deferred reward"));
            }
        }
        Ok(())
    }
}

pub(crate) fn allowed(history: &Option<RewardHistory>, player: PlayerId, key: RewardKey) -> bool {
    history
        .as_ref()
        .is_none_or(|history| history.allows(player, key))
}
/// Whether `receipts` new receipts fit this tick; always without reward tracking.
pub(crate) fn fits(history: &Option<RewardHistory>, receipts: usize) -> bool {
    history
        .as_ref()
        .is_none_or(|history| history.fits(receipts))
}
pub(crate) fn record(
    history: &mut Option<RewardHistory>,
    player: PlayerId,
    key: RewardKey,
) -> Result<(), ZoneError> {
    if let Some(history) = history {
        history.record(player, key)?;
    }
    Ok(())
}
impl crate::ZoneSimulation {
    /// Pays `payout` under `key` to `player_id` once per incident (#1273): `paid` selects the
    /// incident's sorted list of paid players, capped at [`MAX_PLAYERS_PER_ZONE`]. A player
    /// already paid, absent from the zone or whose receipt is spent gets nothing.
    pub(crate) fn pay_incident_once(
        &mut self,
        paid: fn(&mut Self) -> &mut Vec<PlayerId>,
        player_id: PlayerId,
        key: RewardKey,
        payout: RewardPayout,
    ) -> Result<(), ZoneError> {
        let eligible =
            allowed(&self.rewards, player_id, key) && self.players.contains_key(&player_id);
        let list = paid(self);
        let Err(at) = list.binary_search(&player_id) else {
            return Ok(());
        };
        if list.len() >= MAX_PLAYERS_PER_ZONE || !eligible {
            return Ok(());
        }
        list.insert(at, player_id);
        self.pay_zone_reward(player_id, key, payout)
    }
}

impl crate::ZoneSimulation {
    /// Pays a reward the zone grants on its own (kill credit, raid and cart payouts) whose
    /// receipt the caller found unconsumed. Without room this tick, or behind older waiting
    /// payouts, it joins the deferred backlog instead (#1112); it never fails on capacity.
    pub(crate) fn pay_zone_reward(
        &mut self,
        player: PlayerId,
        key: RewardKey,
        payout: RewardPayout,
    ) -> Result<(), ZoneError> {
        let since = self.tick;
        if let Some(history) = &mut self.rewards
            && (!history.deferred.is_empty() || !history.fits(1))
        {
            // A full backlog withholds it, and its player hears so (#1153).
            if !history.defer(since, player, key, payout) {
                self.notify(
                    player,
                    crate::ZoneEvent::Error {
                        code: crate::ErrorCode::RewardsWithheld,
                        target: None,
                    },
                );
            }
            return Ok(());
        }
        if self.apply_payout(player, key, payout)? {
            record(&mut self.rewards, player, key)?;
        }
        Ok(())
    }

    /// Applies a zone payout to a present player; `false` when nothing was paid (an absent
    /// player, or a kill objective that is no longer open), so no receipt is consumed.
    fn apply_payout(
        &mut self,
        player_id: PlayerId,
        key: RewardKey,
        payout: RewardPayout,
    ) -> Result<bool, ZoneError> {
        if let RewardKey::KillObjective {
            quest, objective, ..
        } = key
        {
            return Ok(self.advance_kill_objective(player_id, quest, objective));
        }
        let Some(player) = self.players.get_mut(&player_id) else {
            return Ok(false);
        };
        player.copper = player.copper.saturating_add(payout.copper);
        self.grant_experience(player_id, payout.experience)?;
        Ok(true)
    }

    /// Tick step before intents (#1112): pays deferred zone payouts oldest first while the
    /// tick has room. Payouts whose player left or whose objective closed are dropped
    /// without a receipt. Work: one visit per paid or dropped entry, so at most the tick's
    /// grant bound plus the dropped entries.
    pub(crate) fn pay_deferred_rewards(&mut self) -> Result<(), ZoneError> {
        let Some(history) = &self.rewards else {
            return Ok(());
        };
        if history.deferred.is_empty() {
            return Ok(());
        }
        let mut room = history.room();
        while room > 0 {
            let Some(entry) = self
                .rewards
                .as_mut()
                .and_then(|history| history.deferred.pop_first())
            else {
                break;
            };
            self.tick_work.deferred_rewards_visited += 1;
            let RewardGrant { player, key } = entry.grant;
            if self.apply_payout(player, key, entry.payout)? {
                record(&mut self.rewards, player, key)?;
                room -= 1;
            }
        }
        Ok(())
    }

    /// Pays `player`'s waiting zone payouts now, oldest first, as it departs (#1153): a logout
    /// parks them in its last record and a handoff's freeze waits for them to commit. They
    /// may exceed the tick's grant bound by the departure allowance
    /// ([`RewardHistory::record_departure`]). One that no longer pays (a closed objective) or
    /// finds the zone's receipt bound full leaves the backlog unpaid. Returns how many were
    /// paid; other players' payouts keep their place.
    pub fn pay_departing_rewards(&mut self, player: PlayerId) -> Result<usize, ZoneError> {
        let Some(history) = &mut self.rewards else {
            return Ok(0);
        };
        if history.deferred.is_empty() {
            return Ok(0);
        }
        let mine: Vec<DeferredReward> = history
            .deferred
            .iter()
            .filter(|entry| entry.grant.player == player)
            .copied()
            .collect();
        for entry in &mine {
            history.deferred.remove(entry);
        }
        let mut paid = 0;
        for entry in mine {
            let key = entry.grant.key;
            let fits = self.rewards.as_ref().is_some_and(|history| {
                history.known_count() < history.max_known_ids as usize
                    && history.grants.len()
                        < usize::from(history.max_tick_grants) + MAX_DEFERRED_REWARDS
            });
            if fits && self.apply_payout(player, key, entry.payout)? {
                if let Some(history) = &mut self.rewards {
                    history.record_departure(player, key)?;
                }
                paid += 1;
            }
        }
        Ok(paid)
    }

    /// Configure a fresh authoritative world before its genesis checkpoint. The host's
    /// defaults are [`DEFAULT_MAX_KNOWN_RECEIPTS`] and [`DEFAULT_MAX_TICK_GRANTS`].
    pub fn enable_reward_tracking(
        &mut self,
        max_known_ids: u32,
        max_tick_grants: u16,
    ) -> Result<(), ZoneError> {
        if self.tick != 0 || self.rewards.is_some() {
            return Err(ZoneError::new(
                "reward tracking must be configured once before the first tick",
            ));
        }
        self.rewards = Some(RewardHistory::new(max_known_ids, max_tick_grants)?);
        Ok(())
    }
    pub fn load_reward_receipt(
        &mut self,
        player: PlayerId,
        key: RewardKey,
    ) -> Result<(), ZoneError> {
        key.validate()?;
        let floors = self.incident_floors();
        let history = self
            .rewards
            .as_mut()
            .ok_or_else(|| ZoneError::new("reward tracking is disabled"))?;
        if !key.world_owned() && !self.players.contains_key(&player) {
            return Err(ZoneError::new("reward receipt player is absent"));
        }
        if key
            .creature_life()
            .is_some_and(|(creature, _)| !self.creatures.contains_key(&creature))
        {
            return Err(ZoneError::new("reward receipt creature is absent"));
        }
        if key.creature_life().is_some_and(|(id, life)| {
            self.creatures
                .get(&id)
                .is_some_and(|creature| life < creature.generation)
        }) {
            return Ok(());
        }
        // An incident that can no longer pay needs no receipt (#1128): a stored character sheds
        // it here, as it sheds an earlier creature life's.
        if !floors.can_pay(key) {
            return Ok(());
        }
        history.load(player, key)
    }
    /// The oldest raid and cart incidents still able to pay from this state on (#1128): a pure
    /// function of the raid state, the tick, the seed and the content, so replay and recovery
    /// expire exactly the receipts the unbroken run does. A host loads only stored incident
    /// receipts at or above them.
    #[must_use]
    pub fn incident_floors(&self) -> IncidentFloors {
        IncidentFloors {
            raid: self.raid.floor(),
            cart: self.cart_floor(),
        }
    }
    /// Tick steps around the zone's systems (#1128). At the start, the previous tick's grants
    /// clear and their expired receipts with them; at the end, when this tick raised the
    /// incident floors from `before`, every receipt below them expires. Both run only with
    /// reward tracking, and a tick that raises no floor visits no receipt.
    pub(crate) fn begin_reward_tick(&mut self) -> Option<IncidentFloors> {
        self.rewards.as_ref()?;
        let floors = self.incident_floors();
        if let Some(history) = &mut self.rewards {
            self.tick_work.incident_receipts_visited += history.begin_tick(floors);
        }
        Some(floors)
    }
    pub(crate) fn expire_incident_receipts(&mut self, before: Option<IncidentFloors>) {
        let Some(before) = before else {
            return;
        };
        let after = self.incident_floors();
        if after == before {
            return;
        }
        if let Some(history) = &mut self.rewards {
            self.tick_work.incident_receipts_visited += history.expire_incidents(after);
        }
    }
    /// The adapter uses this only while a session is still an unbound placeholder.
    pub fn clear_loaded_reward_receipts(&mut self, player: PlayerId) -> Result<(), ZoneError> {
        if !self.players.contains_key(&player) {
            return Err(ZoneError::new("receipt player is absent"));
        }
        self.rewards
            .as_mut()
            .ok_or_else(|| ZoneError::new("reward tracking is disabled"))?
            .remove_player(player);
        Ok(())
    }
    pub fn creature_lives(&self) -> impl Iterator<Item = (CreatureId, u64)> + '_ {
        self.creatures
            .iter()
            .map(|(id, state)| (*id, state.generation))
    }
    #[must_use]
    pub fn reward_history(&self) -> Option<&RewardHistory> {
        self.rewards.as_ref()
    }
}

/// The reward facts a host's storage reads at each committed tick, straight from the canonical
/// snapshot (#1449): the same answers as the zone it restores to, without restoring it.
impl crate::CanonicalZoneSnapshot {
    /// [`crate::ZoneSimulation::incident_floors`] of the restored zone. `content` is the zone's own.
    #[must_use]
    pub fn incident_floors(&self, content: &crate::ZoneContent) -> IncidentFloors {
        IncidentFloors {
            raid: self.raid.floor(),
            cart: crate::cart::cart_floor(
                content,
                crate::zone::rng_seed(content, self.world_seed),
                self.tick,
            ),
        }
    }
    /// [`crate::ZoneSimulation::creature_lives`] of the restored zone.
    pub fn creature_lives(&self) -> impl Iterator<Item = (CreatureId, u64)> + '_ {
        self.creatures
            .iter()
            .map(|creature| (creature.creature_id, creature.generation))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reward_history_preserves_exact_personal_and_world_receipts_across_reset() {
        let creature = CreatureId::new(1);
        let xp = RewardKey::KillExperience { creature, life: 3 };
        let money = RewardKey::LootMoney { creature, life: 3 };
        let mut history = RewardHistory::new(4, 4).unwrap();
        history.record(1, xp).unwrap();
        history.record(1, money).unwrap();
        assert!(!history.allows(1, xp));
        assert!(history.allows(2, xp));
        assert!(!history.allows(2, money));
        let mut reset = RewardHistory::new(4, 4).unwrap();
        reset.load(1, xp).unwrap();
        reset.load(1, money).unwrap();
        assert!(reset.grants.is_empty());
        assert!(!reset.allows(1, xp));
        assert!(!reset.allows(2, money));
        assert!(reset.allows(1, RewardKey::KillExperience { creature, life: 2 })); // gaps are not high-water marks
        reset.spawned(creature, 4);
        assert!(reset.world.is_empty());
        assert!(reset.allows(1, RewardKey::KillExperience { creature, life: 4 }));
        history.validate().unwrap();
    }
}
