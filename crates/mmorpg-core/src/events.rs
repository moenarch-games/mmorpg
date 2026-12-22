//! Player-visible gameplay feedback.
//!
//! Each player owns a bounded event queue. A tick clears every queue before
//! it resolves anything, then appends the events it produces, so the events
//! of tick N stay in zone state (and in canonical snapshots) until tick N + 1
//! starts, and a recovered zone projects exactly the same events. Events are
//! cosmetic: losing a projection may lose them, and durable facts such as
//! health live in state that every projection repeats.

use crate::EntityRef;
use crate::ability::AbilityId;

/// At most this many events per player and tick.
pub const MAX_EVENTS_PER_PLAYER: usize = 16;

/// Why a well-formed intent was not carried out. Gameplay refusals are
/// outcomes, never session errors.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ErrorCode {
    /// Attacking without a selected target.
    NoTarget,
    /// The target is beyond melee reach when a swing is due.
    OutOfRange,
    /// The target is dead.
    TargetDead,
    /// The target is a player or an NPC.
    NotAttackable,
    /// Dead players can only release their spirit.
    YouAreDead,
    /// Releasing the spirit while alive.
    NotDead,
    /// The selected unit does not exist or is not visible.
    InvalidTarget,
    /// More discrete intents arrived between two ticks than a player may
    /// queue; the excess was dropped.
    TooManyIntents,
    /// Invalid bag slot, quantity, source or partial swap.
    InvalidInventoryMove,
    /// The complete requested quantity cannot fit the destination stack.
    InventoryFull,
    /// The corpse death is stale, absent or expired.
    InvalidLoot,
    /// The viewer did not tap this death.
    NotLootOwner,
    /// No rewards remain.
    EmptyLoot,
    /// Crediting rewards would overflow the copper balance.
    MoneyOverflow,
    /// Abilities need a chosen class.
    NoClass,
    /// The class has not learned this ability (or it is not a class ability).
    NotLearned,
    /// The global cooldown or the ability's cooldown is running.
    NotReady,
    /// The resource does not cover the ability's cost.
    NotEnoughResource,
    /// Stunned units cannot act.
    Stunned,
    /// A cast or channel is already in progress.
    AlreadyCasting,
    /// Static world geometry blocks the straight line to the target.
    LineOfSight,
    /// The class choice is unknown or the class was already chosen.
    InvalidClass,
    /// The bag item has no equipment slot.
    NotEquippable,
    /// The NPC is not a vendor, or the vendor has no such offer.
    InvalidVendor,
    /// The copper balance does not cover the purchase.
    NotEnoughMoney,
    /// The speaker spoke within the last second.
    ChatThrottled,
    /// The quest is unknown, not offered or ended by this NPC, not
    /// available (already active, turned in or locked by its
    /// prerequisite), not in the log, or the reward choice is invalid.
    InvalidQuest,
    /// The quest log already holds ten quests.
    QuestLogFull,
    /// Not every objective of the quest is complete.
    QuestIncomplete,
    /// A unit stands where the door leaf would move (#158).
    DoorBlocked,
    /// The vendor does not trade at this hour (#158).
    VendorClosed,
    /// The door leaf moved within the last [`crate::DOOR_COOLDOWN_TICKS`] (#158).
    DoorBusy,
    /// A minion order without any minion to obey it (#295).
    NoMinions,
    /// The action graph refuses this attack in water (#413).
    NotWhileSwimming,
    /// Loot, trades and quest changes do not begin in a cross-zone handoff
    /// corridor (#145).
    HandoffCorridor,
    /// Waystone travel does not start in combat (#145).
    InCombat,
    /// Ordinary hands-free interactions require a sheathed weapon (#802).
    WeaponDrawn,
    /// No waystone is within reach, or the destination is locked, unknown,
    /// the stone in reach or not reachable from this zone yet (#145).
    InvalidWaystone,
    /// The door is a private home's and the character has no quest with its resident (#158).
    PrivateHome,
    /// Summoned terrain has no room to rise here (#293): a unit or moving platform stands
    /// where it would rise, or no ground lies within reach. Or a minion has no spot near its
    /// summoner to rise on (#1723).
    NoRoom,
    /// A night knock that wakes no one: the resident is not in bed or the knocker has nothing
    /// urgent for it (#158).
    NoAnswer,
    /// Someone else holds that seat (#619).
    SeatTaken,
    /// Sitting needs solid footing: not in the air, climbing or rolling (#619).
    CannotSitHere,
    /// A private-home resident offers no new quests at night (#158).
    NotAtNight,
    /// A new depths run needs a character on its roster who completed the Garrick quest (#404).
    DepthsLocked,
    /// No run has room for this character: its run has begun without it, or every instance
    /// slot is busy (#404).
    DepthsClosed,
    /// Every player in a depths zone fell; the party stands again at its checkpoint (#404).
    DepthsWipe,
    /// Every chamber is cleared: Captain Ulric Thorn awaits in his (#404).
    DepthsBossOpen,
    /// Blink found no clear spot to land on (#294), or a leap could not start.
    NoLanding,
    /// The unit is being moved or is immune to forced movement (#294).
    MovementImmune,
    /// The bag lacks a recipe's materials (#917).
    MissingMaterials,
    /// The ability does not fit the user's shape (#957): a spell in wolf form, or the wolf's
    /// bite outside it.
    WrongForm,
    /// The zone cannot record another reward receipt this tick (#1112): a corpse keeps its
    /// loot and a quest stays in the log, so the player can try again.
    RewardsBusy,
    /// The NPC distrusts the player (#1019): a class it will not hear, with no recommendation
    /// and no trusted party mate beside it to speak for them.
    Distrusted,
    /// Someone else is escorting that NPC (#1019).
    NpcBusy,
    /// An escort failed (#1019): the player strayed too far, fell or gave the quest up; the NPC
    /// is back at its post.
    EscortLost,
    /// This vendor does not buy the item (#1558): no vendor buys a quest's supplies or lent arms
    /// (#1019), and each vendor refuses the item categories it has no use for.
    NotSellable,
    /// Both hands hold a load (#1077): no swing, weapon, guard, ability, sit, repair, gathering,
    /// skinning, waystone, dodge roll or climb, and no second load. Set it down first.
    HandsFull,
    /// Nothing to set down or hand over (#1077): the player carries no load, or not the one a
    /// delivery asks for.
    NotCarrying,
    /// A load is lifted or set down only standing on the ground, out of deep water, off any face
    /// and not rolling (#1077).
    NoFooting,
    /// A carried load was lost in deep water (#1077); fetch another from its source.
    LoadLost,
    /// The raid site is not ready for a defence (#1019): a raid or defence is still running, or
    /// the site is still being mended or tended after the last one.
    SiteNotReady,
    /// The seal already stands open (#1019): its glyphs rest until it closes again.
    SealOpen,
    /// A ward turns the blow aside (#1019): work its mechanism to expose the weak point first.
    Warded,
    /// The flock is not ready for a watch (#1019): a watch is still on, or the sheep are still
    /// getting back on their feet after the last one.
    FlockUnsettled,
    /// Too many of the flock fell in the watch (#1019); once they are up again, try again.
    FlockFell,
    /// The stray was left alone or stuck too long and bolted back where it was found (#1019).
    StrayBolted,
    /// A stone worked out of its sequence's order (#1019): the order starts over from its first.
    OutOfOrder,
    /// The NPC will not hear a player showing a staff (#1019): put it away, or bring a party mate
    /// it trusts or a recommendation it accepts.
    StaffShown,
    /// The supply patrol cannot be called out yet (#1019): its last run is still settling.
    PatrolResting,
    /// The supply patrol reached its camp before it was stopped (#1019): the lookout calls the
    /// next one once it has rested.
    PatrolArrived,
    /// The carter cannot set out yet (#1019): his last crossing is still settling.
    CartResting,
    /// The carter's cart fell before it crossed the ford (#1019): ask the carter again once he
    /// has mended it.
    CartLost,
    /// The escorted NPC will not go into water deeper than wading (#1019): the escort fails and
    /// is asked for again.
    TooDeep,
    /// A payout the zone owed this player found the zone's waiting-payout backlog full (#1153):
    /// it is withheld, its receipt unspent, so the same reward may be earned again.
    RewardsWithheld,
    /// The steward keeps watch only at night (#1019): ask again after dusk.
    NotNight,
    /// Reset Character was used within the last two minutes (#1588): the viewer's projection
    /// carries how long is left.
    ResetNotReady,
    /// The vendor has sold every unit of a globally limited offer this refill period (#1589), or
    /// cannot remember another buyer: come back once it refills.
    SoldOut,
    /// The character bought as many of a per-player limited offer as one refill period allows
    /// (#1589): come back once it refills.
    PurchaseLimit,
    /// Under the fresh fighting rules the fighter's hands hold nothing it can fight with
    /// (#1908): an item whose moves do not exist yet. No move begins.
    NoFightWeapon,
}

