//! The browser's wire boundary (#541): projections decode, and commands
//! encode, through `mmorpg-protocol` itself. Each projection and command
//! crosses to JavaScript as a plain object (`serde-wasm-bindgen`) in the shape
//! the browser presents, and `tsify` generates its TypeScript type, so a wire
//! layout change never touches the browser.
//!
//! The types below are that browser shape: camelCase fields, kebab-case or
//! lowercase names for enum values, `bigint` for 64-bit values and `null` for
//! absent options. Each converts to and from its `mmorpg-core` type; the
//! encode direction exists for tests and validates like the core does.

use mmorpg_core as core;
use serde::{Deserialize, Serialize};
use tsify::{Ts, Tsify};
use wasm_bindgen::prelude::{JsError, JsValue, wasm_bindgen};

/// A failed conversion in the encode direction.
type Convert<T> = Result<T, String>;

/// A browser enum that mirrors a core enum value by value, with its values in order.
macro_rules! mirror {
    ($(#[$meta:meta])* $name:ident = $core:ty { $($variant:ident),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
        $(#[$meta])*
        pub enum $name {
            $($variant),+
        }

        impl $name {
            /// Every value, in declaration order.
            pub const ALL: &[Self] = &[$(Self::$variant),+];
        }

        impl From<$core> for $name {
            fn from(value: $core) -> Self {
                type Core = $core;
                match value {
                    $(Core::$variant => Self::$variant),+
                }
            }
        }

        impl From<$name> for $core {
            fn from(value: $name) -> Self {
                match value {
                    $($name::$variant => Self::$variant),+
                }
            }
        }
    };
}

mirror!(
    #[serde(rename_all = "lowercase")]
    EntityKind = core::EntityKind {
        Player,
        Creature,
        Npc,
        Minion
    }
);
mirror!(
    #[serde(rename_all = "kebab-case")]
    TrainingControl = core::training::Control {
        ResetResource,
        RefillResource,
        ResetCooldowns,
        ClearStats,
        EnterSandbox,
        LeaveSandbox
    }
);
/// One fighting input under the fresh rules (#1896, #1904), `mmorpg_core::FightInput` as the
/// page writes it: `"basic"` and `"basic-up"` (the basic attack pressed and let go), `"hold"`
/// and `"release"` (the charge), `"cancel"`, `{ability: slot}` (a class slot used; a placed
/// slot's release) and `{place: slot}` (a placed slot pressed: its ring is held). The weapon
/// is no input: a fighter fights with what it has equipped (#1908).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "kebab-case")]
pub enum FightInput {
    Basic,
    BasicUp,
    Hold,
    Release,
    Cancel,
    Ability(u8),
    Place(u8),
}

impl From<FightInput> for core::FightInput {
    fn from(input: FightInput) -> Self {
        match input {
            FightInput::Basic => Self::Basic,
            FightInput::BasicUp => Self::BasicUp,
            FightInput::Hold => Self::Hold,
            FightInput::Release => Self::Release,
            FightInput::Cancel => Self::Cancel,
            FightInput::Ability(slot) => Self::Ability(slot),
            FightInput::Place(slot) => Self::Place(slot),
        }
    }
}
mirror!(
    /// A sitting unit, or a resident in bed or getting up (#619).
    #[serde(rename_all = "kebab-case")]
    PostureView = core::PostureView {
        Free,
        Sitting,
        Asleep,
        Waking,
        Hunting,
        Carrying,
        Hurt,
        Hauling
    }
);
mirror!(
    /// A player climbing a face, a ladder or a rope, mantling a low, mid or high ledge (#490,
    /// #500) or rolling (#516).
    #[serde(rename_all = "kebab-case")]
    Traversal = core::TraversalView {
        Free,
        Climbing,
        ClimbingLadder,
        ClimbingRope,
        MantlingLow,
        MantlingMid,
        MantlingHigh,
        Rolling
    }
);
mirror!(
    #[serde(rename_all = "lowercase")]
    ClassId = core::PlayerClass {
        Warden,
        Ranger,
        Arcanist,
        Necromancer,
        Rogue,
        Cleric,
        Druid
    }
);
mirror!(
    #[serde(rename_all = "lowercase")]
    Sex = core::Sex { Female, Male }
);
mirror!(
    #[serde(rename_all = "lowercase")]
    ResourceKind = core::ResourceKind {
        Rage,
        Focus,
        Mana,
        Faith
    }
);
mirror!(
    #[serde(rename_all = "kebab-case")]
    AuraKind = core::AuraKind {
        DamageOverTime,
        HealOverTime,
        Absorb,
        Root,
        Snare,
        Stun,
        Haste,
        Corpse,
        Shapeshift,
        Chilled,
        Exposed,
        Judged
    }
);
mirror!(
    /// A directed strike's sweep side (#154).
    #[serde(rename_all = "lowercase")]
    StrikeSide = core::StrikeSide {
        Left,
        Centre,
        Right
    }
);
mirror!(
    /// A directed strike's height and a guard's lane (#154, #156).
    #[serde(rename_all = "lowercase")]
    StrikeHeight = core::StrikeHeight { Low, Middle, High }
);
mirror!(
    /// What met in a clash (#679).
    #[serde(rename_all = "lowercase")]
    ClashKind = core::ClashKind {
        Swings,
        Projectiles,
        Parry
    }
);
mirror!(
    /// A weapon's melee family (#885).
    #[serde(rename_all = "kebab-case")]
    WeaponFamily = core::WeaponFamily {
        Unarmed,
        Sword,
        Mace,
        Dagger,
        Staff,
        Spear,
        Bow,
        TwoHanded
    }
);
mirror!(
    /// A named weapon's own model (#918).
    #[serde(rename_all = "kebab-case")]
    NamedWeapon = core::NamedWeapon {
        GarricksCleaver,
        HollowpineHunter
    }
);
mirror!(
    /// Which great weapon a player holds in both hands (#1073).
    #[serde(rename_all = "kebab-case")]
    GreatWeapon = core::GreatWeapon {
        Maul,
        GreatHammer,
        GreatAxe,
        Greatsword
    }
);
mirror!(
    /// Which basic strike a press became (#885).
    #[serde(rename_all = "lowercase")]
    StrikeVariant = core::StrikeVariant {
        First,
        Second,
        Finisher,
        Running,
        Jumping
    }
);
mirror!(
    /// A strike's timing reward (#928).
    #[serde(rename_all = "kebab-case")]
    StrikeReward = core::StrikeReward {
        LandingStrike,
        FollowUp
    }
);
mirror!(
    /// A beast's attack (#889).
    #[serde(rename_all = "lowercase")]
    CreatureAttack = core::CreatureAttack { Quick, Heavy }
);
mirror!(
    /// A living Warden's movement-dependent melee stance (#155).
    #[serde(rename_all = "lowercase")]
    MeleeStance = core::MeleeStance {
        Planted,
        Charging,
        Moving,
        Airborne,
        Landing
    }
);
mirror!(
    /// A pending sword → Shield Bash follow-up (#157), or the cleave follow-up (#910).
    #[serde(rename_all = "kebab-case")]
    ComboPhase = core::ComboPhase {
        Impact,
        Open,
        CleaveImpact,
        CleaveOpen
    }
);
mirror!(
    #[serde(rename_all = "kebab-case")]
    ErrorCode = core::ErrorCode {
        NoTarget,
        OutOfRange,
        TargetDead,
        NotAttackable,
        YouAreDead,
        NotDead,
        InvalidTarget,
        TooManyIntents,
        InvalidInventoryMove,
        InventoryFull,
        InvalidLoot,
        NotLootOwner,
        EmptyLoot,
        MoneyOverflow,
        NoClass,
        NotLearned,
        NotReady,
        NotEnoughResource,
        Stunned,
        AlreadyCasting,
        LineOfSight,
        InvalidClass,
        NotEquippable,
        InvalidVendor,
        NotEnoughMoney,
        ChatThrottled,
        InvalidQuest,
        QuestLogFull,
        QuestIncomplete,
        DoorBlocked,
        VendorClosed,
        DoorBusy,
        NoMinions,
        NotWhileSwimming,
        HandoffCorridor,
        InCombat,
        InvalidWaystone,
        PrivateHome,
        NoAnswer,
        NotAtNight,
        DepthsLocked,
        DepthsClosed,
        DepthsWipe,
        DepthsBossOpen,
        NoRoom,
        NoLanding,
        MovementImmune,
        WrongForm,
        SeatTaken,
        CannotSitHere,
        WeaponDrawn,
        MissingMaterials,
        RewardsBusy,
        Distrusted,
        NpcBusy,
        EscortLost,
        NotSellable,
        HandsFull,
        NotCarrying,
        NoFooting,
        LoadLost,
        SiteNotReady,
        SealOpen,
        Warded,
        FlockUnsettled,
        FlockFell,
        StrayBolted,
        OutOfOrder,
        StaffShown,
        PatrolResting,
        PatrolArrived,
        CartResting,
        CartLost,
        TooDeep,
        RewardsWithheld,
        NotNight,
        ResetNotReady,
        SoldOut,
        PurchaseLimit,
        NoFightWeapon,
    }
);
mirror!(
    /// `available` is `!`, `complete` is `?` and `in-progress` is a grey `?`.
    #[serde(rename_all = "kebab-case")]
    QuestMarkerKind = core::QuestMarker {
        Available,
        InProgress,
        Complete
    }
);
mirror!(
    /// A destructible piece's damage stage (#305); intact pieces are not sent.
    #[serde(rename_all = "lowercase")]
    PieceStage = core::PieceStage {
        Intact,
        Damaged,
        Crumbling,
        Destroyed
    }
);
mirror!(
    #[serde(rename_all = "lowercase")]
    ProjectileKind = core::ProjectileKind {
        Arrow,
        Bolt,
        Missile,
        Shadow,
        Holy,
        Nature,
        Knife,
        Flask,
        Bomb,
        Smoke
    }
);
mirror!(
    /// A load a player carries or set down (#1077).
    #[serde(rename_all = "snake_case")]
    LoadKind = core::LoadKind {
        Crate,
        Sack,
        Firewood,
        Hay,
        Basket,
        WaterJug
    }
);
mirror!(
    /// How a struck unit reacts (#1627), which the zone owns.
    #[serde(rename_all = "kebab-case")]
    HitReaction = core::HitReaction {
        FlinchLeft,
        FlinchRight,
        Stagger,
        Knockback,
        Shove
    }
);

/// What the viewer's hit reaction holds (#1627): its actions' ticks left and whether its
/// movement too.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct ActionHold {
    pub ticks: u16,
    pub movement: bool,
}

impl From<core::ActionHold> for ActionHold {
    fn from(hold: core::ActionHold) -> Self {
        Self {
            ticks: hold.ticks,
            movement: hold.movement,
        }
    }
}

impl From<ActionHold> for core::ActionHold {
    fn from(hold: ActionHold) -> Self {
        Self {
            ticks: hold.ticks,
            movement: hold.movement,
        }
    }
}

/// A unit's running hit reaction (#1627) and the ticks since its blow, at most 31.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct ReactionState {
    pub reaction: HitReaction,
    pub elapsed: u8,
}

impl From<core::ReactionView> for ReactionState {
    fn from(view: core::ReactionView) -> Self {
        Self {
            reaction: view.reaction.into(),
            elapsed: view.elapsed,
        }
    }
}

impl From<ReactionState> for core::ReactionView {
    fn from(state: ReactionState) -> Self {
        Self {
            reaction: state.reaction.into(),
            elapsed: state.elapsed,
        }
    }
}

mirror!(
    /// The breakable prop a debris piece came from (#288).
    #[serde(rename_all = "snake_case")]
    DebrisKind = core::PropKind {
        Crate,
        Barrel,
        ExplosiveBarrel,
        Fence,
        HeavyCrate,
        Boulder,
        TrainingDummy
    }
);
mirror!(
    /// The core emote vocabulary (#69).
    #[serde(rename_all = "lowercase")]
    EmoteName = core::Emote {
        Wave,
        Bow,
        Cheer,
        Laugh,
        Point
    }
);
mirror!(
    #[serde(rename_all = "lowercase")]
    ChatChannel = core::ChatChannel { Say, Yell }
);
mirror!(
    /// A night raid acknowledgment for the viewer (#532).
    #[serde(rename_all = "lowercase")]
    RaidNotice = core::RaidNotice {
        Tracks,
        Warned,
        Braced,
        Held,
        Fell,
        Stood,
        Overrun
    }
);

/// Unit identity shared by commands and projections.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct EntityRef {
    pub kind: EntityKind,
    pub id: u32,
}

impl From<core::EntityRef> for EntityRef {
    fn from(entity: core::EntityRef) -> Self {
        Self {
            kind: entity.kind().into(),
            id: entity.id(),
        }
    }
}

impl From<EntityRef> for core::EntityRef {
    fn from(entity: EntityRef) -> Self {
        Self::new(entity.kind.into(), entity.id)
    }
}

