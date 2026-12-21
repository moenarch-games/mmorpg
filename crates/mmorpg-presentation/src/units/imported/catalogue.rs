//! The catalogue: what an imported unit wears, carries and holds, and which resident or figure
//! it is.

use super::{BOW_STOWED_SOCKET, GreatWeapon};
use mmorpg_core::{Equipment, EquipmentSlot, ItemId, NamedWeapon, PlayerClass, WeaponFamily};
use strum::VariantArray;

/// What an imported humanoid carries in its sockets: the class weapons and props (#156, #244,
/// #302, asset-tooling #375 and #379) and the guards' sword.
#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::VariantArray)]
pub enum Loadout {
    /// The Warden's arming sword and heater shield (#156).
    SwordAndShield,
    /// The arming sword and the Redbrand round shield (#953, asset-tooling #774): the Redbrand
    /// Brute.
    SwordAndRedbrandShield,
    /// The Ranger's longbow and quiver on its back (#244).
    BowAndQuiver,
    /// The arming sword alone: the Greyhaven guards.
    Sword,
    /// One blackened dagger in the right hand: the field marauders.
    Dagger,
    /// A blackened dagger in each hand: the Rogue ([`ROGUE_LOADOUT`], #603).
    TwinDaggers,
    /// The Necromancer's bone staff.
    BoneStaff,
    /// The Arcanist's crystal staff in the right hand and tome in the left (asset-tooling #379).
    CrystalStaffAndTome,
    /// The Cleric's flanged mace (asset-tooling #379).
    FlangedMace,
    /// The Druid's gnarled staff.
    GnarledStaff,
    /// The Redbrand Crossbowmen's crossbow on [`CROSSBOW_SOCKET`], with a bolt (#607).
    Crossbow,
    /// The leaf-bladed spear in both hands (#914): a player whose weapon family is the spear.
    Spear,
    /// Garrick Redbrand's named cleaver in the right hand (#918): a player wielding it.
    GarricksCleaver,
    /// The smith's Hollowpine boar-spear in both hands (#917): a player wielding it.
    HollowpineSpear,
    /// The great weapons in both hands (#1073, asset-tooling #823): maul, great hammer, great
    /// axe and greatsword ([`GreatWeapon`]), held by a player whose projected great weapon is one.
    Maul,
    GreatHammer,
    GreatAxe,
    Greatsword,
    /// The flanged mace and the heater shield: a Warden striking with a mace (#1378).
    MaceAndShield,
    /// The Ranger's longbow and quiver on its back beside an arming sword, twin daggers or a
    /// spear in hand (#1378): a Ranger striking with that family keeps its bow for its shots.
    BowAndSword,
    BowAndDaggers,
    BowAndSpear,
}

impl Loadout {
    /// The weapons and props a class carries.
    #[must_use]
    pub const fn of_class(class: PlayerClass) -> Self {
        match class {
            PlayerClass::Warden => Self::SwordAndShield,
            PlayerClass::Ranger => Self::BowAndQuiver,
            PlayerClass::Arcanist => Self::CrystalStaffAndTome,
            PlayerClass::Rogue => ROGUE_LOADOUT,
            PlayerClass::Necromancer => Self::BoneStaff,
            PlayerClass::Cleric => Self::FlangedMace,
            PlayerClass::Druid => Self::GnarledStaff,
        }
    }