/// One feedback event addressed to a player.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ZoneEvent {
    /// A world trap (#300) struck `target`; the witness may be the target itself.
    TrapHit {
        trap: crate::TrapId,
        target: EntityRef,
        amount: u16,
    },
    /// An ordinary attack actually rolled at `target`, independently of its hit outcome; a
    /// player's swing that covered nobody (#517) whiffs with `None`.
    AttackPerformed {
        source: EntityRef,
        target: Option<EntityRef>,
    },
    /// Positive health damage witnessed by a non-participant. Never damage credit.
    DamageObserved {
        source: EntityRef,
        target: EntityRef,
        amount: u16,
        critical: bool,
    },
    /// The player's attack hit `target`.
    DamageDealt {
        source: EntityRef,
        target: EntityRef,
        amount: u16,
        critical: bool,
    },
    /// `source` hit the player.
    DamageTaken {
        source: EntityRef,
        target: EntityRef,
        amount: u16,
        critical: bool,
    },
    /// An attack between `source` and `target` missed; one of them is the player.
    Miss {
        source: EntityRef,
        target: EntityRef,
    },
    /// `entity` died, killed by `killer` when known.
    Died {
        entity: EntityRef,
        killer: Option<EntityRef>,
    },
    /// `target` is evading and ignored the player's attack.
    Evade {
        source: EntityRef,
        target: EntityRef,
    },
    /// An intent was refused; `target` is the unit it concerned, if any.
    Error {
        code: ErrorCode,
        target: Option<EntityRef>,
    },
    /// `source` began casting or channelling `ability` for `ticks` ticks.
    CastStarted {
        source: EntityRef,
        target: Option<EntityRef>,
        ability: AbilityId,
        ticks: u16,
    },
    /// `source` resolved `ability`, at `target` unless it is self-centred.
    AbilityUsed {
        source: EntityRef,
        target: Option<EntityRef>,
        ability: AbilityId,
    },
    /// `source`'s sword met `target` (#1817): where on its struck volume, as an offset in units
    /// from the body's centre where the zone tested it, which `part` that volume is, and the
    /// blade's direction there: `yaw` in 1/1024 turns (yaw 0 faces +Z) and `rise` in 1/64 of a
    /// half turn (positive up). Sent with the blow, so the clients mark the hit where it landed.
    StrikeContact {
        source: EntityRef,
        target: EntityRef,
        offset: [i16; 3],
        part: crate::hurt::BodyPart,
        yaw: u16,
        rise: i8,
    },
    /// `source` swept a directed strike of `ability` toward `aim` (#154);
    /// `target` is the creature its coverage struck, `None` a whiff.
    StrikeSwept {
        source: EntityRef,
        target: Option<EntityRef>,
        ability: AbilityId,
        aim: crate::StrikeAim,
    },
    /// `source` began a basic strike (#885): its `family`'s `variant`, contacting `contact`
    /// ticks from now (a jumping strike on touchdown, never sooner).
    StrikeBegan {
        source: EntityRef,
        family: crate::WeaponFamily,
        variant: crate::StrikeVariant,
        contact: u16,
        /// The camera aim it was pressed with (#1319), so every client bends the swing alike;
        /// `None` aims at each body.
        aim: Option<i16>,
    },
    /// The viewer's own strike earned a timing `reward` (#928), lasting `ticks`: a timed
    /// landing strike's shortened recovery, or the open follow-up window.
    StrikeRewarded {
        source: EntityRef,
        reward: crate::StrikeReward,
        ticks: u16,
    },
    /// The viewer's Sinister Strike caught `target` outside its frontal arc (#949): the strike
    /// dealt its flank bonus and `target` turned to face `source`.
    Flanked {
        source: EntityRef,
        target: EntityRef,
    },
    /// A beast `source` began its `attack` (#889), biting `contact` ticks from now.
    CreatureAttackBegan {
        source: EntityRef,
        attack: crate::CreatureAttack,
        contact: u16,
    },
    /// `source` began a timed swing of `ability` toward `aim` (#679): `startup` ticks of
    /// wind-up, then `active` ticks of sweep.
    SwingBegan {
        source: EntityRef,
        ability: AbilityId,
        /// Heading frozen when the zone accepted the swing, independent of later turns.
        facing: u16,
        aim: crate::StrikeAim,
        startup: u8,
        active: u8,
    },
    /// An attack of `source` met one of `target`'s (#679): two swings, two projectiles, or
    /// `source`'s swing destroying `target`'s projectile.
    Clashed {
        source: EntityRef,
        target: EntityRef,
        kind: crate::ClashKind,
    },
    /// `source` and `target` struck each other in the same tick and both blows landed (#1912):
    /// once per pair, beside each blow's own damage. Told of accepted blows alone, never of
    /// weapons that crossed. `source` is the lower of the two references, which means nothing.
    MutualImpact {
        source: EntityRef,
        target: EntityRef,
    },
    /// `target`'s shield guard fully blocked `source`'s melee blow of
    /// `amount` in `lane` (#156).
    Blocked {
        source: EntityRef,
        target: EntityRef,
        lane: crate::StrikeHeight,
        amount: u16,
    },
    /// `source`'s blow overpowered `target`'s guard in `lane`: the blow
    /// lands and the guard recovers for `ticks` ticks (#156).
    GuardBroken {
        source: EntityRef,
        target: EntityRef,
        lane: crate::StrikeHeight,
        ticks: u16,
    },
    /// `ability` of `source` healed `target` by `amount` effective health.
    Healed {
        source: EntityRef,
        target: EntityRef,
        ability: AbilityId,
        amount: u16,
    },
    /// `source` put the aura of `ability` on `target` for `ticks` ticks.
    AuraApplied {
        source: EntityRef,
        target: EntityRef,
        ability: AbilityId,
        ticks: u16,
    },
    /// The aura of `ability` that `source` put on `target` ended.
    AuraRemoved {
        source: EntityRef,
        target: EntityRef,
        ability: AbilityId,
    },
    /// `target`'s cast or channel of `ability` stopped early, by `source`
    /// when another unit interrupted it.
    Interrupted {
        source: Option<EntityRef>,
        target: EntityRef,
        ability: AbilityId,
    },
    /// A shield on `target` absorbed `amount` of `source`'s damage.
    Absorbed {
        source: EntityRef,
        target: EntityRef,
        amount: u16,
    },
    /// Objective `objective` (its index) of `quest` reached `count`.
    QuestProgress {
        quest: crate::QuestId,
        objective: u8,
        count: u8,
    },
    /// The player turned `quest` in.
    QuestCompleted { quest: crate::QuestId },
    /// The aquatic creature `source` that trailed the submerged player lost interest and
    /// swims home (#274).
    LostInterest { source: EntityRef },
    /// A night raid acknowledgment for this player (#532, Atlas 5.1.60).
    Raid { notice: crate::RaidNotice },
}