fn entity(entity: Option<core::EntityRef>) -> Option<EntityRef> {
    entity.map(Into::into)
}

fn core_entity(entity: Option<EntityRef>) -> Option<core::EntityRef> {
    entity.map(Into::into)
}

/// Presentation flags of a visible unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct EntityFlags {
    pub dead: bool,
    pub in_combat: bool,
    pub weapon_drawn: bool,
    /// A player's melee weapon family (#914); absent for every other unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub weapon: Option<WeaponFamily>,
    /// A player's named main-hand weapon (#918); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub named_weapon: Option<NamedWeapon>,
    /// A player's two-handed great weapon (#1073); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub great_weapon: Option<GreatWeapon>,
    /// A player whose off hand holds an item (#1884), whose class shield is drawn only then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub off_hand: bool,
    /// A player in wolf form (#957), drawn as the wolf.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub shapeshifted: bool,
    /// A player the zone holds off the ground (#1527).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub airborne: bool,
    /// The load a player carries in both arms (#1077); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub load: Option<LoadKind>,
    /// An aggressive creature.
    pub hostile: bool,
    /// The viewer may attack it (living creatures).
    pub attackable: bool,
    /// A creature tapped by another player.
    pub tapped_by_other: bool,
    pub evading: bool,
    /// Its own target is the viewer.
    pub targets_viewer: bool,
    pub lootable: bool,
    pub traversal: Traversal,
    pub posture: PostureView,
    /// A living player's or creature's running hit reaction (#1627); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub reaction: Option<ReactionState>,
}

/// One visible unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct EntityState {
    pub kind: EntityKind,
    pub entity_id: u32,
    /// Creature template ID, NPC ID, or for players 0 without a class and otherwise `1 + class × 2 + sex`.
    pub appearance: u32,
    #[tsify(type = "Vector3")]
    pub position: [i32; 3],
    /// Presentation velocity in units per tick, saturated to the i8 wire range.
    #[tsify(type = "Vector3")]
    pub velocity: [i8; 3],
    /// u16 yaw: 65 536 steps per turn, 0 faces +Z, increasing turns toward +X.
    pub facing: u16,
    pub level: u8,
    /// Rounded up, so living units never show 0.
    pub health_percent: u8,
    pub flags: EntityFlags,
}

impl From<&core::EntitySnapshot> for EntityState {
    fn from(unit: &core::EntitySnapshot) -> Self {
        let flags = unit.flags;
        Self {
            kind: unit.kind.into(),
            entity_id: unit.id,
            appearance: unit.appearance,
            position: unit.position,
            velocity: unit.velocity,
            facing: unit.facing,
            level: unit.level,
            health_percent: unit.health_percent,
            flags: EntityFlags {
                dead: flags.dead,
                in_combat: flags.in_combat,
                weapon_drawn: flags.weapon_drawn,
                weapon: flags.weapon.map(Into::into),
                named_weapon: flags.named_weapon.map(Into::into),
                great_weapon: flags.great_weapon.map(Into::into),
                off_hand: flags.off_hand,
                shapeshifted: flags.shapeshifted,
                airborne: flags.airborne,
                load: flags.load.map(Into::into),
                hostile: flags.hostile,
                attackable: flags.attackable,
                tapped_by_other: flags.tapped_by_other,
                evading: flags.evading,
                targets_viewer: flags.targets_viewer,
                lootable: flags.lootable,
                traversal: flags.traversal.into(),
                posture: flags.posture.into(),
                reaction: flags.reaction.map(Into::into),
            },
        }
    }
}

impl From<&EntityState> for core::EntitySnapshot {
    fn from(unit: &EntityState) -> Self {
        let flags = unit.flags;
        Self {
            kind: unit.kind.into(),
            id: unit.entity_id,
            appearance: unit.appearance,
            position: unit.position,
            velocity: unit.velocity,
            facing: unit.facing,
            level: unit.level,
            health_percent: unit.health_percent,
            flags: core::EntityFlags {
                dead: flags.dead,
                in_combat: flags.in_combat,
                weapon_drawn: flags.weapon_drawn,
                weapon: flags.weapon.map(Into::into),
                named_weapon: flags.named_weapon.map(Into::into),
                great_weapon: flags.great_weapon.map(Into::into),
                off_hand: flags.off_hand,
                shapeshifted: flags.shapeshifted,
                airborne: flags.airborne,
                load: flags.load.map(Into::into),
                hostile: flags.hostile,
                attackable: flags.attackable,
                tapped_by_other: flags.tapped_by_other,
                evading: flags.evading,
                targets_viewer: flags.targets_viewer,
                lootable: flags.lootable,
                traversal: flags.traversal.into(),
                posture: flags.posture.into(),
                reaction: flags.reaction.map(Into::into),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct ClassChoice {
    pub class_id: ClassId,
    pub sex: Sex,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct ResourceState {
    pub kind: ResourceKind,
    pub value: u16,
    pub max: u16,
}

/// A cast or channel in progress: `elapsed` of `total` ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct CastState {
    pub ability: u32,
    pub elapsed: u16,
    pub total: u16,
    pub channel: bool,
}

impl From<core::CastView> for CastState {
    fn from(cast: core::CastView) -> Self {
        Self {
            ability: cast.ability.get(),
            elapsed: cast.elapsed,
            total: cast.total,
            channel: cast.channel,
        }
    }
}

impl From<CastState> for core::CastView {
    fn from(cast: CastState) -> Self {
        Self {
            ability: core::AbilityId::new(cast.ability),
            elapsed: cast.elapsed,
            total: cast.total,
            channel: cast.channel,
        }
    }
}

/// `amount`: total of a damage/heal over time, remaining shield, snare/haste percent, 0 otherwise.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct AuraState {
    pub ability: u32,
    pub kind: AuraKind,
    pub remaining: u16,
    pub amount: u16,
}

impl From<&core::AuraView> for AuraState {
    fn from(aura: &core::AuraView) -> Self {
        Self {
            ability: aura.ability.get(),
            kind: aura.kind.into(),
            remaining: aura.remaining,
            amount: aura.amount,
        }
    }
}

impl From<&AuraState> for core::AuraView {
    fn from(aura: &AuraState) -> Self {
        Self {
            ability: core::AbilityId::new(aura.ability),
            kind: aura.kind.into(),
            remaining: aura.remaining,
            amount: aura.amount,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct CooldownState {
    pub ability: u32,
    pub remaining: u16,
}

/// Inclusive melee damage range, the equipment bonus included.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct DamageRange {
    pub min: u16,
    pub max: u16,
}

/// The shield guard (#156): the held lane, whether the zone blocks in it now, break recovery ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[tsify(missing_as_null)]
pub struct GuardState {
    pub raised: Option<StrikeHeight>,
    pub protecting: bool,
    pub broken: u16,
}

/// The zone's identity for the selected, currently isolated ordinary fight.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct ClaimedEncounterId {
    pub zone: u32,
    pub anchor: u32,
    #[tsify(type = "bigint")]
    pub generation: u64,
    #[tsify(type = "bigint")]
    pub claimed_at: u64,
}

/// A limited vendor offer bought from this refill period (#1589): `sold` units by the viewer, or
/// by everyone for a global limit, until tick `refillsAt`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct VendorLimitState {
    pub npc: u32,
    pub offer: u32,
    pub sold: u16,
    #[tsify(type = "bigint")]
    pub refills_at: u64,
}

impl From<core::VendorLimitView> for VendorLimitState {
    fn from(view: core::VendorLimitView) -> Self {
        Self {
            npc: view.npc.get(),
            offer: view.offer,
            sold: view.sold,
            refills_at: view.refills_at,
        }
    }
}

impl From<VendorLimitState> for core::VendorLimitView {
    fn from(state: VendorLimitState) -> Self {
        Self {
            npc: core::NpcId::new(state.npc),
            offer: state.offer,
            sold: state.sold,
            refills_at: state.refills_at,
        }
    }
}

/// The viewer's own exact state.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct ViewerState {
    #[serde(default)]
    #[tsify(
        type = "{ weapon: number | null; shield: boolean; chain: number; charge: number; opening: number; ring: number | null } | null"
    )]
    pub fight: Option<core::FightBar>,
    #[serde(default)]
    #[tsify(
        type = "{ started: bigint; total: bigint; hits: number; crits: number; rolling: number; log: { tick: bigint; ability: number; dummy: number; damage: number; outcome: 'hit' | 'critical' | 'miss' | 'block' }[] } | null"
    )]
    pub training: Option<core::training::TrainingView>,
    #[serde(default)]
    pub claimed_encounter: Option<ClaimedEncounterId>,
    pub copper: u32,
    pub experience: u32,
    pub experience_to_next_level: u32,
    pub health: u32,
    pub max_health: u32,
    pub level: u8,
    pub dead: bool,
    pub in_combat: bool,
    pub weapon_drawn: bool,
    pub target: Option<EntityRef>,
    pub class_choice: Option<ClassChoice>,
    /// Present exactly when the viewer has a class.
    pub resource: Option<ResourceState>,
    pub cast: Option<CastState>,
    pub global_cooldown: u16,
    /// The length the running global cooldown began with, haste included (#885).
    pub global_cooldown_total: u16,
    /// Ticks until Reset Character may be used again (#1588); 0 when it is ready.
    #[serde(default)]
    pub reset_cooldown: u16,
    /// What the viewer's hit reaction holds now (#1627): its actions' ticks left and whether its
    /// movement too; absent while it acts freely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub hold: Option<ActionHold>,
    pub damage: DamageRange,
    pub guard: GuardState,
    /// A living Warden's movement-dependent melee stance (#155); null for other players.
    pub stance: Option<MeleeStance>,
    /// A pending sword → Shield Bash follow-up (#157): the slash still landing, or the window open.
    pub combo: Option<ComboPhase>,
    /// Ticks of breath left (#274); at 0 a submerged player drowns.
    pub breath: u16,
    /// The harm a Divine Reckoning would draw on against the target (#936).
    pub reckoning: u16,
    /// Sword mastery (#915): its level, the practice toward the next level and how much that
    /// level needs (0 at the top).
    pub sword_mastery: u8,
    pub sword_practice: u16,
    pub sword_practice_to_next: u16,
    /// Spear mastery (#915), as the sword's.
    pub spear_mastery: u8,
    pub spear_practice: u16,
    pub spear_practice_to_next: u16,
    /// Waystone IDs (#145) the viewer unlocked by exploration, ascending.
    pub waystones: Vec<u32>,
    /// Area IDs the viewer discovered (#916), ascending; the exploration map draws them (#983).
    pub discoveries: Vec<u32>,
    /// Rare IDs the viewer recorded in its journal (#1388), ascending; the journal lists them.
    pub rares: Vec<u32>,
    /// The limited vendor offers (#1589) the viewer or, for a global limit, anyone bought from
    /// this refill period, by `(npc, offer)`; an offer without one is full.
    #[serde(default)]
    pub vendor_limits: Vec<VendorLimitState>,
}

/// The viewer's target's cast and auras; empty without a living visible target.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[tsify(missing_as_null)]
pub struct TargetDetail {
    pub cast: Option<CastState>,
    pub auras: Vec<AuraState>,
}

/// An item stack in a bag slot or on a corpse.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct ItemStack {
    pub item_id: u32,
    pub quantity: u16,
}

impl From<core::ItemStack> for ItemStack {
    fn from(stack: core::ItemStack) -> Self {
        Self {
            item_id: stack.item().get(),
            quantity: stack.quantity(),
        }
    }
}

impl TryFrom<ItemStack> for core::ItemStack {
    type Error = String;

    fn try_from(stack: ItemStack) -> Convert<Self> {
        Self::new(core::ItemId::new(stack.item_id), stack.quantity)
            .map_err(|error| format!("{error:?}"))
    }
}

/// The sums of the equipped items' attributes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct StatTotals {
    pub stamina: u16,
    pub strength: u16,
    pub agility: u16,
    pub intellect: u16,
}

/// One boss drop as the viewer sees it (#404); `state.kind` picks the fields.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct DepthsDropView {
    pub drop: u8,
    pub item_id: u32,
    pub item_name: String,
    pub state: DepthsDropState,
}

/// A boss drop's state: `answer` is the viewer's `need`/`greed`/`pass` or null.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
#[tsify(missing_as_null)]
pub enum DepthsDropState {
    Rolling {
        #[tsify(type = "bigint")]
        deadline: u64,
        answer: Option<String>,
        may_need: bool,
    },
    Held {
        claimable: bool,
    },
    Awarded {
        won: bool,
        roll: u8,
        need: bool,
        pending: bool,
    },
}

/// The viewer's copy of the boss loot pool (#404).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct DepthsLootView {
    #[tsify(type = "bigint")]
    pub run_id: u64,
    pub drops: Vec<DepthsDropView>,
}