    /// The name both clients key their socket items by.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::SwordAndShield => "sword-and-shield",
            Self::SwordAndRedbrandShield => "sword-and-shield.redbrand",
            Self::BowAndQuiver => "bow-and-quiver",
            Self::Sword => "sword",
            Self::Dagger => "dagger",
            Self::TwinDaggers => "dagger.twin",
            Self::BoneStaff => "staff.bone",
            Self::CrystalStaffAndTome => "staff.crystal-and-tome",
            Self::FlangedMace => "mace.flanged",
            Self::GnarledStaff => "staff.gnarled",
            Self::Crossbow => "crossbow",
            Self::Spear => "spear",
            Self::GarricksCleaver => "sword.garricks-cleaver",
            Self::HollowpineSpear => "spear.hollowpine-hunter",
            Self::Maul => "warhammer.maul",
            Self::GreatHammer => "hammer.great",
            Self::GreatAxe => "axe.great",
            Self::Greatsword => "sword.great",
            Self::MaceAndShield => "mace-and-shield",
            Self::BowAndSword => "bow-and-quiver.sword",
            Self::BowAndDaggers => "bow-and-quiver.dagger.twin",
            Self::BowAndSpear => "bow-and-quiver.spear",
        }
    }

    /// The melee family whose weapon the loadout holds to strike with (#1378): the one whose
    /// clips and slash it shows. `None` for the crossbow, which no player strikes with.
    #[must_use]
    pub const fn family(self) -> Option<WeaponFamily> {
        Some(match self {
            Self::SwordAndShield
            | Self::SwordAndRedbrandShield
            | Self::Sword
            | Self::GarricksCleaver
            | Self::BowAndSword => WeaponFamily::Sword,
            Self::Dagger | Self::TwinDaggers | Self::BowAndDaggers => WeaponFamily::Dagger,
            Self::BoneStaff | Self::CrystalStaffAndTome | Self::GnarledStaff => WeaponFamily::Staff,
            Self::FlangedMace | Self::MaceAndShield => WeaponFamily::Mace,
            Self::Spear | Self::HollowpineSpear | Self::BowAndSpear => WeaponFamily::Spear,
            Self::BowAndQuiver => WeaponFamily::Bow,
            Self::Maul | Self::GreatHammer | Self::GreatAxe | Self::Greatsword => {
                WeaponFamily::TwoHanded
            }
            Self::Crossbow => return None,
        })
    }

    /// Whether the loadout carries the Ranger's bow on its back beside another weapon in hand
    /// (#1378): the bow comes to hand only through a shot, the other weapon stowing meanwhile.
    #[must_use]
    pub const fn bow_beside_weapon(self) -> bool {
        matches!(
            self,
            Self::BowAndSword | Self::BowAndDaggers | Self::BowAndSpear
        )
    }

    /// The loadout drawing `family`'s weapon in place of this class loadout's own (#1378), so
    /// the weapon drawn is the one the strike's clip and the zone's slash were measured with:
    /// the arming sword, the flanged mace (beside the Warden's shield), twin daggers (the dagger
    /// clips strike with either hand), the gnarled staff, the leaf spear; the Ranger keeps its
    /// bow and quiver on its back beside a sword, daggers or a spear.
    #[must_use]
    pub const fn drawing(self, family: WeaponFamily) -> Self {
        if let Some(own) = self.family()
            && own as u8 == family as u8
        {
            return self;
        }
        match (self, family) {
            (Self::BowAndQuiver, WeaponFamily::Sword) => Self::BowAndSword,
            (Self::BowAndQuiver, WeaponFamily::Dagger) => Self::BowAndDaggers,
            (Self::BowAndQuiver, WeaponFamily::Spear) => Self::BowAndSpear,
            (Self::SwordAndShield | Self::SwordAndRedbrandShield, WeaponFamily::Mace) => {
                Self::MaceAndShield
            }
            (_, WeaponFamily::Sword) => Self::Sword,
            (_, WeaponFamily::Mace) => Self::FlangedMace,
            (_, WeaponFamily::Dagger) => ROGUE_LOADOUT,
            (_, WeaponFamily::Staff) => Self::GnarledStaff,
            (_, WeaponFamily::Spear) => Self::Spear,
            (_, WeaponFamily::Bow) => Self::BowAndQuiver,
            (_, WeaponFamily::TwoHanded) => Self::Greatsword,
            (_, WeaponFamily::Unarmed) => self,
        }
    }

    /// What a player carries whose projected melee family is `weapon` (#914): its great weapon
    /// in both hands (#1073), a named weapon's own model (#918), otherwise the weapon of its
    /// family ([`Self::drawing`], #1378), the class's own when that is the family's. An empty
    /// main hand (the unarmed family) carries nothing, and an empty off hand (`off_hand` false)
    /// no shield (#1884).
    #[must_use]
    pub const fn holding(
        self,
        weapon: Option<WeaponFamily>,
        named: Option<NamedWeapon>,
        great: Option<mmorpg_core::GreatWeapon>,
        off_hand: bool,
    ) -> Option<Self> {
        use mmorpg_core::GreatWeapon as Great;
        let held = match (great, named, weapon) {
            (Some(Great::Maul), ..) => Self::Maul,
            (Some(Great::GreatHammer), ..) => Self::GreatHammer,
            (Some(Great::GreatAxe), ..) => Self::GreatAxe,
            (Some(Great::Greatsword), ..) => Self::Greatsword,
            (None, Some(NamedWeapon::GarricksCleaver), _) => Self::GarricksCleaver,
            (None, Some(NamedWeapon::HollowpineHunter), _) => Self::HollowpineSpear,
            (None, None, Some(WeaponFamily::Unarmed)) => return None,
            (None, None, Some(family)) => self.drawing(family),
            (None, None, None) => self,
        };
        Some(if off_hand {
            held
        } else {
            held.without_shield()
        })
    }

    /// The loadout without its shield (#1884): the weapon a shield-bearer holds with its off
    /// hand empty.
    #[must_use]
    pub const fn without_shield(self) -> Self {
        match self {
            Self::SwordAndShield | Self::SwordAndRedbrandShield => Self::Sword,
            Self::MaceAndShield => Self::FlangedMace,
            other => other,
        }
    }

    /// What each hand holds, by grip role (asset-tooling #285). The Ranger's bow rests on its
    /// back and comes to hand only through the bow clips, which curl their own fingers (#556),
    /// so its hands hold nothing here. The crossbow is held in both hands, the right on the
    /// stock's wrist and the left on the fore-stock (#607).
    #[must_use]
    pub const fn hands(self) -> Hands {
        let (left, right) = match self {
            Self::SwordAndShield | Self::SwordAndRedbrandShield | Self::MaceAndShield => {
                (Some(Held::Shield), Some(Held::Weapon))
            }
            Self::BowAndQuiver => (None, None),
            Self::Sword
            | Self::Dagger
            | Self::FlangedMace
            | Self::GarricksCleaver
            | Self::BowAndSword => (None, Some(Held::Weapon)),
            Self::TwinDaggers | Self::BowAndDaggers => (Some(Held::Weapon), Some(Held::Weapon)),
            Self::BowAndSpear => (Some(Held::Staff), Some(Held::Staff)),
            Self::BoneStaff | Self::GnarledStaff => (None, Some(Held::Staff)),
            Self::CrystalStaffAndTome => (Some(Held::Book), Some(Held::Staff)),
            Self::Crossbow => (Some(Held::Crossbow), Some(Held::Crossbow)),
            Self::Spear
            | Self::HollowpineSpear
            | Self::Maul
            | Self::GreatHammer
            | Self::GreatAxe
            | Self::Greatsword => (Some(Held::Staff), Some(Held::Staff)),
        };
        Hands { left, right }
    }

    /// Whether the loadout fights with daggers and so plays the dagger clips (#603).
    #[must_use]
    pub const fn daggers(self) -> bool {
        matches!(self, Self::Dagger | Self::TwinDaggers | Self::BowAndDaggers)
    }

    /// Whether the loadout holds a dagger in each hand, whose strikes alternate (#603).
    #[must_use]
    pub const fn twin_daggers(self) -> bool {
        matches!(self, Self::TwinDaggers | Self::BowAndDaggers)
    }

    /// The great weapon the loadout carries in both hands, if any (#1073).
    #[must_use]
    pub const fn great_weapon(self) -> Option<GreatWeapon> {
        match self {
            Self::Maul => Some(GreatWeapon::Maul),
            Self::GreatHammer => Some(GreatWeapon::GreatHammer),
            Self::GreatAxe => Some(GreatWeapon::GreatAxe),
            Self::Greatsword => Some(GreatWeapon::Greatsword),
            _ => None,
        }
    }

    /// The bundle items the loadout wears and the sockets they ride (#1012), as both clients
    /// attach them: the one place a loadout's asset/socket pairs are authored. The stowed bow
    /// rests on the back; the crossbow carries the arrow that stands in for its bolt (#607).
    #[must_use]
    pub const fn attachments(self) -> &'static [Attachment] {
        const SWORD: &str = "equipment.sword.arming";
        const DAGGER: &str = "equipment.dagger.blackened";
        match self {
            Self::SwordAndShield => &[
                Attachment {
                    item: SWORD,
                    socket: "hand_r.weapon",
                },
                Attachment {
                    item: "equipment.shield.heater",
                    socket: "hand_l.shield",
                },
            ],
            // The Redbrand Brute's round plank shield (#953, asset-tooling #774).
            Self::SwordAndRedbrandShield => &[
                Attachment {
                    item: SWORD,
                    socket: "hand_r.weapon",
                },
                Attachment {
                    item: "equipment.shield.redbrand",
                    socket: "hand_l.shield",
                },
            ],
            Self::BowAndQuiver => &[
                Attachment {
                    item: "equipment.bow.long",
                    socket: "back.bow.stowed",
                },
                Attachment {
                    item: "equipment.quiver.back",
                    socket: "back.quiver",
                },
            ],
            Self::Sword => &[Attachment {
                item: SWORD,
                socket: "hand_r.weapon",
            }],
            Self::Dagger => &[Attachment {
                item: DAGGER,
                socket: "hand_r.weapon",
            }],
            Self::TwinDaggers => &[
                Attachment {
                    item: DAGGER,
                    socket: "hand_r.weapon",
                },
                Attachment {
                    item: DAGGER,
                    socket: "hand_l.weapon",
                },
            ],
            Self::BoneStaff => &[Attachment {
                item: "equipment.staff.bone",
                socket: "hand_r.staff",
            }],
            // The tome is held like a shield (asset-tooling #379): spine along the forearm.
            Self::CrystalStaffAndTome => &[
                Attachment {
                    item: "equipment.staff.crystal",
                    socket: "hand_r.staff",
                },
                Attachment {
                    item: "equipment.book.tome",
                    socket: "hand_l.shield",
                },
            ],
            Self::FlangedMace => &[Attachment {
                item: "equipment.mace.flanged",
                socket: "hand_r.weapon",
            }],
            Self::GnarledStaff => &[Attachment {
                item: "equipment.staff.gnarled",
                socket: "hand_r.staff",
            }],
            // A player of the spear family (#914).
            Self::Spear => &[Attachment {
                item: "equipment.spear.leaf",
                socket: "hand_r.staff",
            }],
            // Garrick Redbrand's named cleaver (#918, asset-tooling #761).
            Self::GarricksCleaver => &[Attachment {
                item: "equipment.sword.garricks-cleaver",
                socket: "hand_r.weapon",
            }],
            // The smith's Hollowpine boar-spear (#917).
            Self::HollowpineSpear => &[Attachment {
                item: "equipment.spear.hollowpine-hunter",
                socket: "hand_r.staff",
            }],
            // A great weapon rides the right hand's weapon socket, as its run clips carry it
            // (asset-tooling #823); the clip brings the left hand to the haft.
            Self::Maul => &[Attachment {
                item: "equipment.warhammer.maul",
                socket: "hand_r.weapon",
            }],
            Self::GreatHammer => &[Attachment {
                item: "equipment.hammer.great",
                socket: "hand_r.weapon",
            }],
            Self::GreatAxe => &[Attachment {
                item: "equipment.axe.great",
                socket: "hand_r.weapon",
            }],
            Self::Greatsword => &[Attachment {
                item: "equipment.sword.great",
                socket: "hand_r.weapon",
            }],
            // The Warden's shield beside a mace (#1378).
            Self::MaceAndShield => &[
                Attachment {
                    item: "equipment.mace.flanged",
                    socket: "hand_r.weapon",
                },
                Attachment {
                    item: "equipment.shield.heater",
                    socket: "hand_l.shield",
                },
            ],
            // The Ranger's bow and quiver beside another weapon (#1378).
            Self::BowAndSword => &[
                Attachment {
                    item: "equipment.bow.long",
                    socket: BOW_STOWED_SOCKET,
                },
                Attachment {
                    item: "equipment.quiver.back",
                    socket: "back.quiver",
                },
                Attachment {
                    item: SWORD,
                    socket: "hand_r.weapon",
                },
            ],
            Self::BowAndDaggers => &[
                Attachment {
                    item: "equipment.bow.long",
                    socket: BOW_STOWED_SOCKET,
                },
                Attachment {
                    item: "equipment.quiver.back",
                    socket: "back.quiver",
                },
                Attachment {
                    item: DAGGER,
                    socket: "hand_r.weapon",
                },
                Attachment {
                    item: DAGGER,
                    socket: "hand_l.weapon",
                },
            ],
            Self::BowAndSpear => &[
                Attachment {
                    item: "equipment.bow.long",
                    socket: BOW_STOWED_SOCKET,
                },
                Attachment {
                    item: "equipment.quiver.back",
                    socket: "back.quiver",
                },
                Attachment {
                    item: "equipment.spear.leaf",
                    socket: "hand_r.staff",
                },
            ],
            // The crossbow and the arrow standing in for its bolt (#607).
            Self::Crossbow => &[
                Attachment {
                    item: CROSSBOW_ITEM,
                    socket: CROSSBOW_SOCKET,
                },
                Attachment {
                    item: BOLT_ITEM,
                    socket: BOLT_HAND_SOCKET,
                },
            ],
        }
    }
}