impl ZoneEvent {
    /// Identity-bearing presentation cues may only name units present in the
    /// recipient's actual projection. Participant feedback retains its semantics.
    pub fn observation_refs(self, viewer: crate::PlayerId) -> Option<[Option<EntityRef>; 2]> {
        let own = EntityRef::Player(viewer);
        match self {
            Self::AttackPerformed { source, target } => Some([Some(source), target]),
            Self::DamageObserved { source, target, .. } => Some([Some(source), Some(target)]),
            Self::CastStarted { source, target, .. }
            | Self::AbilityUsed { source, target, .. }
            | Self::StrikeSwept { source, target, .. }
                if source != own && target != Some(own) =>
            {
                Some([Some(source), target])
            }
            Self::StrikeContact { source, target, .. } if source != own && target != own => {
                Some([Some(source), Some(target)])
            }
            Self::SwingBegan { source, .. } if source != own => Some([Some(source), None]),
            Self::StrikeBegan { source, .. } if source != own => Some([Some(source), None]),
            Self::CreatureAttackBegan { source, .. } => Some([Some(source), None]),
            Self::Clashed { source, target, .. } | Self::MutualImpact { source, target }
                if source != own && target != own =>
            {
                Some([Some(source), Some(target)])
            }
            Self::Blocked { source, target, .. } | Self::GuardBroken { source, target, .. }
                if target != own =>
            {
                Some([Some(source), Some(target)])
            }
            Self::Interrupted { source, target, .. } if source != Some(own) && target != own => {
                Some([source, Some(target)])
            }
            _ => None,
        }
    }