impl From<&core::DepthsLootView> for DepthsLootView {
    fn from(view: &core::DepthsLootView) -> Self {
        let choice = |choice: core::RollChoice| match choice {
            core::RollChoice::Need => "need",
            core::RollChoice::Greed => "greed",
            core::RollChoice::Pass => "pass",
        };
        Self {
            run_id: view.run_id,
            drops: view
                .drops
                .iter()
                .map(|drop| DepthsDropView {
                    drop: drop.drop,
                    item_id: drop.item.get(),
                    item_name: core::item_template(drop.item)
                        .map_or_else(|| "Unknown item".to_owned(), |item| item.name.to_owned()),
                    state: match drop.state {
                        core::DropView::Rolling {
                            deadline,
                            answer,
                            may_need,
                        } => DepthsDropState::Rolling {
                            deadline,
                            answer: answer.map(|answer| choice(answer).to_owned()),
                            may_need,
                        },
                        core::DropView::Held { claimable } => DepthsDropState::Held { claimable },
                        core::DropView::Awarded {
                            won,
                            roll,
                            need,
                            pending,
                        } => DepthsDropState::Awarded {
                            won,
                            roll,
                            need,
                            pending,
                        },
                    },
                })
                .collect(),
        }
    }
}

impl TryFrom<&DepthsLootView> for core::DepthsLootView {
    type Error = String;

    /// The pool a page view carries, for the panel rules that read it back (#1280).
    fn try_from(view: &DepthsLootView) -> Result<Self, String> {
        let choice = |answer: &str| match answer {
            "need" => Ok(core::RollChoice::Need),
            "greed" => Ok(core::RollChoice::Greed),
            "pass" => Ok(core::RollChoice::Pass),
            other => Err(format!("unknown roll answer {other}")),
        };
        Ok(Self {
            run_id: view.run_id,
            drops: view
                .drops
                .iter()
                .map(|drop| {
                    Ok(core::DepthsDropView {
                        drop: drop.drop,
                        item: core::ItemId::new(drop.item_id),
                        state: match &drop.state {
                            DepthsDropState::Rolling {
                                deadline,
                                answer,
                                may_need,
                            } => core::DropView::Rolling {
                                deadline: *deadline,
                                answer: answer.as_deref().map(choice).transpose()?,
                                may_need: *may_need,
                            },
                            DepthsDropState::Held { claimable } => core::DropView::Held {
                                claimable: *claimable,
                            },
                            DepthsDropState::Awarded {
                                won,
                                roll,
                                need,
                                pending,
                            } => core::DropView::Awarded {
                                won: *won,
                                roll: *roll,
                                need: *need,
                                pending: *pending,
                            },
                        },
                    })
                })
                .collect::<Result<_, String>>()?,
        })
    }
}

/// The selected corpse's complete remaining rewards.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct LootView {
    pub creature_id: u32,
    #[tsify(type = "bigint")]
    pub died_at: u64,
    pub money: u32,
    pub item: Option<ItemStack>,
    /// One unit of a quest item, dropped while a quest of the viewer needs it.
    pub quest_item: Option<ItemStack>,
}

/// An active quest and the current progress of each objective slot (collect counts included).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct QuestEntry {
    pub quest: u32,
    pub progress: [u8; 3],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct QuestMarker {
    pub npc: u32,
    pub marker: QuestMarkerKind,
}

/// The viewer's quests: turned-in quest IDs in ascending order, the log and the markers of quest
/// NPCs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct QuestSheet {
    #[serde(default)]
    pub class: Option<ClassId>,
    #[serde(default)]
    pub level: u8,
    pub completed: Vec<u32>,
    pub entries: Vec<QuestEntry>,
    pub markers: Vec<QuestMarker>,
}

impl From<&QuestSheet> for core::QuestSheet {
    fn from(sheet: &QuestSheet) -> Self {
        Self {
            class: sheet.class.map(Into::into),
            level: sheet.level,
            completed: sheet
                .completed
                .iter()
                .copied()
                .map(core::QuestId::new)
                .collect(),
            entries: sheet
                .entries
                .iter()
                .map(|entry| core::QuestEntry {
                    quest: core::QuestId::new(entry.quest),
                    progress: entry.progress,
                })
                .collect(),
            markers: sheet
                .markers
                .iter()
                .map(|marker| core::NpcMarker {
                    npc: core::NpcId::new(marker.npc),
                    marker: marker.marker.into(),
                })
                .collect(),
        }
    }
}

/// A door as every player sees it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct DoorState {
    pub door: u32,
    pub open: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct PieceState {
    pub piece: u32,
    pub stage: PieceStage,
}

/// A shrine seal (#1019): its stone piece, which of its glyphs are set (bit `i` for its `i`th)
/// and whether it stands open.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct SealState {
    pub piece: u32,
    pub set: u8,
    pub open: bool,
}

/// A shrine ward (#1019): its glyph and the tick its weak point closes again (0: never bared).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct WardState {
    pub mechanism: u32,
    pub exposed_until: u64,
}

mirror!(
    /// What was summoned (#293).
    #[serde(rename_all = "snake_case")]
    SummonedKind = core::SummonedTerrainKind {
        IceWall,
        EarthPillar
    }
);

/// Summoned terrain near the viewer (#293).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct SummonedState {
    pub id: u32,
    pub kind: SummonedKind,
    pub centre: [i32; 3],
    pub facing: u16,
    pub health_percent: u8,
}

/// A fired pressure trap near the viewer (#300).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct TrapState {
    pub id: u32,
    pub age: u16,
}

/// The night raid as seen near its target (#530): the assault phase (1–3, or 0 once it resolved
/// while the barn still recovers) and the barn's integrity in percent.
/// `aid` holds the indices of the aid tasks a lost raid left open, in `raidAid()` order (#531,
/// #882). `signs` is set on a forewarned evening, when the scouts' tracks lie on the approach,
/// and `scouted` once the viewer read them; `warned` once the guards accepted a report for the
/// coming or running raid, and `braced` holds the indices of its braced spots in `raidPrep()`
/// order (#532, #882). `standing` counts a running defence's civilians still on their feet
/// (#1019), null outside a defence.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct RaidSignal {
    pub phase: u8,
    pub integrity: u8,
    pub aid: Vec<u32>,
    pub signs: bool,
    pub warned: bool,
    pub braced: Vec<u32>,
    pub scouted: bool,
    pub standing: Option<u8>,
}

/// One projectile: position in units, heading/pitch in 1/65 536 turns (heading 0 is +Z).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct ProjectileState {
    pub id: u16,
    pub kind: ProjectileKind,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub yaw: u16,
    pub pitch: i16,
    pub stuck: bool,
    /// A thrown flask or bomb bursting where it is (#290).
    pub burst: bool,
}

/// One piece of a broken prop: position in units, rotation as a quaternion in 1/32 767 steps.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct DebrisState {
    pub id: u16,
    pub kind: DebrisKind,
    pub piece: u8,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub rotation: [i16; 4],
    /// Ticks since the break, saturating at 255.
    pub age: u8,
}

/// A load set down near the viewer (#1077): base in units and u16 yaw; `own` when the viewer set it
/// down and may lift it again.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct SetDownLoad {
    pub kind: LoadKind,
    pub own: bool,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub facing: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct StrikeAim {
    pub side: StrikeSide,
    pub height: StrikeHeight,
}

impl From<core::StrikeAim> for StrikeAim {
    fn from(aim: core::StrikeAim) -> Self {
        Self {
            side: aim.side.into(),
            height: aim.height.into(),
        }
    }
}

impl From<StrikeAim> for core::StrikeAim {
    fn from(aim: StrikeAim) -> Self {
        Self::new(aim.side.into(), aim.height.into())
    }
}

/// Feedback the viewer received in the projection's tick; cosmetic and lossy.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
#[tsify(missing_as_null)]
pub enum ZoneEvent {
    /// An ordinary attack rolled at `target`; a player's swing that covered nobody (#517) whiffs with null.
    AttackPerformed {
        source: EntityRef,
        target: Option<EntityRef>,
    },
    DamageDealt {
        source: EntityRef,
        target: EntityRef,
        amount: u16,
        critical: bool,
    },
    DamageTaken {
        source: EntityRef,
        target: EntityRef,
        amount: u16,
        critical: bool,
    },
    DamageObserved {
        source: EntityRef,
        target: EntityRef,
        amount: u16,
        critical: bool,
    },
    Miss {
        source: EntityRef,
        target: EntityRef,
    },
    Evade {
        source: EntityRef,
        target: EntityRef,
    },
    /// A world trap struck a unit (#300).
    TrapHit {
        trap: u32,
        target: EntityRef,
        amount: u16,
    },
    Died {
        entity: EntityRef,
        killer: Option<EntityRef>,
    },
    Error {
        code: ErrorCode,
        target: Option<EntityRef>,
    },
    CastStarted {
        source: EntityRef,
        target: Option<EntityRef>,
        ability: u32,
        ticks: u16,
    },
    AbilityUsed {
        source: EntityRef,
        target: Option<EntityRef>,
        ability: u32,
    },
    /// `source` swept a directed strike toward `aim`; `target` is the creature it struck, null a whiff.
    StrikeSwept {
        source: EntityRef,
        target: Option<EntityRef>,
        ability: u32,
        aim: StrikeAim,
    },
    /// `source` began a timed swing toward `aim` (#679): `startup` ticks of wind-up, then
    /// `active` ticks of sweep.
    SwingBegan {
        source: EntityRef,
        ability: u32,
        facing: u16,
        aim: StrikeAim,
        startup: u8,
        active: u8,
    },
    /// `source` began a basic strike (#885), contacting `contact` ticks from now.
    StrikeBegan {
        source: EntityRef,
        family: WeaponFamily,
        variant: StrikeVariant,
        contact: u16,
        /// The camera aim it was pressed with (#1319, yaw units, positive up); absent aims at each body.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        aim: Option<i16>,
    },
    /// The viewer's strike earned a timing `reward` (#928) lasting `ticks`.
    StrikeRewarded {
        source: EntityRef,
        reward: StrikeReward,
        ticks: u16,
    },
    /// The viewer's Sinister Strike caught `target` outside its frontal arc (#949).
    Flanked {
        source: EntityRef,
        target: EntityRef,
    },
    /// `source`'s sword met `target` (#1817): the offset in units from its centre, the struck
    /// volume's `part` code (0 head, 1 torso, 2 arm, 3 leg, 4 tail, 5 wing), and the blade's yaw
    /// (1/1024 turns) and rise (1/64 of a half turn) there.
    StrikeContact {
        source: EntityRef,
        target: EntityRef,
        offset: [i16; 3],
        part: u8,
        yaw: u16,
        rise: i8,
    },
    /// A beast `source` began its `attack` (#889), biting `contact` ticks from now.
    CreatureAttackBegan {
        source: EntityRef,
        attack: CreatureAttack,
        contact: u16,
    },
    /// An attack of `source` met one of `target`'s (#679).
    Clashed {
        source: EntityRef,
        target: EntityRef,
        meeting: ClashKind,
    },
    /// `target`'s guard fully blocked `source`'s blow of `amount` in `lane` (#156).
    Blocked {
        source: EntityRef,
        target: EntityRef,
        lane: StrikeHeight,
        amount: u16,
    },
    /// `source`'s blow overpowered `target`'s guard in `lane`; it recovers for `ticks` ticks.
    GuardBroken {
        source: EntityRef,
        target: EntityRef,
        lane: StrikeHeight,
        ticks: u16,
    },
    Healed {
        source: EntityRef,
        target: EntityRef,
        ability: u32,
        amount: u16,
    },
    AuraApplied {
        source: EntityRef,
        target: EntityRef,
        ability: u32,
        ticks: u16,
    },
    AuraRemoved {
        source: EntityRef,
        target: EntityRef,
        ability: u32,
    },
    Interrupted {
        source: Option<EntityRef>,
        target: EntityRef,
        ability: u32,
    },
    Absorbed {
        source: EntityRef,
        target: EntityRef,
        amount: u16,
    },
    /// Objective `objective` (its index) of `quest` reached `count`.
    QuestProgress {
        quest: u32,
        objective: u8,
        count: u8,
    },
    /// The viewer turned `quest` in.
    QuestCompleted { quest: u32 },
    /// The trailing lurker `source` lost interest in the diving viewer and swims home (#274).
    LostInterest { source: EntityRef },
    /// A night raid acknowledgment for the viewer (#532).
    Raid { notice: RaidNotice },
}