/// One bundle item a [`Loadout`] wears (#1012): its `humanoid-equipment` entry key and the
/// figure's `humanoid-sockets` socket it rides.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attachment {
    /// The `humanoid-equipment` entry key, e.g. `equipment.sword.arming`.
    pub item: &'static str,
    /// The socket, e.g. `hand_r.weapon`.
    pub socket: &'static str,
}

/// The item standing in for the crossbow's bolt on [`BOLT_HAND_SOCKET`] (#607), scaled by
/// [`BOLT_SCALE`].
pub const BOLT_ITEM: &str = "equipment.arrow";

/// The Rogue's weapons (#603): a dagger in each hand, as asset-tooling #418 authored the
/// Rogue's clips. Dual-wielding awaits the owner's confirmation (question on #603); set this to
/// [`Loadout::Dagger`] for a single-dagger Rogue, whose auto-attack then only stabs.
pub const ROGUE_LOADOUT: Loadout = Loadout::TwinDaggers;

/// Where a great weapon rides while sheathed (#1073): across the back, as `TwoHand_Draw` and
/// `TwoHand_Sheathe` author its `stowSocket`.
pub const GREAT_WEAPON_STOW_SOCKET: &str = "back.stowed";

/// Where `item`, held on the `hand` socket, rides while its holder's weapon is sheathed (#802):
/// a great weapon across the back (#1073), another hand weapon at that side's hip, a shield,
/// staff or crossbow on the back; `None` keeps it where it is. Both clients stow by it.
#[must_use]
pub fn stow_socket(item: &str, hand: &str) -> Option<&'static str> {
    if GreatWeapon::VARIANTS
        .iter()
        .any(|great| great.item() == item)
    {
        return Some(GREAT_WEAPON_STOW_SOCKET);
    }
    match hand {
        "hand_r.weapon" => Some("hip_r.stowed"),
        "hand_l.weapon" => Some("hip_l.stowed"),
        "hand_l.shield" | "hand_r.staff" | CROSSBOW_SOCKET => Some("back.stowed"),
        _ => None,
    }
}

/// Where a sheathed dagger rides (asset-tooling #418), left hand then right: through a throw
/// the right one, through a bandage both ([`Carry`]).
pub const DAGGER_SHEATH_SOCKETS: [&str; 2] = ["hip_l.stowed", "hip_r.stowed"];
/// The socket a drawn throwable rides in (asset-tooling #418).
pub const THROWABLE_SOCKET: &str = "hand_r.weapon";
/// The socket a throw's item waits on until the clip's draw (asset-tooling #418): the right
/// hand's grip frame at `drawSeconds`, so the hand takes it where it hangs.
pub const THROWABLE_BELT_SOCKET: &str = "belt.throwable";

/// A thrown weapon in the right hand (#603), drawn from the belt for a throw.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Throwable {
    /// The Throwing Knife.
    Knife,
    /// The Venom Flask.
    Flask,
    /// The Blasting Bomb.
    Bomb,
}

impl Throwable {
    /// The name both clients key the throwable by.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Knife => "knife",
            Self::Flask => "flask",
            Self::Bomb => "bomb",
        }
    }

    /// The right hand's grip pose round it (asset-tooling #418).
    #[must_use]
    pub const fn grip(self) -> &'static str {
        match self {
            Self::Knife => "Grip_Knife_Pinch_R",
            Self::Flask | Self::Bomb => "Grip_Flask_R",
        }
    }

    /// Its bundle item (asset-tooling #467), whose origin is its grip frame.
    #[must_use]
    pub const fn item(self) -> &'static str {
        match self {
            Self::Knife => "equipment.throwing-knife",
            Self::Flask => "equipment.venom-flask",
            Self::Bomb => "equipment.blasting-bomb",
        }
    }

    /// Every throwable.
    pub const ALL: [Self; 3] = [Self::Knife, Self::Flask, Self::Bomb];
}