    /// Overflow keeps higher priorities: deaths, then damage taken, errors
    /// and turn-ins, damage dealt and quest progress, ability feedback, and
    /// finally misses and evades.
    const fn priority(self) -> u8 {
        match self {
            Self::Died { .. } => 5,
            Self::DamageTaken { .. } | Self::GuardBroken { .. } | Self::TrapHit { .. } => 4,
            Self::Error { .. } | Self::QuestCompleted { .. } | Self::Raid { .. } => 3,
            Self::DamageDealt { .. } | Self::QuestProgress { .. } | Self::MutualImpact { .. } => 2,
            Self::CastStarted { .. }
            | Self::AbilityUsed { .. }
            | Self::StrikeSwept { .. }
            | Self::StrikeContact { .. }
            | Self::SwingBegan { .. }
            | Self::StrikeBegan { .. }
            | Self::StrikeRewarded { .. }
            | Self::Flanked { .. }
            | Self::CreatureAttackBegan { .. }
            | Self::Clashed { .. }
            | Self::Healed { .. }
            | Self::AuraApplied { .. }
            | Self::AuraRemoved { .. }
            | Self::Interrupted { .. }
            | Self::Absorbed { .. }
            | Self::Blocked { .. }
            | Self::LostInterest { .. } => 1,
            Self::Miss { .. }
            | Self::Evade { .. }
            | Self::AttackPerformed { .. }
            | Self::DamageObserved { .. } => 0,
        }
    }
}