impl From<core::ZoneEvent> for ZoneEvent {
    fn from(event: core::ZoneEvent) -> Self {
        use core::ZoneEvent as E;
        match event {
            E::AttackPerformed { source, target } => Self::AttackPerformed {
                source: source.into(),
                target: entity(target),
            },
            E::DamageDealt {
                source,
                target,
                amount,
                critical,
            } => Self::DamageDealt {
                source: source.into(),
                target: target.into(),
                amount,
                critical,
            },
            E::DamageTaken {
                source,
                target,
                amount,
                critical,
            } => Self::DamageTaken {
                source: source.into(),
                target: target.into(),
                amount,
                critical,
            },
            E::DamageObserved {
                source,
                target,
                amount,
                critical,
            } => Self::DamageObserved {
                source: source.into(),
                target: target.into(),
                amount,
                critical,
            },
            E::Miss { source, target } => Self::Miss {
                source: source.into(),
                target: target.into(),
            },
            E::Evade { source, target } => Self::Evade {
                source: source.into(),
                target: target.into(),
            },
            E::TrapHit {
                trap,
                target,
                amount,
            } => Self::TrapHit {
                trap: trap.get(),
                target: target.into(),
                amount,
            },
            E::Died {
                entity: died,
                killer,
            } => Self::Died {
                entity: died.into(),
                killer: entity(killer),
            },
            E::Error { code, target } => Self::Error {
                code: code.into(),
                target: entity(target),
            },
            E::CastStarted {
                source,
                target,
                ability,
                ticks,
            } => Self::CastStarted {
                source: source.into(),
                target: entity(target),
                ability: ability.get(),
                ticks,
            },
            E::AbilityUsed {
                source,
                target,
                ability,
            } => Self::AbilityUsed {
                source: source.into(),
                target: entity(target),
                ability: ability.get(),
            },
            E::StrikeSwept {
                source,
                target,
                ability,
                aim,
            } => Self::StrikeSwept {
                source: source.into(),
                target: entity(target),
                ability: ability.get(),
                aim: aim.into(),
            },
            E::SwingBegan {
                source,
                ability,
                facing,
                aim,
                startup,
                active,
            } => Self::SwingBegan {
                source: source.into(),
                facing,
                ability: ability.get(),
                aim: aim.into(),
                startup,
                active,
            },
            E::StrikeBegan {
                source,
                family,
                variant,
                contact,
                aim,
            } => Self::StrikeBegan {
                source: source.into(),
                family: family.into(),
                variant: variant.into(),
                contact,
                aim,
            },
            E::StrikeRewarded {
                source,
                reward,
                ticks,
            } => Self::StrikeRewarded {
                source: source.into(),
                reward: reward.into(),
                ticks,
            },
            E::Flanked { source, target } => Self::Flanked {
                source: source.into(),
                target: target.into(),
            },
            E::StrikeContact {
                source,
                target,
                offset,
                part,
                yaw,
                rise,
            } => Self::StrikeContact {
                source: source.into(),
                target: target.into(),
                offset,
                part: part.code(),
                yaw,
                rise,
            },
            E::CreatureAttackBegan {
                source,
                attack,
                contact,
            } => Self::CreatureAttackBegan {
                source: source.into(),
                attack: attack.into(),
                contact,
            },
            E::Clashed {
                source,
                target,
                kind,
            } => Self::Clashed {
                source: source.into(),
                target: target.into(),
                meeting: kind.into(),
            },
            E::Blocked {
                source,
                target,
                lane,
                amount,
            } => Self::Blocked {
                source: source.into(),
                target: target.into(),
                lane: lane.into(),
                amount,
            },
            E::GuardBroken {
                source,
                target,
                lane,
                ticks,
            } => Self::GuardBroken {
                source: source.into(),
                target: target.into(),
                lane: lane.into(),
                ticks,
            },
            E::Healed {
                source,
                target,
                ability,
                amount,
            } => Self::Healed {
                source: source.into(),
                target: target.into(),
                ability: ability.get(),
                amount,
            },
            E::AuraApplied {
                source,
                target,
                ability,
                ticks,
            } => Self::AuraApplied {
                source: source.into(),
                target: target.into(),
                ability: ability.get(),
                ticks,
            },
            E::AuraRemoved {
                source,
                target,
                ability,
            } => Self::AuraRemoved {
                source: source.into(),
                target: target.into(),
                ability: ability.get(),
            },
            E::Interrupted {
                source,
                target,
                ability,
            } => Self::Interrupted {
                source: entity(source),
                target: target.into(),
                ability: ability.get(),
            },
            E::Absorbed {
                source,
                target,
                amount,
            } => Self::Absorbed {
                source: source.into(),
                target: target.into(),
                amount,
            },
            E::QuestProgress {
                quest,
                objective,
                count,
            } => Self::QuestProgress {
                quest: quest.get(),
                objective,
                count,
            },
            E::QuestCompleted { quest } => Self::QuestCompleted { quest: quest.get() },
            E::LostInterest { source } => Self::LostInterest {
                source: source.into(),
            },
            E::Raid { notice } => Self::Raid {
                notice: notice.into(),
            },
        }
    }
}

impl From<ZoneEvent> for core::ZoneEvent {
    fn from(event: ZoneEvent) -> Self {
        use ZoneEvent as E;
        use core::{AbilityId, QuestId};
        match event {
            E::AttackPerformed { source, target } => Self::AttackPerformed {
                source: source.into(),
                target: core_entity(target),
            },
            E::DamageDealt {
                source,
                target,
                amount,
                critical,
            } => Self::DamageDealt {
                source: source.into(),
                target: target.into(),
                amount,
                critical,
            },
            E::DamageTaken {
                source,
                target,
                amount,
                critical,
            } => Self::DamageTaken {
                source: source.into(),
                target: target.into(),
                amount,
                critical,
            },
            E::DamageObserved {
                source,
                target,
                amount,
                critical,
            } => Self::DamageObserved {
                source: source.into(),
                target: target.into(),
                amount,
                critical,
            },
            E::Miss { source, target } => Self::Miss {
                source: source.into(),
                target: target.into(),
            },
            E::Evade { source, target } => Self::Evade {
                source: source.into(),
                target: target.into(),
            },
            E::TrapHit {
                trap,
                target,
                amount,
            } => Self::TrapHit {
                trap: core::TrapId::new(trap),
                target: target.into(),
                amount,
            },
            E::Died {
                entity: died,
                killer,
            } => Self::Died {
                entity: died.into(),
                killer: core_entity(killer),
            },
            E::Error { code, target } => Self::Error {
                code: code.into(),
                target: core_entity(target),
            },
            E::CastStarted {
                source,
                target,
                ability,
                ticks,
            } => Self::CastStarted {
                source: source.into(),
                target: core_entity(target),
                ability: AbilityId::new(ability),
                ticks,
            },
            E::AbilityUsed {
                source,
                target,
                ability,
            } => Self::AbilityUsed {
                source: source.into(),
                target: core_entity(target),
                ability: AbilityId::new(ability),
            },
            E::StrikeSwept {
                source,
                target,
                ability,
                aim,
            } => Self::StrikeSwept {
                source: source.into(),
                target: core_entity(target),
                ability: AbilityId::new(ability),
                aim: aim.into(),
            },
            E::SwingBegan {
                source,
                ability,
                facing,
                aim,
                startup,
                active,
            } => Self::SwingBegan {
                source: source.into(),
                facing,
                ability: AbilityId::new(ability),
                aim: aim.into(),
                startup,
                active,
            },
            E::StrikeBegan {
                source,
                family,
                variant,
                contact,
                aim,
            } => Self::StrikeBegan {
                source: source.into(),
                family: family.into(),
                variant: variant.into(),
                contact,
                aim,
            },
            E::StrikeRewarded {
                source,
                reward,
                ticks,
            } => Self::StrikeRewarded {
                source: source.into(),
                reward: reward.into(),
                ticks,
            },
            E::Flanked { source, target } => Self::Flanked {
                source: source.into(),
                target: target.into(),
            },
            E::StrikeContact {
                source,
                target,
                offset,
                part,
                yaw,
                rise,
            } => Self::StrikeContact {
                source: source.into(),
                target: target.into(),
                offset,
                part: core::hurt::BodyPart::from_code(part).unwrap_or(core::hurt::BodyPart::Torso),
                yaw,
                rise,
            },
            E::CreatureAttackBegan {
                source,
                attack,
                contact,
            } => Self::CreatureAttackBegan {
                source: source.into(),
                attack: attack.into(),
                contact,
            },
            E::Clashed {
                source,
                target,
                meeting,
            } => Self::Clashed {
                source: source.into(),
                target: target.into(),
                kind: meeting.into(),
            },
            E::Blocked {
                source,
                target,
                lane,
                amount,
            } => Self::Blocked {
                source: source.into(),
                target: target.into(),
                lane: lane.into(),
                amount,
            },
            E::GuardBroken {
                source,
                target,
                lane,
                ticks,
            } => Self::GuardBroken {
                source: source.into(),
                target: target.into(),
                lane: lane.into(),
                ticks,
            },
            E::Healed {
                source,
                target,
                ability,
                amount,
            } => Self::Healed {
                source: source.into(),
                target: target.into(),
                ability: AbilityId::new(ability),
                amount,
            },
            E::AuraApplied {
                source,
                target,
                ability,
                ticks,
            } => Self::AuraApplied {
                source: source.into(),
                target: target.into(),
                ability: AbilityId::new(ability),
                ticks,
            },
            E::AuraRemoved {
                source,
                target,
                ability,
            } => Self::AuraRemoved {
                source: source.into(),
                target: target.into(),
                ability: AbilityId::new(ability),
            },
            E::Interrupted {
                source,
                target,
                ability,
            } => Self::Interrupted {
                source: core_entity(source),
                target: target.into(),
                ability: AbilityId::new(ability),
            },
            E::Absorbed {
                source,
                target,
                amount,
            } => Self::Absorbed {
                source: source.into(),
                target: target.into(),
                amount,
            },
            E::QuestProgress {
                quest,
                objective,
                count,
            } => Self::QuestProgress {
                quest: QuestId::new(quest),
                objective,
                count,
            },
            E::QuestCompleted { quest } => Self::QuestCompleted {
                quest: QuestId::new(quest),
            },
            E::LostInterest { source } => Self::LostInterest {
                source: source.into(),
            },
            E::Raid { notice } => Self::Raid {
                notice: notice.into(),
            },
        }
    }
}

/// A line the viewer heard: player `speaker` said or yelled `text`, or emoted.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(tag = "channel", rename_all = "lowercase")]
pub enum ChatLine {
    Say { speaker: u32, text: String },
    Yell { speaker: u32, text: String },
    Emote { speaker: u32, emote: EmoteName },
}

impl From<&core::ChatLine> for ChatLine {
    fn from(line: &core::ChatLine) -> Self {
        let speaker = line.speaker;
        match line.message {
            core::ChatMessage::Say(text) => Self::Say {
                speaker,
                text: text.as_str().to_owned(),
            },
            core::ChatMessage::Yell(text) => Self::Yell {
                speaker,
                text: text.as_str().to_owned(),
            },
            core::ChatMessage::Emote(emote) => Self::Emote {
                speaker,
                emote: emote.into(),
            },
        }
    }
}

impl TryFrom<&ChatLine> for core::ChatLine {
    type Error = String;

    fn try_from(line: &ChatLine) -> Convert<Self> {
        let (speaker, message) = match line {
            ChatLine::Say { speaker, text } => (*speaker, core::ChatMessage::Say(chat_text(text)?)),
            ChatLine::Yell { speaker, text } => {
                (*speaker, core::ChatMessage::Yell(chat_text(text)?))
            }
            ChatLine::Emote { speaker, emote } => {
                (*speaker, core::ChatMessage::Emote((*emote).into()))
            }
        };
        Ok(Self { speaker, message })
    }
}

fn chat_text(text: &str) -> Convert<core::ChatText> {
    core::ChatText::new(text).map_err(|error| error.to_string())
}