/// Where a dagger holder's daggers ride and what its right hand throws this frame (#603): a
/// throw shows its item on the belt until the draw, sheathes the right dagger from its draw to
/// the clip's end and holds the item from the draw to the release; a bandage sheathes both.
/// Everything else keeps the daggers in hand.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Carry {
    /// Explicit player weapon mode; `None` preserves non-player clip-authored carry (#802).
    pub weapon_drawn: Option<bool>,
    /// Each hand's dagger sheathed on [`DAGGER_SHEATH_SOCKETS`], left then right.
    pub sheathed: [bool; 2],
    /// The throwable in [`THROWABLE_SOCKET`].
    pub throwable: Option<Throwable>,
    /// A throw's item on [`THROWABLE_BELT_SOCKET`] before the clip's draw (#611).
    pub belted: Option<Throwable>,
    /// Where a crossbowman's crossbow and bolt ride (#607); `None` for anyone else.
    pub crossbow: Option<CrossbowCarry>,
    /// A resident's chore item on its socket (#904), while its chore clips (or the ordinary
    /// idle and walk) play; `None` keeps the hands empty.
    pub chore: Option<crate::units::chores::Chore>,
}

/// The crossbowman's crossbow (#607).
pub const CROSSBOW_ITEM: &str = "equipment.crossbow";
/// Where the crossbow rides: the right hand's [`CROSSBOW_SOCKET`] (#607).
pub const CROSSBOW_SOCKET: &str = "hand_r.crossbow";
/// The joint the crossbow rides through the reload's `leftHandSeconds`, kept where it was in the
/// world when the hand-off began (asset-tooling #419).
pub const CROSSBOW_LEFT_JOINT: &str = "hand_l";
/// The socket the bolt rides from the reload's `boltDrawnSeconds` to its `reloadedSeconds`.
pub const BOLT_HAND_SOCKET: &str = "hand_r.arrow";
/// The bundle has no bolt item: the arrow (`equipment.arrow`, 0.76 m from its nock at the origin
/// along +Z) scaled by this stands in for one (#607) …
pub const BOLT_SCALE: f32 = 0.46;
/// … and lies in the groove at this rigid transform in the crossbow's grip frame (translation
/// in metres, rotation `[x, y, z, w]`): where the reload's right hand lays it down at
/// `reloadedSeconds` on the male figure, lifted 1.5 cm out of the stock onto it (the native
/// client's `a_reload_hands_the_crossbow_off_where_it_was_and_lays_the_bolt_in_the_groove`
/// checks it).
pub const BOLT_GROOVE: ([f32; 3], [f32; 4]) = ([0.006, 0.028, 0.054], [0., 0.0118, 0.0275, 0.9996]);
/// The left hand's grip on the crank while the reload winds it (`crankSeconds`).
pub const CRANK_GRIP: &str = "Grip_Crank_L";

/// A crossbowman's crossbow this frame (#607): through the reload's `leftHandSeconds` it rides
/// the left hand, the right drawing the next bolt.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CrossbowCarry {
    /// The crossbow rides [`CROSSBOW_LEFT_JOINT`] instead of [`CROSSBOW_SOCKET`].
    pub left_hand: bool,
    /// The left hand winds the crank ([`CRANK_GRIP`]).
    pub crank: bool,
    /// Where the bolt is; `None` between the shot and the draw of the next.
    pub bolt: Option<Bolt>,
}

/// Where a crossbowman's bolt is (#607).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Bolt {
    /// In the right hand's [`BOLT_HAND_SOCKET`], drawn from over the shoulder.
    Hand,
    /// Laid in the crossbow's groove ([`BOLT_GROOVE`]), loaded.
    Groove,
}

impl Bolt {
    /// The name both clients key it by.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hand => "hand",
            Self::Groove => "groove",
        }
    }
}

/// A hand, for its finger joints and grip pose (asset-tooling #285).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hand {
    Left,
    Right,
}

impl Hand {
    pub const BOTH: [Self; 2] = [Self::Left, Self::Right];

    pub(super) const fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }

    /// The hand whose finger or thumb `joint` is (`thumb_01_l` … `pinky_04_leaf_r`).
    #[must_use]
    pub fn of_finger(joint: &str) -> Option<Self> {
        const FINGERS: [&str; 5] = ["thumb_", "index_", "middle_", "ring_", "pinky_"];
        if !FINGERS.iter().any(|finger| joint.starts_with(finger)) {
            return None;
        }
        if joint.ends_with("_l") {
            Some(Self::Left)
        } else if joint.ends_with("_r") {
            Some(Self::Right)
        } else {
            None
        }
    }
}

/// The grip role of an item in hand: which `Grip_*` pose closes the fingers round it
/// (asset-tooling #285, `grip.role`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Held {
    /// A one-hand weapon's grip: sword, dagger or mace.
    Weapon,
    /// The heater shield's hand handle.
    Shield,
    /// The tome, resting on the back of a relaxed hand.
    Book,
    /// A staff's shaft.
    Staff,
    /// The crossbow's stock: the wrist in the right hand, the fore-stock in the left (#607).
    Crossbow,
}

impl Held {
    /// The bundle's grip pose for this item in `hand`.
    #[must_use]
    pub const fn grip(self, hand: Hand) -> &'static str {
        match (self, hand) {
            (Self::Weapon, Hand::Left) => "Grip_Weapon_L",
            (Self::Weapon, Hand::Right) => "Grip_Weapon_R",
            (Self::Shield, Hand::Left) => "Grip_Shield_L",
            (Self::Shield, Hand::Right) => "Grip_Shield_R",
            (Self::Book, Hand::Left) => "Grip_Book_L",
            (Self::Book, Hand::Right) => "Grip_Book_R",
            (Self::Staff, Hand::Left) => "Grip_Staff_L",
            (Self::Staff, Hand::Right) => "Grip_Staff_R",
            (Self::Crossbow, Hand::Left) => "Grip_Crossbow_L",
            (Self::Crossbow, Hand::Right) => "Grip_Crossbow_R",
        }
    }
}

/// What a unit holds in each hand.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Hands {
    pub left: Option<Held>,
    pub right: Option<Held>,
}

impl Hands {
    #[must_use]
    pub const fn get(self, hand: Hand) -> Option<Held> {
        match hand {
            Hand::Left => self.left,
            Hand::Right => self.right,
        }
    }
}

/// The armour slots an equipped drop covers, and the `humanoid-sockets` armour sockets whose
/// class outfit pieces it replaces. Hands, forearms and the belt belong to no slot and stay.
pub const ARMOR_SOCKETS: [(EquipmentSlot, &[&str]); 4] = [
    (EquipmentSlot::Head, &["head.armor"]),
    (
        EquipmentSlot::Chest,
        &[
            "spine_03.armor",
            "clavicle_l.armor",
            "clavicle_r.armor",
            "upperarm_l.armor",
            "upperarm_r.armor",
        ],
    ),
    (
        EquipmentSlot::Legs,
        &[
            "thigh_l.armor",
            "thigh_r.armor",
            "calf_l.armor",
            "calf_r.armor",
        ],
    ),
    (EquipmentSlot::Feet, &["foot_l.armor", "foot_r.armor"]),
];

/// The bundle outfit whose armour pieces draw an equipped drop. Catalog items carry no art of
/// their own, so every drop wears the knight's plate on the sockets its slot covers.
pub const DROP_ARMOR_OUTFIT: &str = "outfit.knight";