/// Appends `event` to a bounded queue. When the queue is full, the event
/// replaces the latest queued event of the lowest priority if that priority
/// is strictly lower; otherwise the new event is dropped. Both choices depend
/// only on queue contents, so overflow is deterministic.
pub(crate) fn push_event(queue: &mut Vec<ZoneEvent>, event: ZoneEvent) {
    if queue.len() < MAX_EVENTS_PER_PLAYER {
        queue.push(event);
        return;
    }
    let lowest = queue
        .iter()
        .enumerate()
        .min_by(|(left_index, left), (right_index, right)| {
            // Lowest priority first; among equals, the latest one.
            left.priority()
                .cmp(&right.priority())
                .then(right_index.cmp(left_index))
        })
        .map(|(index, queued)| (index, queued.priority()));
    if let Some((index, priority)) = lowest
        && event.priority() > priority
    {
        queue.remove(index);
        queue.push(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreatureId;

    const WOLF: EntityRef = EntityRef::Creature(CreatureId::new(4));
    const PLAYER: EntityRef = EntityRef::Player(1);

    fn miss(index: u16) -> ZoneEvent {
        if index.is_multiple_of(2) {
            ZoneEvent::Miss {
                source: PLAYER,
                target: WOLF,
            }
        } else {
            ZoneEvent::Evade {
                source: PLAYER,
                target: WOLF,
            }
        }
    }

    #[test]
    fn overflow_drops_the_latest_lowest_priority_event() {
        let mut queue = Vec::new();
        for index in 0..16 {
            push_event(&mut queue, miss(index));
        }
        let died = ZoneEvent::Died {
            entity: WOLF,
            killer: Some(PLAYER),
        };
        push_event(&mut queue, died);
        assert_eq!(queue.len(), MAX_EVENTS_PER_PLAYER);
        assert_eq!(queue[..15], (0..15).map(miss).collect::<Vec<_>>()[..]);
        assert_eq!(queue[15], died);

        // An event no more important than every queued one is dropped.
        let before = queue.clone();
        push_event(&mut queue, miss(0));
        assert_eq!(queue, before);

        let dealt = ZoneEvent::DamageDealt {
            source: PLAYER,
            target: WOLF,
            amount: 4,
            critical: false,
        };
        push_event(&mut queue, dealt);
        assert_eq!(queue[13], miss(13), "miss 14 made room");
        assert_eq!(queue[14..], [died, dealt]);
    }
}