/// A player-visible projection as the browser presents it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null, large_number_types_as_bigints)]
pub struct ZoneSnapshot {
    pub zone_id: u32,
    #[tsify(type = "bigint")]
    pub tick: u64,
    #[tsify(type = "bigint")]
    pub content_revision: u64,
    pub acknowledged_sequence: u32,
    /// The player this projection is addressed to ("self").
    pub viewer_id: u32,
    pub viewer: ViewerState,
    /// Running cooldowns in ability order.
    pub cooldowns: Vec<CooldownState>,
    /// The viewer's auras in slot order.
    pub auras: Vec<AuraState>,
    /// The viewer's target's own target.
    pub target_of_target: Option<EntityRef>,
    pub target_detail: TargetDetail,
    #[tsify(type = "bigint")]
    pub inventory_revision: u64,
    /// Complete self bag; null only until an online session receives its first bag sheet (#544).
    pub inventory: Option<Vec<Option<ItemStack>>>,
    /// Item IDs by equipment slot (0 main hand … 5 feet), null when empty; present exactly with the bag.
    pub equipment: Option<Vec<Option<u32>>>,
    /// The equipment's stat totals, present exactly with the equipment.
    pub stats: Option<StatTotals>,
    /// Quest log, turned-in quests and NPC markers, present exactly with the bag.
    pub quests: Option<QuestSheet>,
    /// Complete eligible selected corpse sheet; null means no current sheet.
    pub loot: Option<LootView>,
    /// Every content door's state in ID order, the same for every viewer (#158).
    pub doors: Vec<DoorState>,
    /// Destructible pieces that are not intact, in ID order (#305).
    pub pieces: Vec<PieceState>,
    /// The ore veins spent at this tick, by their index in `veinSlots()` order (#917).
    pub depleted_veins: Vec<u32>,
    /// The shrine's seals and wards, in content order, the same for every viewer (#1019).
    pub seals: Vec<SealState>,
    pub wards: Vec<WardState>,
    /// Summoned terrain near the viewer, nearest first (#293).
    pub summoned: Vec<SummonedState>,
    /// Fired pressure traps near the viewer, nearest first (#300).
    pub traps: Vec<TrapState>,
    /// The night raid's signals while the viewer is near its target (#530); null otherwise.
    pub raid: Option<RaidSignal>,
    /// The viewer's party frame and any pending invite (#404); null before it has one.
    pub party: Option<crate::party::PartyView>,
    /// The viewer's copy of the boss loot pool (#404); null unless it is eligible.
    pub depths_loot: Option<DepthsLootView>,
    pub events: Vec<ZoneEvent>,
    /// Chat lines the viewer heard this tick, in delivery order; cosmetic and lossy like events.
    pub chat: Vec<ChatLine>,
    /// Priority order: the viewer, its target, then nearest first.
    pub entities: Vec<EntityState>,
    /// Arrows and bolts in flight or stuck, nearest first (#286).
    pub projectiles: Vec<ProjectileState>,
    /// Pieces of broken props, nearest first (#288).
    pub debris: Vec<DebrisState>,
    /// Loads set down near the viewer, nearest first (#1077).
    #[serde(default)]
    #[tsify(optional)]
    pub loads: Vec<SetDownLoad>,
    /// The public looks of the projected players with a class, in player order (#1371).
    #[serde(default)]
    #[tsify(optional)]
    pub looks: Vec<PlayerLookState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[tsify(
        optional,
        type = "{ player: number; hands: [number, number]; at_rest: boolean; motion: { Frame: number } | { Angles: number[] } }[]"
    )]
    pub fight_poses: Vec<core::FightPose>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[tsify(optional, type = "unknown[]")]
    pub foe_poses: Vec<core::FoePose>,
}

/// A projected player's public look (#1371): `mmorpg-core`'s stable option codes and the
/// cosmetic morphs to a byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct PlayerLookState {
    pub player: u32,
    pub hair: u8,
    pub hair_colour: u8,
    pub face: [u8; core::FACE_FEATURES],
    pub morphs: [u8; 4],
    /// The facial hair code (#1373); absent reads clean-shaven.
    #[serde(default)]
    #[tsify(optional)]
    pub facial_hair: u8,
    /// The facial hair's own colour, 0 following the hair, else a colour code plus one.
    #[serde(default)]
    #[tsify(optional)]
    pub facial_hair_colour: u8,
    /// The skin tone byte (#1372); absent reads the default tone.
    #[serde(default = "default_skin_tone")]
    #[tsify(optional)]
    pub skin_tone: u8,
    /// The iris and age codes (#1372); absent read brown and adult.
    #[serde(default)]
    #[tsify(optional)]
    pub iris: u8,
    #[serde(default)]
    #[tsify(optional)]
    pub age: u8,
    /// The face controls (#1372), a byte each with 128 neutral; absent reads all neutral.
    #[serde(default = "neutral_controls")]
    #[tsify(optional)]
    pub controls: [u8; core::FACE_CONTROLS],
    /// The marks' strengths (#1372); absent reads unmarked.
    #[serde(default)]
    #[tsify(optional)]
    pub marks: [u8; core::MARKS],
}

const fn default_skin_tone() -> u8 {
    core::DEFAULT_SKIN_TONE
}

const fn neutral_controls() -> [u8; core::FACE_CONTROLS] {
    core::FaceDetail::DEFAULT.controls
}

impl From<&core::PlayerLook> for PlayerLookState {
    fn from(look: &core::PlayerLook) -> Self {
        let detail = &look.look.detail;
        Self {
            player: look.player,
            hair: look.look.hair.code(),
            hair_colour: look.look.hair_colour.code(),
            face: look.look.face.codes(),
            morphs: look.look.morphs,
            facial_hair: look.look.facial_hair.code(),
            facial_hair_colour: core::HairColour::optional_code(look.look.facial_hair_colour),
            skin_tone: look.look.skin_tone,
            iris: detail.iris.code(),
            age: detail.age.code(),
            controls: detail.controls,
            marks: detail.marks,
        }
    }
}

impl TryFrom<&PlayerLookState> for core::PlayerLook {
    type Error = String;

    fn try_from(look: &PlayerLookState) -> Convert<Self> {
        let unknown = || format!("player {} has an unknown look", look.player);
        Ok(Self {
            player: look.player,
            look: core::AppearanceView {
                hair: core::HairStyle::from_code(look.hair).ok_or_else(unknown)?,
                hair_colour: core::HairColour::from_code(look.hair_colour).ok_or_else(unknown)?,
                face: core::Face::from_codes(look.face).map_err(|_| unknown())?,
                morphs: look.morphs,
                facial_hair: core::FacialHair::from_code(look.facial_hair).ok_or_else(unknown)?,
                facial_hair_colour: core::HairColour::from_optional_code(look.facial_hair_colour)
                    .ok_or_else(unknown)?,
                skin_tone: look.skin_tone,
                detail: core::FaceDetail {
                    controls: look.controls,
                    iris: core::Iris::from_code(look.iris).ok_or_else(unknown)?,
                    age: core::Age::from_code(look.age).ok_or_else(unknown)?,
                    marks: look.marks,
                },
            },
        })
    }
}

/// The page's per-tick view of an ingested projection (#1009, #1084): the viewer's own state,
/// its sheets and the events its panels answer. Its units cross beside it as packed records
/// ([`crate::page_frame`]); projectiles, debris, traps, chat and the other events stay in the
/// session's store, where the presenters and client rules read them, so the JS objects a tick
/// materialises do not grow with what the viewer sees.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null, large_number_types_as_bigints)]
pub struct ProjectionPage {
    pub zone_id: u32,
    #[tsify(type = "bigint")]
    pub tick: u64,
    #[tsify(type = "bigint")]
    pub content_revision: u64,
    pub acknowledged_sequence: u32,
    /// The player this projection is addressed to ("self").
    pub viewer_id: u32,
    /// The projection's id in the page, unique across sessions: the client rules read the
    /// decoded projection it names instead of the page object (#1257).
    pub frame: u32,
    pub viewer: ViewerState,
    /// Running cooldowns in ability order.
    pub cooldowns: Vec<CooldownState>,
    /// The viewer's auras in slot order.
    pub auras: Vec<AuraState>,
    /// The viewer's target's own target.
    pub target_of_target: Option<EntityRef>,
    pub target_detail: TargetDetail,
    #[tsify(type = "bigint")]
    pub inventory_revision: u64,
    /// Complete self bag; null when unchanged since the previous view, and until an online
    /// session receives its first bag sheet (#544).
    pub inventory: Option<Vec<Option<ItemStack>>>,
    /// Item IDs by equipment slot (0 main hand … 5 feet), null when empty; present exactly with the bag.
    pub equipment: Option<Vec<Option<u32>>>,
    /// The equipment's stat totals, present exactly with the equipment.
    pub stats: Option<StatTotals>,
    /// Quest log, turned-in quests and NPC markers; null when unchanged since the previous view.
    pub quests: Option<QuestSheet>,
    /// Complete eligible selected corpse sheet; null means no current sheet.
    pub loot: Option<LootView>,
    /// Every content door's state in ID order, the same for every viewer (#158).
    pub doors: Vec<DoorState>,
    /// The ore veins spent at this tick, by their index in `veinSlots()` order (#917).
    pub depleted_veins: Vec<u32>,
    /// The night raid's signals while the viewer is near its target (#530); null otherwise.
    pub raid: Option<RaidSignal>,
    /// The viewer's party frame and any pending invite (#404); null before it has one.
    pub party: Option<crate::party::PartyView>,
    /// The viewer's copy of the boss loot pool (#404); null unless it is eligible.
    pub depths_loot: Option<DepthsLootView>,
    /// The events that answer the viewer's own intents, in event order: errors and quest
    /// progress and completion, which the page's panels read.
    pub feedback: Vec<ZoneEvent>,
}

impl From<&core::ZoneSnapshot> for ZoneSnapshot {
    fn from(snapshot: &core::ZoneSnapshot) -> Self {
        let ProjectionPage {
            zone_id,
            tick,
            content_revision,
            acknowledged_sequence,
            viewer_id,
            frame: _,
            viewer,
            cooldowns,
            auras,
            target_of_target,
            target_detail,
            inventory_revision,
            inventory,
            equipment,
            stats,
            quests,
            loot,
            doors,
            depleted_veins,
            raid,
            party,
            depths_loot,
            feedback: _,
        } = ProjectionPage::view(snapshot, true, true, 0);
        Self {
            zone_id,
            tick,
            content_revision,
            acknowledged_sequence,
            viewer_id,
            viewer,
            cooldowns,
            auras,
            target_of_target,
            target_detail,
            inventory_revision,
            inventory,
            equipment,
            stats,
            quests,
            loot,
            doors,
            pieces: snapshot
                .pieces
                .iter()
                .map(|piece| PieceState {
                    piece: piece.piece.get(),
                    stage: piece.stage.into(),
                })
                .collect(),
            depleted_veins,
            seals: snapshot
                .seals
                .iter()
                .map(|seal| SealState {
                    piece: seal.piece.get(),
                    set: seal.set,
                    open: seal.open,
                })
                .collect(),
            wards: snapshot
                .wards
                .iter()
                .map(|ward| WardState {
                    mechanism: ward.mechanism.get(),
                    exposed_until: ward.exposed_until,
                })
                .collect(),
            summoned: snapshot
                .summoned
                .iter()
                .map(|view| SummonedState {
                    id: view.id,
                    kind: view.kind.into(),
                    centre: view.centre,
                    facing: view.facing,
                    health_percent: view.health_percent,
                })
                .collect(),
            traps: snapshot
                .traps
                .iter()
                .map(|view| TrapState {
                    id: view.id.get(),
                    age: view.age,
                })
                .collect(),
            raid,
            party,
            depths_loot,
            events: snapshot.events.iter().copied().map(Into::into).collect(),
            chat: snapshot.chat.iter().map(Into::into).collect(),
            entities: snapshot.entities.iter().map(Into::into).collect(),
            projectiles: snapshot
                .projectiles
                .iter()
                .map(|projectile| {
                    let [x, y, z] = projectile.position;
                    ProjectileState {
                        id: projectile.id,
                        kind: projectile.kind.into(),
                        x,
                        y,
                        z,
                        yaw: projectile.yaw,
                        pitch: projectile.pitch,
                        stuck: projectile.stuck,
                        burst: projectile.burst,
                    }
                })
                .collect(),
            debris: snapshot
                .debris
                .iter()
                .map(|debris| {
                    let [x, y, z] = debris.position;
                    DebrisState {
                        id: debris.id,
                        kind: debris.kind.into(),
                        piece: debris.piece,
                        x,
                        y,
                        z,
                        rotation: debris.rotation,
                        age: debris.age,
                    }
                })
                .collect(),
            loads: snapshot
                .loads
                .iter()
                .map(|load| {
                    let [x, y, z] = load.at;
                    SetDownLoad {
                        kind: load.kind.into(),
                        own: load.own,
                        x,
                        y,
                        z,
                        facing: load.facing,
                    }
                })
                .collect(),
            fight_poses: snapshot.fight_poses.clone(),
            foe_poses: snapshot.foe_poses.clone(),
            looks: snapshot.looks.iter().map(PlayerLookState::from).collect(),
        }
    }
}