/// A player's class starter outfit (asset-tooling #379): the Ranger bundle's `class.<id>`
/// preset, its `classTrim` in the class colour, and the armour slots an equipped drop covers.
/// Drops replace the outfit's pieces on their sockets; the trimmed tabard, sash or robe stays,
/// so the class still reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Outfit {
    pub class: PlayerClass,
    /// The item equipped in each of [`ARMOR_SOCKETS`]' slots. Only the viewer's equipment is
    /// projected, so everyone else wears the starter outfit whole.
    pub items: [Option<ItemId>; 4],
}

impl Outfit {
    /// The class's starter outfit, `equipment` (the viewer's) covering its slots.
    #[must_use]
    pub fn new(class: PlayerClass, equipment: Option<&Equipment>) -> Self {
        Self {
            class,
            items: ARMOR_SOCKETS
                .map(|(slot, _)| equipment.and_then(|equipment| equipment.item(slot))),
        }
    }

    /// The equipped armour drops, head to feet.
    pub fn drops(self) -> impl Iterator<Item = ItemId> {
        self.items.into_iter().flatten()
    }

    /// The bundle's `humanoid-appearance.presets` id.
    #[must_use]
    pub const fn preset(self) -> &'static str {
        match self.class {
            PlayerClass::Warden => "class.warden",
            PlayerClass::Ranger => "class.ranger",
            PlayerClass::Arcanist => "class.arcanist",
            PlayerClass::Necromancer => "class.necromancer",
            PlayerClass::Rogue => "class.rogue",
            PlayerClass::Cleric => "class.cleric",
            PlayerClass::Druid => "class.druid",
        }
    }

    /// The armour sockets whose outfit pieces the equipped drops replace.
    #[must_use]
    pub fn replaced(self) -> Vec<&'static str> {
        ARMOR_SOCKETS
            .iter()
            .zip(self.items)
            .filter(|(_, item)| item.is_some())
            .flat_map(|((_, sockets), _)| sockets.iter().copied())
            .collect()
    }

    /// The class accent on outfit trim in linear colour space.
    #[must_use]
    pub fn trim(self) -> [f32; 3] {
        let hex = match self.class {
            PlayerClass::Warden => 0x6e8f84,
            PlayerClass::Ranger => 0x788868,
            PlayerClass::Arcanist => 0x8580a0,
            PlayerClass::Necromancer => 0x4b3e5e,
            PlayerClass::Rogue => 0x4f4038,
            PlayerClass::Cleric => 0xd9b44a,
            PlayerClass::Druid => 0x6f5a3a,
        };
        let linear = |byte: u32| {
            let c = (byte & 0xff) as f32 / 255.;
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        [linear(hex >> 16), linear(hex >> 8), linear(hex)]
    }
}

/// The Ranger figure a character is drawn on. Each is its own asset-tooling bundle with its own
/// skeleton, clips, sockets and `humanoid-appearance`: the male carries the players, the class
/// outfits and the male residents and enemies; the female (asset-tooling #378) carries only her
/// own presets, with no headwear, beards, head skins or variety options.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum Figure {
    Male,
    Female,
}

impl Figure {
    /// The bundle's character key, also its acquisition directory under `characters/`.
    #[must_use]
    pub const fn character(self) -> &'static str {
        match self {
            Self::Male => "humanoid.ranger.male",
            Self::Female => "humanoid.ranger.female",
        }
    }

    /// The figure whose character key is `character`.
    #[must_use]
    pub fn of_character(character: &str) -> Option<Self> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|figure| figure.character() == character)
    }

    /// The generic body in underwear on the one humanoid rig (#1332, asset-tooling #846): its
    /// character key and acquisition directory, which the garment library's meshes fit.
    #[must_use]
    pub const fn body(self) -> &'static str {
        match self {
            Self::Male => "humanoid.body.male",
            Self::Female => "humanoid.body.female",
        }
    }

    /// The figure whose body key is `body`.
    #[must_use]
    pub fn of_body(body: &str) -> Option<Self> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|figure| figure.body() == body)
    }
}

/// A character drawn on a Ranger figure in a `humanoid-appearance` preset: a named Greyhaven
/// resident in the bundle's own preset (#418, #493), or a humanoid enemy in a game-authored
/// preset over the male bundle's outfits (#39; [`crate::units::presets::enemy_presets`]).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, strum::VariantArray)]
pub enum Resident {
    Villager,
    VillagerWoman,
    Marshal,
    Guard,
    Innkeeper,
    Farmer,
    Healer,
    /// Tanner Hilda Brook (#493), on the female figure.
    Tanner,
    /// The Millbrook field marauders: ragged farmhands turned raiders.
    Marauder,
    /// The Redbrand rank and file in the band's red.
    RedbrandBandit,
    /// The Greyfang outriders (#286), with crossbows (#607).
    RedbrandCrossbowman,
    /// The Greyfang cavern's shield-bearers (#160): plate, helm, sword and shield.
    RedbrandBrute,
    /// Captain Ulric Thorn (#404), a recoloured Garrick: the depths' veteran in dark plate.
    Thorn,
    /// The Redbrand Deserter (#1388), a rare: an enforcer gone to the woods, his red faded.
    Deserter,
    /// Garrick Redbrand (#276), the band's bareheaded leader in plate.
    Garrick,
}

impl Resident {
    /// The resident an NPC of this canonical name is, if it has a preset.
    #[must_use]
    pub fn of_name(name: &str) -> Option<Self> {
        match name {
            "Marshal Elden Greywatch" => Some(Self::Marshal),
            "Greyhaven Guard"
            | "Sergeant Ada Greywatch"
            | "Wounded Road Guard"
            | "Watchman Garth"
            | "Watchman Pell"
            | "Guardsman Tam Hollis"
            | "Watchman Dunstan"
            // The Downs road's lookout (#1019).
            | "Lookout Brenna"
            // Fenford's watchman at the ford (#1019).
            | "Watchman Corwin" => Some(Self::Guard),
            "Innkeeper Bram Tolliver" => Some(Self::Innkeeper),
            "Farmer Osric Mill" => Some(Self::Farmer),
            "Brother Aldous" => Some(Self::Healer),
            "Tanner Hilda Brook" => Some(Self::Tanner),
            "Weaver Lysa Reed" | "Mara Wells" | "Baker Anwen" | "Herbalist Nessa"
            | "Fisher Ada" | "Washer Elin"
            // The region's people (#819).
            | "Alewife Gwen Barrow" | "Old Maud" | "Pip" | "Netter Ilsa" | "Trapper Sela"
            | "Goodwife Ena" | "Shepherd Lise" | "Miller Hanne" | "Trader Maren"
            // Millbrook's farmfolk (#1019).
            | "Marta Mill" | "Farmhand Edda"
            // The Tollys and the granary hands (#1019).
            | "Wenna Tolly" | "Granary Hand Oda"
            // Ilsa's sister on the Marsh Lake's island (#1019).
            | "Reedcutter Nell"
            // Westmere Lodge's netmender (#1019).
            | "Netmender Gerda" => {
                Some(Self::VillagerWoman)
            }
            "Carpenter Owen Alder"
            | "Davin Moss"
            | "Miller Tomas"
            | "Peddler Rowan"
            | "Porter Ben"
            | "Apprentice Finn"
            | "Shepherd Corin"
            | "Farmer Tobin Hale"
            | "Innkeeper Hob Ferris"
            | "Miller Wynne"
            | "Ferryman Osk"
            | "Fisher Brann"
            | "Huntsman Edric Vale"
            | "Ploughman Garr"
            | "Old Bertil"
            | "Farmhand Jory"
            | "Smith Wulfric Hale"
            | "Courier Wat Ferrow"
            | "Farmhand Cole"
            | "Hal Tolly"
            | "Bram Tolly"
            | "Granary Hand Piet"
            | "Granary Hand Wilm"
            // Barrowdown's grave robber (#1019).
            | "Cobb the Digger"
            // Fenford's boatman above the ford and the carter on its south bank (#1019).
            | "Boatman Teague"
            | "Carter Aldo"
            // Westmere's lost angler, the drifter at the lodge's fire and the lodge hand (#1019).
            | "Angler Dunn"
            | "Drifter Ivo"
            | "Lodge Hand Orm" => Some(Self::Villager),
            _ => None,
        }
    }