impl ProjectionPage {
    /// The page's view of `snapshot`, projection `frame` of the page (#1009, #1084): without the
    /// bag sheet (inventory, equipment and stats null) unless `bag`, and without the quest sheet
    /// unless `quests`, so a sheet the page already holds is not converted again.
    #[must_use]
    pub fn view(snapshot: &core::ZoneSnapshot, bag: bool, quests: bool, frame: u32) -> Self {
        let viewer = &snapshot.viewer;
        let [min, max] = viewer.damage;
        Self {
            zone_id: snapshot.zone_id.get(),
            tick: snapshot.tick,
            content_revision: snapshot.content_revision,
            acknowledged_sequence: snapshot.acknowledged_sequence,
            viewer_id: snapshot.viewer_id,
            frame,
            viewer: ViewerState {
                fight: viewer.fight,
                training: viewer.training.clone(),
                claimed_encounter: viewer.claimed_encounter.map(|claim| ClaimedEncounterId {
                    zone: claim.zone.get(),
                    anchor: claim.anchor.get(),
                    generation: claim.generation,
                    claimed_at: claim.claimed_at,
                }),
                copper: viewer.copper,
                experience: viewer.experience,
                experience_to_next_level: viewer.experience_to_next_level,
                health: viewer.health,
                max_health: viewer.max_health,
                level: viewer.level,
                dead: viewer.dead,
                in_combat: viewer.in_combat,
                weapon_drawn: viewer.weapon_drawn,
                target: entity(viewer.target),
                class_choice: viewer.class.map(|choice| ClassChoice {
                    class_id: choice.class.into(),
                    sex: choice.sex.into(),
                }),
                resource: viewer.resource.map(|resource| ResourceState {
                    kind: resource.kind.into(),
                    value: resource.value,
                    max: resource.max,
                }),
                cast: viewer.cast.map(Into::into),
                global_cooldown: viewer.global_cooldown,
                global_cooldown_total: viewer.global_cooldown_total,
                reset_cooldown: viewer.reset_cooldown,
                hold: viewer.hold.map(Into::into),
                damage: DamageRange { min, max },
                guard: GuardState {
                    raised: viewer.guard.raised.map(Into::into),
                    protecting: viewer.guard.protecting,
                    broken: viewer.guard.broken,
                },
                stance: viewer.stance.map(Into::into),
                combo: viewer.combo.map(Into::into),
                breath: viewer.breath,
                sword_mastery: viewer.mastery.sword.level,
                sword_practice: viewer.mastery.sword.progress,
                sword_practice_to_next: core::practice_to_next_level(viewer.mastery.sword.level)
                    .unwrap_or(0),
                spear_mastery: viewer.mastery.spear.level,
                spear_practice: viewer.mastery.spear.progress,
                spear_practice_to_next: core::practice_to_next_level(viewer.mastery.spear.level)
                    .unwrap_or(0),
                reckoning: viewer.reckoning,
                waystones: viewer.waystones.iter().map(core::WaystoneId::get).collect(),
                discoveries: viewer.discoveries.iter().map(|area| area.get()).collect(),
                rares: viewer.rares.iter().copied().collect(),
                vendor_limits: viewer
                    .vendor_limits
                    .iter()
                    .copied()
                    .map(Into::into)
                    .collect(),
            },
            cooldowns: snapshot
                .cooldowns
                .iter()
                .map(|cooldown| CooldownState {
                    ability: cooldown.ability.get(),
                    remaining: cooldown.remaining,
                })
                .collect(),
            auras: snapshot.auras.iter().map(Into::into).collect(),
            target_of_target: entity(snapshot.target_of_target),
            target_detail: TargetDetail {
                cast: snapshot.target_detail.cast.map(Into::into),
                auras: snapshot
                    .target_detail
                    .auras
                    .iter()
                    .map(Into::into)
                    .collect(),
            },
            inventory_revision: snapshot.inventory_revision,
            inventory: snapshot
                .inventory
                .as_ref()
                .filter(|_| bag)
                .map(|inventory| {
                    inventory
                        .slots()
                        .iter()
                        .map(|slot| slot.map(Into::into))
                        .collect()
                }),
            equipment: snapshot.equipment.filter(|_| bag).map(|equipment| {
                equipment
                    .slots()
                    .iter()
                    .map(|slot| slot.map(core::ItemId::get))
                    .collect()
            }),
            stats: snapshot.equipment.filter(|_| bag).map(|equipment| {
                let totals = equipment.totals();
                StatTotals {
                    stamina: totals.stamina,
                    strength: totals.strength,
                    agility: totals.agility,
                    intellect: totals.intellect,
                }
            }),
            quests: snapshot
                .quests
                .as_ref()
                .filter(|_| quests)
                .map(|sheet| QuestSheet {
                    class: sheet.class.map(Into::into),
                    level: sheet.level,
                    completed: sheet.completed.iter().map(|quest| quest.get()).collect(),
                    entries: sheet
                        .entries
                        .iter()
                        .map(|entry| QuestEntry {
                            quest: entry.quest.get(),
                            progress: entry.progress,
                        })
                        .collect(),
                    markers: sheet
                        .markers
                        .iter()
                        .map(|marker| QuestMarker {
                            npc: marker.npc.get(),
                            marker: marker.marker.into(),
                        })
                        .collect(),
                }),
            loot: snapshot.loot.map(|loot| LootView {
                creature_id: loot.claim.creature.get(),
                died_at: loot.claim.died_at,
                money: loot.rewards.money,
                item: loot.rewards.item.map(Into::into),
                quest_item: loot.rewards.quest_item.map(Into::into),
            }),
            doors: snapshot
                .doors
                .iter()
                .map(|door| DoorState {
                    door: door.door.get(),
                    open: door.open,
                })
                .collect(),
            depleted_veins: snapshot.depleted_veins.clone(),
            party: snapshot
                .party
                .as_ref()
                .map(|state| crate::party::party_view(state, snapshot.viewer_id)),
            depths_loot: snapshot.depths_loot.as_ref().map(DepthsLootView::from),
            raid: snapshot.raid.as_ref().map(|raid| RaidSignal {
                phase: raid.phase,
                integrity: raid.integrity,
                aid: raid.aid.iter().copied().collect(),
                signs: raid.signs,
                warned: raid.warned,
                braced: raid.braced.iter().copied().collect(),
                scouted: raid.scouted,
                standing: raid.standing,
            }),
            feedback: snapshot
                .events
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        core::ZoneEvent::Error { .. }
                            | core::ZoneEvent::QuestProgress { .. }
                            | core::ZoneEvent::QuestCompleted { .. }
                    )
                })
                .copied()
                .map(Into::into)
                .collect(),
        }
    }
}

impl TryFrom<&ZoneSnapshot> for core::ZoneSnapshot {
    type Error = String;

    fn try_from(snapshot: &ZoneSnapshot) -> Convert<Self> {
        let viewer = &snapshot.viewer;
        let waystones =
            viewer
                .waystones
                .iter()
                .try_fold(core::WaystoneSet::EMPTY, |set, &id| {
                    core::WaystoneId::new(id)
                        .map(|id| set.with(id))
                        .ok_or_else(|| format!("unknown waystone {id}"))
                })?;
        let inventory = snapshot
            .inventory
            .as_ref()
            .map(|bag| {
                let slots = bag
                    .iter()
                    .map(|slot| slot.map(core::ItemStack::try_from).transpose())
                    .collect::<Convert<Vec<_>>>()?;
                let slots = slots
                    .try_into()
                    .map_err(|_| "a bag has sixteen slots".to_owned())?;
                Ok::<_, String>(core::Inventory::from_slots(slots))
            })
            .transpose()?;
        let equipment = snapshot
            .equipment
            .as_ref()
            .map(|slots| {
                let slots: Vec<_> = slots
                    .iter()
                    .map(|slot| slot.map(core::ItemId::new))
                    .collect();
                let slots = slots
                    .try_into()
                    .map_err(|_| "equipment has six slots".to_owned())?;
                core::Equipment::from_slots(slots).map_err(|error| format!("{error:?}"))
            })
            .transpose()?;
        let loot = snapshot
            .loot
            .map(|loot| {
                Ok::<_, String>(core::LootView {
                    claim: core::LootClaim {
                        creature: core::CreatureId::new(loot.creature_id),
                        died_at: loot.died_at,
                    },
                    rewards: core::LootRewards {
                        money: loot.money,
                        item: loot.item.map(TryInto::try_into).transpose()?,
                        quest_item: loot.quest_item.map(TryInto::try_into).transpose()?,
                    },
                })
            })
            .transpose()?;
        Ok(Self {
            content_revision: snapshot.content_revision,
            acknowledged_sequence: snapshot.acknowledged_sequence,
            viewer_id: snapshot.viewer_id,
            zone_id: core::ZoneId::new(snapshot.zone_id),
            tick: snapshot.tick,
            viewer: core::ViewerState {
                fight: viewer.fight,
                training: viewer.training.clone(),
                claimed_encounter: viewer
                    .claimed_encounter
                    .map(|claim| core::ClaimedEncounterId {
                        zone: core::ZoneId::new(claim.zone),
                        anchor: core::CreatureId::new(claim.anchor),
                        generation: claim.generation,
                        claimed_at: claim.claimed_at,
                    }),
                copper: viewer.copper,
                experience: viewer.experience,
                experience_to_next_level: viewer.experience_to_next_level,
                health: viewer.health,
                max_health: viewer.max_health,
                level: viewer.level,
                dead: viewer.dead,
                in_combat: viewer.in_combat,
                weapon_drawn: viewer.weapon_drawn,
                target: core_entity(viewer.target),
                class: viewer.class_choice.map(|choice| core::ClassChoice {
                    class: choice.class_id.into(),
                    sex: choice.sex.into(),
                }),
                resource: viewer.resource.map(|resource| core::ResourceView {
                    kind: resource.kind.into(),
                    value: resource.value,
                    max: resource.max,
                }),
                cast: viewer.cast.map(Into::into),
                global_cooldown: viewer.global_cooldown,
                global_cooldown_total: viewer.global_cooldown_total,
                reset_cooldown: viewer.reset_cooldown,
                hold: viewer.hold.map(Into::into),
                damage: [viewer.damage.min, viewer.damage.max],
                guard: core::GuardView {
                    raised: viewer.guard.raised.map(Into::into),
                    protecting: viewer.guard.protecting,
                    broken: viewer.guard.broken,
                },
                stance: viewer.stance.map(Into::into),
                combo: viewer.combo.map(Into::into),
                breath: viewer.breath,
                reckoning: viewer.reckoning,
                mastery: core::WeaponMastery {
                    sword: core::Mastery {
                        level: viewer.sword_mastery,
                        progress: viewer.sword_practice,
                    },
                    spear: core::Mastery {
                        level: viewer.spear_mastery,
                        progress: viewer.spear_practice,
                    },
                },
                // The page never sees the walk's footing (#1763): its predictor reconciles from
                // the decoded projection.
                footing: core::Footing::STILL,
                velocity: [0; 3],
                waystones,
                discoveries: viewer
                    .discoveries
                    .iter()
                    .copied()
                    .map(core::AreaId::new)
                    .collect(),
                rares: viewer.rares.iter().copied().collect(),
                vendor_limits: viewer
                    .vendor_limits
                    .iter()
                    .copied()
                    .map(Into::into)
                    .collect(),
            },
            cooldowns: snapshot
                .cooldowns
                .iter()
                .map(|cooldown| core::Cooldown {
                    ability: core::AbilityId::new(cooldown.ability),
                    remaining: cooldown.remaining,
                })
                .collect(),
            auras: snapshot.auras.iter().map(Into::into).collect(),
            target_of_target: core_entity(snapshot.target_of_target),
            target_detail: core::TargetDetail {
                cast: snapshot.target_detail.cast.map(Into::into),
                auras: snapshot
                    .target_detail
                    .auras
                    .iter()
                    .map(Into::into)
                    .collect(),
            },
            inventory_revision: snapshot.inventory_revision,
            inventory,
            equipment,
            quests: snapshot.quests.as_ref().map(Into::into),
            loot,
            events: snapshot.events.iter().copied().map(Into::into).collect(),
            chat: snapshot
                .chat
                .iter()
                .map(TryInto::try_into)
                .collect::<Convert<_>>()?,
            entities: snapshot.entities.iter().map(Into::into).collect(),
            doors: snapshot
                .doors
                .iter()
                .map(|door| core::DoorView {
                    door: core::DoorId::new(door.door),
                    open: door.open,
                })
                .collect(),
            projectiles: snapshot
                .projectiles
                .iter()
                .map(|projectile| core::ProjectileView {
                    id: projectile.id,
                    kind: projectile.kind.into(),
                    position: [projectile.x, projectile.y, projectile.z],
                    yaw: projectile.yaw,
                    pitch: projectile.pitch,
                    stuck: projectile.stuck,
                    burst: projectile.burst,
                })
                .collect(),
            debris: snapshot
                .debris
                .iter()
                .map(|debris| core::DebrisView {
                    id: debris.id,
                    kind: debris.kind.into(),
                    piece: debris.piece,
                    position: [debris.x, debris.y, debris.z],
                    rotation: debris.rotation,
                    age: debris.age,
                })
                .collect(),
            loads: snapshot
                .loads
                .iter()
                .map(|load| core::LoadView {
                    kind: load.kind.into(),
                    own: load.own,
                    at: [load.x, load.y, load.z],
                    facing: load.facing,
                })
                .collect(),
            pieces: snapshot
                .pieces
                .iter()
                .map(|piece| core::PieceView {
                    piece: core::PieceId::new(piece.piece),
                    stage: piece.stage.into(),
                })
                .collect(),
            depleted_veins: snapshot.depleted_veins.clone(),
            seals: snapshot
                .seals
                .iter()
                .map(|seal| core::SealView {
                    piece: core::PieceId::new(seal.piece),
                    set: seal.set,
                    open: seal.open,
                })
                .collect(),
            wards: snapshot
                .wards
                .iter()
                .map(|ward| core::WardView {
                    mechanism: core::MechanismId::new(ward.mechanism),
                    exposed_until: ward.exposed_until,
                })
                .collect(),
            summoned: snapshot
                .summoned
                .iter()
                .map(|view| core::SummonedView {
                    id: view.id,
                    kind: view.kind.into(),
                    centre: view.centre,
                    facing: view.facing,
                    health_percent: view.health_percent,
                })
                .collect(),
            traps: snapshot
                .traps
                .iter()
                .map(|view| core::TrapView {
                    id: core::TrapId::new(view.id),
                    age: view.age,
                })
                .collect(),
            raid: snapshot.raid.as_ref().map(|raid| core::RaidView {
                phase: raid.phase,
                integrity: raid.integrity,
                aid: raid.aid.iter().copied().collect(),
                signs: raid.signs,
                warned: raid.warned,
                braced: raid.braced.iter().copied().collect(),
                scouted: raid.scouted,
                standing: raid.standing,
            }),
            // The party sheet only informs the page's own frame; nothing presents it back.
            party: None,
            fight_poses: snapshot.fight_poses.clone(),
            foe_poses: snapshot.foe_poses.clone(),
            looks: snapshot
                .looks
                .iter()
                .map(core::PlayerLook::try_from)
                .collect::<Convert<_>>()?,
            depths_loot: snapshot
                .depths_loot
                .as_ref()
                .map(core::DepthsLootView::try_from)
                .transpose()?,
        })
    }
}

/// A minion group order (#295, Atlas 5.2.84): attack a unit, defend an XZ point (units), follow or retreat.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(tag = "order", rename_all = "lowercase")]
pub enum MinionOrder {
    Follow,
    Attack { target: EntityRef },
    Defend { point: [i32; 2] },
    Retreat,
}

/// One player intent. The session supplies player identity and sequence separately.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
#[tsify(missing_as_null, large_number_types_as_bigints)]
pub enum WorldCommand {
    Move {
        #[tsify(type = "Axis")]
        forward: i8,
        #[tsify(type = "Axis")]
        strafe: i8,
        facing: u16,
    },
    Loot {
        creature_id: u32,
        #[tsify(type = "bigint")]
        died_at: u64,
    },
    Jump,
    /// A dodge roll (#516) along the held movement, or straight back without any; the zone decides if it can start.
    Roll,
    /// Held swim ascent (`1`), descent (`-1`) or neither (#274); the zone ignores it out of the water.
    Rise {
        #[tsify(type = "Axis")]
        rise: i8,
    },
    /// Selects a unit, or clears the selection with `null`.
    SelectTarget {
        target: Option<EntityRef>,
    },
    /// Swings the weapon once toward `facing` (u16 yaw, #517); the zone hits what its slash meets,
    /// aimed at the camera's pitch `aim` (yaw units, positive up, #1319) when given.
    Swing {
        facing: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        aim: Option<i16>,
    },
    /// One fighting input under the fresh rules (#1896, Atlas 5.2.i1896): `yaw` and `pitch` (yaw
    /// units above the horizon) are where the reticle points as seen from the fighter. No unit
    /// is named; only a fight that plays by the fresh rules answers it.
    Fight {
        input: FightInput,
        yaw: u16,
        pitch: i16,
    },
    ReleaseSpirit,
    /// Reset Character (#1525): the zone returns the player to its release spot by the ordinary
    /// respawn, or refuses it in combat.
    ResetCharacter,
    MoveItem {
        source: u8,
        destination: u8,
        quantity: u16,
    },
    /// A class ability at `target`, or at the current selection with `null`.
    UseAbility {
        ability: u32,
        target: Option<EntityRef>,
        /// Turn to this yaw first (#884); `null` keeps the current facing.
        facing: Option<u16>,
    },
    /// The held key that used `ability` went up, or `input-bindings` retired its hold (#414).
    ReleaseAbility {
        ability: u32,
        retired: bool,
    },
    /// Heroic Strike's directed mode: turn to `facing` (u16 yaw) and sweep toward `aim`.
    DirectedStrike {
        ability: u32,
        facing: u16,
        aim: StrikeAim,
    },
    /// Holds the shield guard in `lane`, or lowers it with `null` (#156).
    Guard {
        lane: Option<StrikeHeight>,
    },
    /// Explicit draw or sheathe (#802); ordinary hands-free actions require sheathing.
    SetWeaponDrawn {
        drawn: bool,
    },
    Training {
        control: TrainingControl,
    },
    /// The player's own look (#1371): appearance bytes from `appearanceFromSave`.
    CustomizeAppearance {
        look: Vec<u8>,
    },
    CancelCast,
    /// Class 0 Warden … 6 Druid; sex 0 female, 1 male. The zone refuses invalid values.
    ChooseClass {
        class_id: u8,
        sex: u8,
    },
    /// Equips the item in a bag slot, swapping any item already in its equipment slot.
    EquipItem {
        bag_slot: u8,
    },
    /// Equipment slot 0 main hand, 1 off hand, 2 head, 3 chest, 4 legs, 5 feet.
    UnequipItem {
        equipment_slot: u8,
    },
    /// Buys `quantity` units of the vendor NPC's offer at index `offer`.
    BuyItem {
        npc: u32,
        offer: u32,
        quantity: u16,
    },
    /// Sells `quantity` units from one of the player's own bag slots to the vendor NPC.
    SellItem {
        npc: u32,
        bag_slot: u8,
        quantity: u16,
    },
    /// Says (20 m) or yells (60 m) one line of 1–80 UTF-8 bytes; the zone rate-limits speakers.
    Chat {
        channel: ChatChannel,
        text: String,
    },
    Emote {
        emote: EmoteName,
    },
    /// Accepts `quest` from its giver `npc`; the zone checks reach and availability.
    AcceptQuest {
        npc: u32,
        quest: u32,
    },
    /// Turns `quest` in at its ender `npc`, taking reward `choice` (0 when it offers none).
    CompleteQuest {
        npc: u32,
        quest: u32,
        choice: u8,
    },
    AbandonQuest {
        quest: u32,
    },
    /// Opens (`open`) or closes content door `door` (#158); the zone checks reach and blockers.
    UseDoor {
        door: u32,
        open: bool,
    },
    /// Sits on seat `seat`, or on the ground with none (#619); the zone checks the rest.
    Sit {
        seat: Option<u32>,
    },
    /// Travels from the waystone in reach to unlocked waystone `waystone` (#145).
    UseWaystone {
        waystone: u32,
    },
    /// Tends or mends open aid task `task` of a lost night raid's aftermath (#531).
    RaidAid {
        task: u32,
    },
    /// Gathers ore vein `node` (#917, its index in `veinSlots()` order) when it is full and in reach.
    Gather {
        node: u32,
    },
    /// Inspects quest evidence `spot` (#1019, from `evidenceInReach()`) an active quest needs.
    Inspect {
        spot: u32,
    },
    /// Performs the next open quest action at NPC `npc_id` (#1019, see `questActionAt()`): gives
    /// it a quest item, asks it for an interview or starts escorting it.
    QuestAction {
        npc_id: u32,
    },
    /// Decides the open decision at NPC `npc_id` (#1019, see `dialogView().decision`): option is
    /// 1-based into its options.
    Decide {
        npc_id: u32,
        option: u8,
    },
    /// Works mechanism `mechanism` (#1019, see `mechanismInReach()`): a seal's or a ward's glyph.
    Operate {
        mechanism: u32,
    },
    /// Lifts a load (#1077, see `liftInReach()`): from load source `source`, or with 0 the
    /// player's own set-down load.
    Lift {
        source: u32,
    },
    /// Sets the carried load down at the player's feet (#1077).
    SetDown,
    /// Skins a beast corpse the player may loot (#917): once per death.
    Skin {
        creature_id: u32,
    },
    /// Answers a boss drop's roll window (#404): `choice` is need, greed or pass.
    RollDepthsDrop {
        #[tsify(type = "bigint")]
        run: u64,
        drop: u8,
        choice: String,
    },
    /// Takes a held boss drop (#404).
    ClaimDepthsDrop {
        #[tsify(type = "bigint")]
        run: u64,
        drop: u8,
    },
    /// One preparation step before a forewarned night raid (#532): 0 reads the tracks, 1 reports
    /// them to the lookout, `2 + k` braces the barn at brace spot `k`.
    RaidPrepare {
        step: u32,
    },
    /// Starts repairing a destructible piece (#305), or stops with `null`.
    Repair {
        piece: Option<u32>,
    },
    /// Orders all of a Necromancer's minions at once (#295); the zone checks the target or point.
    CommandMinions {
        order: MinionOrder,
    },
}

fn axis(value: i8) -> Convert<i8> {
    if (-1..=1).contains(&value) {
        Ok(value)
    } else {
        Err("movement components must be -1, 0 or 1".to_owned())
    }
}

impl TryFrom<&WorldCommand> for core::ZoneCommand {
    type Error = String;

    fn try_from(command: &WorldCommand) -> Convert<Self> {
        use WorldCommand as C;
        Ok(match command.clone() {
            C::Move {
                forward,
                strafe,
                facing,
            } => Self::Move {
                forward: axis(forward)?,
                strafe: axis(strafe)?,
                facing,
            },
            C::Loot {
                creature_id,
                died_at,
            } => Self::Loot(core::LootClaim {
                creature: core::CreatureId::new(creature_id),
                died_at,
            }),
            C::Jump => Self::Jump,
            C::Roll => Self::Roll,
            C::Rise { rise } => Self::Rise(axis(rise)?),
            C::SelectTarget { target } => Self::SelectTarget(core_entity(target)),
            C::Swing { facing, aim } => Self::Swing {
                facing,
                aim: aim.map(mmorpg_core::trace::clamp_aim),
            },
            C::Fight { input, yaw, pitch } => Self::Fight {
                input: input.into(),
                aim: core::FightAim {
                    yaw,
                    pitch: pitch.clamp(-core::MAX_AIM_PITCH, core::MAX_AIM_PITCH),
                },
            },
            C::ReleaseSpirit => Self::ReleaseSpirit,
            C::ResetCharacter => Self::ResetCharacter,
            C::MoveItem {
                source,
                destination,
                quantity,
            } => Self::MoveItem {
                source,
                destination,
                quantity,
            },
            C::UseAbility {
                ability,
                target,
                facing,
            } => Self::UseAbility {
                ability,
                target: core_entity(target),
                facing,
            },
            C::ReleaseAbility { ability, retired } => Self::ReleaseAbility { ability, retired },
            C::DirectedStrike {
                ability,
                facing,
                aim,
            } => Self::DirectedStrike {
                ability,
                facing,
                aim: aim.into(),
            },
            C::Guard { lane } => Self::Guard {
                lane: lane.map(Into::into),
            },
            C::SetWeaponDrawn { drawn } => Self::SetWeaponDrawn(drawn),
            C::Training { control } => Self::Training(control.into()),
            C::CustomizeAppearance { look } => Self::CustomizeAppearance(
                mmorpg_protocol::decode_appearance_bytes(&look)
                    .map_err(|error| error.to_string())?,
            ),
            C::CancelCast => Self::CancelCast,
            C::ChooseClass { class_id, sex } => Self::ChooseClass {
                class: class_id,
                sex,
            },
            C::EquipItem { bag_slot } => Self::EquipItem { bag_slot },
            C::UnequipItem { equipment_slot } => Self::UnequipItem { equipment_slot },
            C::BuyItem {
                npc,
                offer,
                quantity,
            } => Self::BuyItem {
                npc: core::NpcId::new(npc),
                offer,
                quantity,
            },
            C::SellItem {
                npc,
                bag_slot,
                quantity,
            } => Self::SellItem {
                npc: core::NpcId::new(npc),
                bag_slot,
                quantity,
            },
            C::Chat { channel, text } => Self::Chat {
                channel: channel.into(),
                text: chat_text(&text)?,
            },
            C::Emote { emote } => Self::Emote(emote.into()),
            C::AcceptQuest { npc, quest } => Self::AcceptQuest {
                npc: core::NpcId::new(npc),
                quest,
            },
            C::CompleteQuest { npc, quest, choice } => Self::CompleteQuest {
                npc: core::NpcId::new(npc),
                quest,
                choice,
            },
            C::AbandonQuest { quest } => Self::AbandonQuest { quest },
            C::UseDoor { door, open } => Self::UseDoor {
                door: core::DoorId::new(door),
                open,
            },
            C::Sit { seat } => Self::Sit {
                seat: seat.map(core::SeatId::new),
            },
            C::UseWaystone { waystone } => Self::UseWaystone {
                waystone: core::WaystoneId::new(waystone)
                    .ok_or_else(|| format!("unknown waystone {waystone}"))?,
            },
            C::RaidAid { task } => Self::RaidAid { task },
            C::Gather { node } => Self::Gather { node },
            C::Inspect { spot } => Self::Inspect { spot },
            C::QuestAction { npc_id } => Self::QuestAction {
                npc: core::NpcId::new(npc_id),
            },
            C::Decide { npc_id, option } => Self::Decide {
                npc: core::NpcId::new(npc_id),
                option,
            },
            C::Operate { mechanism } => Self::Operate { mechanism },
            C::Lift { source } => Self::Lift {
                source: (source != 0).then(|| core::LoadSpotId::new(source)),
            },
            C::SetDown => Self::SetDown,
            C::Skin { creature_id } => Self::Skin {
                creature: core::CreatureId::new(creature_id),
            },
            C::RollDepthsDrop { run, drop, choice } => Self::RollDepthsDrop {
                run,
                drop,
                choice: match choice.as_str() {
                    "need" => core::RollChoice::Need,
                    "greed" => core::RollChoice::Greed,
                    "pass" => core::RollChoice::Pass,
                    other => return Err(format!("unknown roll choice {other}")),
                },
            },
            C::ClaimDepthsDrop { run, drop } => Self::ClaimDepthsDrop { run, drop },
            C::RaidPrepare { step } => Self::RaidPrepare {
                prep: match step {
                    0 => core::RaidPrep::Investigate,
                    1 => core::RaidPrep::Report,
                    _ => core::RaidPrep::Brace(step - 2),
                },
            },
            C::Repair { piece } => Self::Repair {
                // The wire carries the piece plus one, so the largest ID has no reference.
                piece: piece
                    .map(|piece| {
                        if piece == u32::MAX {
                            Err("piece IDs must be below 4 294 967 295".to_owned())
                        } else {
                            Ok(core::PieceId::new(piece))
                        }
                    })
                    .transpose()?,
            },
            C::CommandMinions { order } => Self::CommandMinions(match order {
                MinionOrder::Follow => core::MinionOrder::Follow,
                MinionOrder::Attack { target } => core::MinionOrder::Attack(target.into()),
                MinionOrder::Defend { point } => core::MinionOrder::Defend(point),
                MinionOrder::Retreat => core::MinionOrder::Retreat,
            }),
        })
    }
}