    /// The humanoid enemy a creature template of this name is, if it has a preset.
    #[must_use]
    pub fn of_creature(name: &str) -> Option<Self> {
        match name {
            // Barrowdown's grave robber (#1019) wears the marauder's kit.
            "Courtyard Sparring Partner" | "Field Marauder" | "Grave Robber" => {
                Some(Self::Marauder)
            }
            // The Downs supply patrol's packbearer (#1019) wears the bandit's kit too.
            "Redbrand Horn Scout"
            | "Roadside Raider"
            | "Redbrand Bandit"
            | "Redbrand Courier"
            | "Redbrand Packbearer" => Some(Self::RedbrandBandit),
            "Redbrand Crossbowman" => Some(Self::RedbrandCrossbowman),
            "Redbrand Brute" => Some(Self::RedbrandBrute),
            "Garrick Redbrand" => Some(Self::Garrick),
            "Captain Ulric Thorn" => Some(Self::Thorn),
            "Redbrand Deserter" => Some(Self::Deserter),
            _ => None,
        }
    }

    /// The `humanoid-appearance.presets` id: the bundle's for a resident, the game's for an
    /// enemy.
    #[must_use]
    pub const fn preset(self) -> &'static str {
        match self {
            Self::Marshal => "resident.marshal",
            Self::Guard => "resident.guard",
            Self::Innkeeper => "resident.innkeeper",
            Self::Farmer | Self::Villager => "resident.farmer",
            Self::Healer => "resident.healer",
            Self::Tanner | Self::VillagerWoman => "resident.tanner",
            Self::Marauder => "enemy.marauder",
            Self::RedbrandBandit => "enemy.redbrand.bandit",
            Self::RedbrandCrossbowman => "enemy.redbrand.crossbowman",
            Self::RedbrandBrute => "enemy.redbrand.brute",
            Self::Garrick => "enemy.redbrand.garrick",
            Self::Thorn => "enemy.redbrand.thorn",
            Self::Deserter => "enemy.redbrand.deserter",
        }
    }

    /// The resident's own name in the garment library's outfits (#1646): its preset id, but
    /// the villagers, who share the farmer's and the tanner's presets, have their own.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Villager => "resident.villager",
            Self::VillagerWoman => "resident.villager.woman",
            _ => self.preset(),
        }
    }

    /// The resident whose [`Self::key`] is `key`.
    #[must_use]
    pub fn of_key(key: &str) -> Option<Self> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|resident| resident.key() == key)
    }

    /// Whether the units sharing this preset each wear their own fixed variation of it
    /// (asset-tooling #380): the guards and the rank-and-file enemies are different men in the
    /// same gear, while the named residents and Garrick keep their authored looks.
    #[must_use]
    pub const fn varied(self) -> bool {
        matches!(
            self,
            Self::Guard
                | Self::Villager
                | Self::VillagerWoman
                | Self::Marauder
                | Self::RedbrandBandit
                | Self::RedbrandCrossbowman
                | Self::RedbrandBrute
        )
    }

    /// What the character carries: the guards, bandits and Garrick a sword, the brute a sword
    /// and shield, a crossbowman a crossbow (#607), a marauder a dagger.
    #[must_use]
    pub const fn loadout(self) -> Option<Loadout> {
        match self {
            Self::Guard | Self::RedbrandBandit | Self::Garrick | Self::Thorn | Self::Deserter => {
                Some(Loadout::Sword)
            }
            Self::Marauder => Some(Loadout::Dagger),
            Self::RedbrandCrossbowman => Some(Loadout::Crossbow),
            Self::RedbrandBrute => Some(Loadout::SwordAndRedbrandShield),
            Self::Marshal
            | Self::Innkeeper
            | Self::Farmer
            | Self::Healer
            | Self::Tanner
            | Self::Villager
            | Self::VillagerWoman => None,
        }
    }

    /// The figure the character is drawn on: Hilda on the female, everyone else on the male.
    #[must_use]
    pub const fn figure(self) -> Figure {
        match self {
            Self::Tanner | Self::VillagerWoman => Figure::Female,
            _ => Figure::Male,
        }
    }

    /// The class whose authored strike the character plays ([`super::Kind::strike`]): a crossbowman
    /// shoots like a Ranger, with the crossbow clips where the bundle has them (#607) and the
    /// bow release otherwise; everyone else swings.
    #[must_use]
    pub const fn strike_class(self) -> Option<PlayerClass> {
        match self {
            Self::RedbrandCrossbowman => Some(PlayerClass::Ranger),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_greyhaven::greyhaven_vale;
    use strum::VariantArray;

    /// A projected great weapon (#1073) picks its own loadout, which carries that weapon in both
    /// hands and stows it across the back; other weapons keep their hand sockets' stow.
    #[test]
    fn a_projected_great_weapon_is_held_in_both_hands_and_stowed_on_the_back() {
        use mmorpg_core::GreatWeapon as Core;
        let warden = Loadout::of_class(PlayerClass::Warden);
        for (&core, great) in Core::VARIANTS.iter().zip(GreatWeapon::VARIANTS) {
            let held = warden
                .holding(Some(WeaponFamily::TwoHanded), None, Some(core), false)
                .unwrap();
            assert_eq!(held.great_weapon(), Some(*great), "{core:?}");
            assert_eq!(held.attachments()[0].item, great.item());
            assert_eq!(held.hands().left, held.hands().right);
            assert_eq!(
                stow_socket(great.item(), held.attachments()[0].socket),
                Some(GREAT_WEAPON_STOW_SOCKET)
            );
        }
        assert_eq!(
            warden.holding(Some(WeaponFamily::Sword), None, None, true),
            Some(warden)
        );
        assert_eq!(
            stow_socket("equipment.sword.arming", "hand_r.weapon"),
            Some("hip_r.stowed")
        );
        assert_eq!(
            stow_socket("equipment.shield.heater", "hand_l.shield"),
            Some("back.stowed")
        );
    }

    /// An empty main hand carries nothing whatever the class, and an empty off hand no shield
    /// (#1884).
    #[test]
    fn an_empty_hand_draws_empty() {
        for &class in PlayerClass::VARIANTS {
            for off_hand in [false, true] {
                assert_eq!(
                    Loadout::of_class(class).holding(
                        Some(WeaponFamily::Unarmed),
                        None,
                        None,
                        off_hand
                    ),
                    None,
                    "{class:?}"
                );
            }
        }
        let warden = Loadout::of_class(PlayerClass::Warden);
        let held = |family, off_hand| warden.holding(Some(family), None, None, off_hand);
        assert_eq!(held(WeaponFamily::Sword, false), Some(Loadout::Sword));
        assert_eq!(held(WeaponFamily::Mace, false), Some(Loadout::FlangedMace));
        assert_eq!(held(WeaponFamily::Mace, true), Some(Loadout::MaceAndShield));
    }

    /// A player draws the weapon of the family it strikes with (#1378): its class's own when that
    /// is the family's, otherwise the family's, keeping the Warden's shield and the Ranger's bow.
    #[test]
    fn a_player_draws_the_weapon_of_the_family_it_strikes_with() {
        use crate::units::imported::{BOW_HAND_SOCKET, Carry, Place, placements};
        use WeaponFamily::{Bow, Dagger, Mace, Spear, Staff, Sword};
        let held = |class, family| {
            Loadout::of_class(class)
                .holding(Some(family), None, None, true)
                .unwrap()
        };
        for &class in PlayerClass::VARIANTS {
            for family in WeaponFamily::ALL {
                if family == WeaponFamily::Unarmed || !family.wielded_by(Some(class)) {
                    continue;
                }
                let loadout = if family == WeaponFamily::TwoHanded {
                    Loadout::of_class(class)
                        .holding(
                            Some(family),
                            None,
                            Some(mmorpg_core::GreatWeapon::Maul),
                            true,
                        )
                        .unwrap()
                } else {
                    held(class, family)
                };
                assert_eq!(loadout.family(), Some(family), "{class:?} {family:?}");
            }
        }
        assert_eq!(held(PlayerClass::Warden, Mace), Loadout::MaceAndShield);
        assert_eq!(held(PlayerClass::Ranger, Sword), Loadout::BowAndSword);
        assert_eq!(held(PlayerClass::Ranger, Dagger), Loadout::BowAndDaggers);
        assert_eq!(held(PlayerClass::Ranger, Spear), Loadout::BowAndSpear);
        assert_eq!(held(PlayerClass::Ranger, Bow), Loadout::BowAndQuiver);
        assert_eq!(held(PlayerClass::Cleric, Staff), Loadout::GnarledStaff);
        assert_eq!(
            held(PlayerClass::Arcanist, Staff),
            Loadout::CrystalStaffAndTome
        );
        assert_eq!(held(PlayerClass::Arcanist, Sword), Loadout::Sword);
        // Beside another weapon the bow stays on the back while drawn, and comes to hand only
        // through a shot, the sword stowing meanwhile.
        let carry = Carry {
            weapon_drawn: Some(true),
            ..Carry::default()
        };
        let placed = |bow_in_hand| -> Vec<_> {
            placements(Some(Loadout::BowAndSword), carry, bow_in_hand)
                .map(|placement| (placement.item, placement.place))
                .collect()
        };
        assert!(placed(false).is_empty(), "{:?}", placed(false));
        assert_eq!(
            placed(true),
            [
                ("equipment.bow.long", Place::Socket(BOW_HAND_SOCKET)),
                ("equipment.sword.arming", Place::Socket("hip_r.stowed")),
            ]
        );
    }

    #[test]
    fn loadout_attachments_keep_the_pairs_both_clients_drew() {
        // The browser's former `LOADOUT_ITEMS` and the native `Equipment::loadout` match, which
        // agreed item for item (#1012).
        let before: &[(&str, &[(&str, &str)])] = &[
            (
                "sword-and-shield",
                &[
                    ("equipment.sword.arming", "hand_r.weapon"),
                    ("equipment.shield.heater", "hand_l.shield"),
                ],
            ),
            (
                "sword-and-shield.redbrand",
                &[
                    ("equipment.sword.arming", "hand_r.weapon"),
                    ("equipment.shield.redbrand", "hand_l.shield"),
                ],
            ),
            (
                "bow-and-quiver",
                &[
                    ("equipment.bow.long", "back.bow.stowed"),
                    ("equipment.quiver.back", "back.quiver"),
                ],
            ),
            ("sword", &[("equipment.sword.arming", "hand_r.weapon")]),
            ("dagger", &[("equipment.dagger.blackened", "hand_r.weapon")]),
            (
                "dagger.twin",
                &[
                    ("equipment.dagger.blackened", "hand_r.weapon"),
                    ("equipment.dagger.blackened", "hand_l.weapon"),
                ],
            ),
            ("staff.bone", &[("equipment.staff.bone", "hand_r.staff")]),
            (
                "staff.crystal-and-tome",
                &[
                    ("equipment.staff.crystal", "hand_r.staff"),
                    ("equipment.book.tome", "hand_l.shield"),
                ],
            ),
            (
                "mace.flanged",
                &[("equipment.mace.flanged", "hand_r.weapon")],
            ),
            (
                "staff.gnarled",
                &[("equipment.staff.gnarled", "hand_r.staff")],
            ),
            ("spear", &[("equipment.spear.leaf", "hand_r.staff")]),
            (
                "sword.garricks-cleaver",
                &[("equipment.sword.garricks-cleaver", "hand_r.weapon")],
            ),
            (
                "spear.hollowpine-hunter",
                &[("equipment.spear.hollowpine-hunter", "hand_r.staff")],
            ),
            // The great weapons (#1073) are new: their items on the run clips' socket.
            (
                "warhammer.maul",
                &[("equipment.warhammer.maul", "hand_r.weapon")],
            ),
            (
                "hammer.great",
                &[("equipment.hammer.great", "hand_r.weapon")],
            ),
            ("axe.great", &[("equipment.axe.great", "hand_r.weapon")]),
            ("sword.great", &[("equipment.sword.great", "hand_r.weapon")]),
            // The family loadouts of #1378: the Warden's shield beside a mace, the Ranger's bow
            // and quiver beside a sword, daggers or spear.
            (
                "mace-and-shield",
                &[
                    ("equipment.mace.flanged", "hand_r.weapon"),
                    ("equipment.shield.heater", "hand_l.shield"),
                ],
            ),
            (
                "bow-and-quiver.sword",
                &[
                    ("equipment.bow.long", "back.bow.stowed"),
                    ("equipment.quiver.back", "back.quiver"),
                    ("equipment.sword.arming", "hand_r.weapon"),
                ],
            ),
            (
                "bow-and-quiver.dagger.twin",
                &[
                    ("equipment.bow.long", "back.bow.stowed"),
                    ("equipment.quiver.back", "back.quiver"),
                    ("equipment.dagger.blackened", "hand_r.weapon"),
                    ("equipment.dagger.blackened", "hand_l.weapon"),
                ],
            ),
            (
                "bow-and-quiver.spear",
                &[
                    ("equipment.bow.long", "back.bow.stowed"),
                    ("equipment.quiver.back", "back.quiver"),
                    ("equipment.spear.leaf", "hand_r.staff"),
                ],
            ),
            (
                "crossbow",
                &[
                    ("equipment.crossbow", "hand_r.crossbow"),
                    ("equipment.arrow", "hand_r.arrow"),
                ],
            ),
        ];
        assert_eq!(Loadout::VARIANTS.len(), before.len());
        for loadout in Loadout::VARIANTS {
            let (_, items) = before
                .iter()
                .find(|(name, _)| *name == loadout.name())
                .unwrap_or_else(|| panic!("{} drew no items before", loadout.name()));
            let now: Vec<_> = loadout
                .attachments()
                .iter()
                .map(|at| (at.item, at.socket))
                .collect();
            assert_eq!(now, *items, "{}", loadout.name());
        }
    }

    #[test]
    fn named_greyhaven_residents_have_presets_and_classes_their_weapons() {
        let content = greyhaven_vale::content();
        let presets: Vec<_> = content
            .npcs()
            .iter()
            // Livestock (#1019) is drawn as farm sheep, not a resident.
            .filter(|npc| !content.is_livestock(npc.id))
            .map(|npc| Resident::of_name(&npc.name).map(Resident::preset))
            .collect();
        assert_eq!(
            presets,
            [
                Some("resident.marshal"),
                Some("resident.tanner"),
                Some("resident.innkeeper"),
                Some("resident.farmer"),
                Some("resident.healer"),
                Some("resident.guard"),
                Some("resident.guard"),
                Some("resident.guard"),
                Some("resident.guard"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
            ]
            .into_iter()
            .chain([
                // The region's people (#819), NPCs 22–41 …
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.farmer"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.guard"),
                Some("resident.guard"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                // Trader Maren (#826).
                Some("resident.tanner"),
                // Smith Wulfric Hale (#917).
                Some("resident.farmer"),
                // Guardsman Tam Hollis and Courier Wat Ferrow (#1019).
                Some("resident.guard"),
                Some("resident.farmer"),
                // Millbrook's farmfolk: Marta Mill, Farmhand Cole and Farmhand Edda (#1019).
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                // The farmland tower's Watchman Dunstan (#1019).
                Some("resident.guard"),
                // The Tollys: Hal, Wenna and Bram, then the granary hands Oda, Piet and Wilm (#1019).
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                Some("resident.farmer"),
                // Barrowdown's grave robber, Cobb the Digger (#1019).
                Some("resident.farmer"),
                // The Downs road's Lookout Brenna (#1019).
                Some("resident.guard"),
                // Fenford's Watchman Corwin and Boatman Teague (#1019).
                Some("resident.guard"),
                Some("resident.farmer"),
                // Carter Aldo on the ford's south bank and Reedcutter Nell on the Marsh Lake (#1019).
                Some("resident.farmer"),
                Some("resident.tanner"),
                // Westmere's Angler Dunn, Drifter Ivo, Netmender Gerda and Lodge Hand Orm (#1019).
                Some("resident.farmer"),
                Some("resident.farmer"),
                Some("resident.tanner"),
                Some("resident.farmer"),
                // The yard sergeant and wounded road guard (#1251).
                Some("resident.guard"),
                Some("resident.guard"),
            ])
            .collect::<Vec<_>>()
        );
        let names: Vec<_> = PlayerClass::VARIANTS
            .iter()
            .copied()
            .map(|class| Loadout::of_class(class).name())
            .collect();
        assert_eq!(
            names,
            [
                "sword-and-shield",
                "bow-and-quiver",
                "staff.crystal-and-tome",
                "staff.bone",
                ROGUE_LOADOUT.name(),
                "mace.flanged",
                "staff.gnarled",
            ]
        );
    }

    #[test]
    fn humanoid_enemies_have_presets() {
        let content = greyhaven_vale::content();
        let presets: Vec<_> = content
            .creature_templates()
            .iter()
            .filter_map(|template| Resident::of_creature(&template.name).map(Resident::preset))
            .collect();
        assert_eq!(
            presets,
            [
                "enemy.marauder",
                "enemy.redbrand.bandit",
                "enemy.redbrand.garrick",
                "enemy.redbrand.crossbowman",
                "enemy.redbrand.brute",
                // The Redbrand Courier (#1019) wears the bandit's kit.
                "enemy.redbrand.bandit",
                // Barrowdown's Grave Robber (#1019) the marauder's.
                "enemy.marauder",
                // The Downs supply patrol's Redbrand Packbearer (#1019) the bandit's.
                "enemy.redbrand.bandit",
                // The rare Redbrand Deserter (#1388) wears his own faded red.
                "enemy.redbrand.deserter",
                "enemy.marauder",
                "enemy.redbrand.bandit",
                "enemy.redbrand.bandit",
            ]
        );
        // Each is authored in the shared presets both clients draw.
        assert!(
            presets
                .iter()
                .all(|id| crate::units::presets::ENEMY_PRESET_IDS.contains(id))
        );
    }

    #[test]
    fn classes_wear_their_starter_outfit_and_drops_replace_its_slot_pieces() {
        mmorpg_greyhaven::install();
        let presets: Vec<_> = PlayerClass::VARIANTS
            .iter()
            .copied()
            .map(|class| Outfit::new(class, None).preset())
            .collect();
        assert_eq!(
            presets,
            [
                "class.warden",
                "class.ranger",
                "class.arcanist",
                "class.necromancer",
                "class.rogue",
                "class.cleric",
                "class.druid",
            ]
        );
        assert!(Outfit::new(PlayerClass::Warden, None).replaced().is_empty());
        // The Cloth Hood (6) and Worn Boots (9) cover the head and feet sockets only.
        let mut slots = [None; mmorpg_core::EQUIPMENT_SLOTS];
        slots[EquipmentSlot::Head.index() as usize] = Some(mmorpg_core::ItemId::new(6));
        slots[EquipmentSlot::Feet.index() as usize] = Some(mmorpg_core::ItemId::new(9));
        let equipment = Equipment::from_slots(slots).unwrap();
        assert_eq!(
            Outfit::new(PlayerClass::Warden, Some(&equipment)).replaced(),
            ["head.armor", "foot_l.armor", "foot_r.armor"]
        );
        // The Cleric's gold accent (#d9b44a), linear.
        let [r, g, b] = Outfit::new(PlayerClass::Cleric, None).trim();
        assert!(r > g && g > b && (r - 0.693).abs() < 0.01);
    }

    /// An item names its own model in the item data (#1910), which a fresh fighter holds. Core
    /// only carries the key and never reads a fetched bundle, so here a key the fetched
    /// `humanoid-equipment` release does not offer is refused.
    #[test]
    fn every_item_model_is_a_default_entry_of_the_fetched_equipment_release() {
        mmorpg_greyhaven::install();
        let Some(index) = crate::fetched_bundles::read(
            "characters/humanoid.equipment/humanoid-equipment.index.json",
        ) else {
            return;
        };
        let index: serde_json::Value = serde_json::from_str(&index).unwrap();
        let entries: Vec<&str> = index["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["variant"] == "default")
            .filter_map(|entry| entry["key"].as_str())
            .collect();
        let models: Vec<_> = mmorpg_core::item_catalog()
            .iter()
            .filter_map(|item| Some((item.name, item.model?)))
            .collect();
        assert!(!models.is_empty());
        for (item, model) in models {
            assert!(
                entries.contains(&model),
                "{item}: the equipment release has no {model}"
            );
        }
    }
}