/// What a departed character's session receives in place of its projection once the source zone
/// retired it (#145): reconnect to `route` and claim the character there; the destination applies
/// only commands after `cutoverSequence`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(large_number_types_as_bigints)]
pub struct RedirectNotice {
    /// The source zone the character left and its tick.
    pub zone_id: u32,
    #[tsify(type = "bigint")]
    pub tick: u64,
    pub destination: u32,
    #[tsify(type = "bigint")]
    pub transfer_id: u64,
    pub cutover_sequence: u32,
    pub route: String,
}

/// The wire facts the browser presents (#541), from the core itself.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct WireCatalog {
    /// The random 24-bit wire protocol ID (ADR 0006).
    pub protocol_id: u32,
    /// A full breath: 30 s submerged.
    pub breath_max_ticks: u16,
    pub global_cooldown_ticks: u16,
    /// Ticks a broken guard recovers.
    pub guard_break_ticks: u16,
    /// Unit kinds in `EntityRef` order.
    pub entity_kinds: Vec<EntityKind>,
    /// Emotes in wire order.
    pub emotes: Vec<EmoteName>,
}

#[must_use]
pub fn wire_catalog() -> WireCatalog {
    WireCatalog {
        protocol_id: mmorpg_protocol::PROTOCOL_ID,
        breath_max_ticks: core::water::BREATH_MAX_TICKS,
        global_cooldown_ticks: core::GLOBAL_COOLDOWN_TICKS,
        guard_break_ticks: core::GUARD_BREAK_TICKS,
        entity_kinds: EntityKind::ALL.to_vec(),
        emotes: EmoteName::ALL.to_vec(),
    }
}

/// Decodes a player projection with the Rust decoder.
pub fn decode_snapshot(payload: &[u8]) -> Convert<ZoneSnapshot> {
    mmorpg_protocol::decode_snapshot(payload)
        .map(|snapshot| ZoneSnapshot::from(&snapshot))
        .map_err(|error| error.to_string())
}

/// Encodes a projection with the Rust encoder; tests use it to feed the browser real bytes.
pub fn encode_snapshot(snapshot: &ZoneSnapshot) -> Convert<Vec<u8>> {
    mmorpg_protocol::encode_snapshot(&core::ZoneSnapshot::try_from(snapshot)?)
        .map_err(|error| error.to_string())
}

pub fn encode_command(command: &WorldCommand) -> Convert<Vec<u8>> {
    Ok(mmorpg_protocol::encode_command(command.try_into()?))
}

pub fn encode_observed_command(command: &WorldCommand, observed: u64) -> Convert<Vec<u8>> {
    Ok(mmorpg_protocol::encode_observed_command(
        command.try_into()?,
        observed,
    ))
}

/// Whether encoded (plain, observed or acknowledged) command bytes are movement intent (Move
/// or Rise).
#[must_use]
pub fn is_movement_command(payload: &[u8]) -> bool {
    matches!(
        mmorpg_protocol::decode_command_envelope(payload).map(|envelope| envelope.command),
        Ok(core::ZoneCommand::Move { .. } | core::ZoneCommand::Rise(_))
    )
}

pub fn decode_redirect_notice(payload: &[u8]) -> Convert<RedirectNotice> {
    let notice =
        mmorpg_protocol::decode_redirect_notice(payload).map_err(|error| error.to_string())?;
    Ok(RedirectNotice {
        zone_id: notice.zone_id.get(),
        tick: notice.tick,
        destination: notice.destination.get(),
        transfer_id: notice.transfer_id.get(),
        cutover_sequence: notice.cutover_sequence,
        route: notice.route,
    })
}

fn js_error(message: impl AsRef<str>) -> JsError {
    JsError::new(message.as_ref())
}

#[wasm_bindgen(typescript_custom_section)]
const WIRE_TYPES: &str = r#"
/** A position or velocity in units: x, y (up), z. */
export type Vector3 = [number, number, number];
/** A movement axis: back/left, none or forward/right. */
export type Axis = -1 | 0 | 1;
"#;

/// Decodes a player projection with the Rust decoder, without sheets received earlier;
/// throws on any malformed payload.
#[wasm_bindgen(js_name = decodeSnapshot)]
pub fn decode_snapshot_js(payload: &[u8]) -> Result<Ts<ZoneSnapshot>, JsError> {
    Ok(decode_snapshot(payload).map_err(js_error)?.into_ts()?)
}

/// A projection a session's `ProjectionStore` ingested (#1009, #1084): the id the unit presenter
/// reads it by, the page's view, whose bag and quest sheets are left null when unchanged, and
/// its units as packed records ([`crate::page_frame`]).
#[derive(Clone, Debug, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null, large_number_types_as_bigints)]
pub struct IngestedProjection {
    pub id: u32,
    /// Whether `snapshot` carries the bag sheet (inventory, equipment, stats); otherwise the
    /// page keeps the copy it received last.
    pub bag: bool,
    /// Whether `snapshot` carries the quest sheet; otherwise the page keeps its last copy.
    pub quests: bool,
    pub snapshot: ProjectionPage,
    /// The projection's units in priority order (the viewer, its target, then nearest first),
    /// `page_frame::UNIT_WORDS` words each, copied out once.
    #[serde(with = "serde_wasm_bindgen::preserve")]
    #[tsify(type = "Int32Array")]
    pub units: JsValue,
}

impl From<crate::projections::Ingested> for IngestedProjection {
    fn from(ingested: crate::projections::Ingested) -> Self {
        Self {
            id: ingested.id,
            bag: ingested.bag,
            quests: ingested.quests,
            snapshot: ingested.view,
            units: JsValue::from(ingested.units),
        }
    }
}

/// `records`' units packed as one ingest packs them (#1084): the page's stand-in for units it
/// did not ingest, such as a test's.
#[wasm_bindgen(js_name = packUnits)]
pub fn pack_units_js(
    #[wasm_bindgen(unchecked_param_type = "readonly EntityState[]")] records: JsValue,
) -> Result<Vec<i32>, JsError> {
    let records: Vec<EntityState> = serde_wasm_bindgen::from_value(records)?;
    let units: Vec<core::EntitySnapshot> = records.iter().map(Into::into).collect();
    Ok(crate::page_frame::pack_units(&units))
}

/// The whole unit one packed record describes (#1084), for the page's rare read of a record.
#[wasm_bindgen(js_name = unitRecord)]
pub fn unit_record_js(record: &[i32]) -> Result<Ts<EntityState>, JsError> {
    Ok(crate::page_frame::unpack_unit(record)
        .map_err(|error| JsError::new(&error))?
        .into_ts()?)
}

/// Encodes a projection with the Rust encoder (tests feed the browser real bytes with it).
#[wasm_bindgen(js_name = encodeSnapshot)]
pub fn encode_snapshot_js(snapshot: Ts<ZoneSnapshot>) -> Result<Vec<u8>, JsError> {
    encode_snapshot(&snapshot.to_rust()?).map_err(js_error)
}

#[wasm_bindgen(js_name = encodeCommand)]
pub fn encode_command_js(command: Ts<WorldCommand>) -> Result<Vec<u8>, JsError> {
    encode_command(&command.to_rust()?).map_err(js_error)
}

/// `command` sent after observing the zone's completed tick `observed` (#415).
#[wasm_bindgen(js_name = encodeObservedCommand)]
pub fn encode_observed_command_js(
    command: Ts<WorldCommand>,
    #[wasm_bindgen(unchecked_param_type = "bigint")] observed: JsValue,
) -> Result<Vec<u8>, JsError> {
    // Through serde, so a negative or over-wide tick throws instead of wrapping.
    let observed: u64 = serde_wasm_bindgen::from_value(observed)?;
    encode_observed_command(&command.to_rust()?, observed).map_err(js_error)
}

#[wasm_bindgen(js_name = isMovementCommand)]
#[must_use]
pub fn is_movement_command_js(payload: &[u8]) -> bool {
    is_movement_command(payload)
}

/// Whether a session snapshot payload is a redirect notice rather than a player projection.
#[wasm_bindgen(js_name = isRedirectNotice)]
#[must_use]
pub fn is_redirect_notice_js(payload: &[u8]) -> bool {
    mmorpg_protocol::is_redirect_notice(payload)
}

#[wasm_bindgen(js_name = decodeRedirectNotice)]
pub fn decode_redirect_notice_js(payload: &[u8]) -> Result<Ts<RedirectNotice>, JsError> {
    Ok(decode_redirect_notice(payload)
        .map_err(js_error)?
        .into_ts()?)
}

#[wasm_bindgen(js_name = wireCatalog)]
pub fn wire_catalog_js() -> Result<Ts<WireCatalog>, JsError> {
    Ok(wire_catalog().into_ts()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        let path = core::golden::workspace_root()
            .join("fixtures/protocol")
            .join(name);
        mmorpg_protocol::fixture::bytes(&std::fs::read_to_string(path).expect("fixture"))
    }

    #[test]
    fn golden_projections_survive_the_browser_shape() {
        for name in [
            "player-snapshot.hex",
            "player-loot.hex",
            "presentation-observation.hex",
        ] {
            let bytes = fixture(name);
            let snapshot = decode_snapshot(&bytes).expect(name);
            assert_eq!(encode_snapshot(&snapshot).expect(name), bytes, "{name}");
        }
    }

    /// The browser reads the derived protocol ID from this crate (#1066) and refuses a peer of
    /// any other ID.
    #[test]
    fn the_browser_refuses_another_protocol_id() {
        assert_eq!(wire_catalog().protocol_id, mmorpg_protocol::PROTOCOL_ID);
        let bytes = fixture("player-snapshot.hex");
        for at in 0..3 {
            let mut other = bytes.clone();
            other[at] ^= 1;
            assert!(decode_snapshot(&other).is_err(), "ID byte {at}");
        }
        let jump = encode_command(&WorldCommand::Jump).unwrap();
        assert_eq!(
            u32::from(jump[0]),
            mmorpg_protocol::PROTOCOL_ID & 0xff,
            "commands lead with the ID's low byte"
        );
    }

    #[test]
    fn commands_validate_like_the_browser_did() {
        let encode = |command: WorldCommand| encode_command(&command);
        assert!(
            encode(WorldCommand::Move {
                forward: 2,
                strafe: 0,
                facing: 0
            })
            .is_err()
        );
        assert!(encode(WorldCommand::Rise { rise: -2 }).is_err());
        assert!(encode(WorldCommand::UseWaystone { waystone: 0 }).is_err());
        assert!(
            encode(WorldCommand::Repair {
                piece: Some(u32::MAX)
            })
            .is_err()
        );
        assert!(
            encode(WorldCommand::Chat {
                channel: ChatChannel::Say,
                text: " ".to_owned()
            })
            .is_err()
        );
        let movement = encode(WorldCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 16_384,
        })
        .expect("move");
        assert!(is_movement_command(&movement));
        assert!(!is_movement_command(
            &encode(WorldCommand::Jump).expect("jump")
        ));
    }
}
