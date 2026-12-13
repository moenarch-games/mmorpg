//! The zone's fresh fighters for the browser to draw (#1904), in metres:
//! [`mmorpg_core::ZoneSimulation::fight_skeletons`], the skeletons the zone strikes and is struck
//! with, the models its equipped items name (#1910) and the fight weapons' names and shapes. The
//! page draws a fresh fighter from this alone, so its body, its weapon and its cut's path cannot
//! disagree with the zone's. Only the browser's local zone host has it; it joins the player
//! projection at the switch.

use mmorpg_core::sim_fight::figure::{GearKind, Line, V};
use serde::{Deserialize, Serialize};
use tsify::Tsify;

const METRES: f32 = mmorpg_core::UNITS_PER_METRE as f32;

/// A shield's disc: its centre and radius in metres and the unit direction it faces.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct FightShield {
    pub centre: [f32; 3],
    pub normal: [f32; 3],
    pub radius: f32,
}

/// A posed body and its gear (`sim_fight::Parts`), in metres. Every line runs base to tip.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct FightParts {
    /// The ten capsules, `[ax, ay, az, bx, by, bz, radius]` each, in
    /// `sim_fight::figure::BONE_PARTS` order: head, torso, the main arm's upper arm and
    /// forearm, the off arm's, the main leg's thigh and shin, the off leg's.
    pub capsules: Vec<[f32; 7]>,
    /// The main and the off hand.
    pub hand: [f32; 3],
    pub off: [f32; 3],
    /// The weapon's line through the main hand; a bow's is its stave, through the off hand.
    /// Null for hands that hold no fight weapon (#1908): nothing is drawn in them.
    pub weapon: Option<[[f32; 3]; 2]>,
    /// A second weapon's line, from the off hand; null without one.
    pub weapon2: Option<[[f32; 3]; 2]>,
    /// Where a shot leaves.
    pub muzzle: [f32; 3],
    /// The bashing forearm's line.
    pub off_arm: [[f32; 3]; 2],
    pub shield: Option<FightShield>,
}

/// One fresh fighter as the zone has it this tick (`mmorpg_core::FightSkeleton`).
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct FightSkeleton {
    pub player: u32,
    /// The fight weapon in hand, as the fighter's equipped items say: its index among
    /// [`weapons`], or null for hands that hold none (empty, or an item without moves).
    pub weapon: Option<u8>,
    /// The model of the fight weapon in hand (#1910): the key of the main-hand item's own
    /// `humanoid-equipment` entry, drawn on `parts.weapon` (and, for a pair, on
    /// `parts.weapon2` too); null for hands that hold no fight weapon.
    pub weapon_model: Option<String>,
    /// The carried shield's model, the off-hand item's own, drawn on `parts.shield`; null
    /// without a shield on the arm.
    pub shield_model: Option<String>,
    pub parts: FightParts,
    /// The lines the cutting limb lay along through this tick's cut, sample by sample (two
    /// lines a sample for a limb of both weapons); empty in a tick without a cut.
    pub swept: Vec<[[f32; 3]; 2]>,
    /// How many of `swept`'s lines one sample holds (1, or 2 for both weapons): each line
    /// joins the same weapon's line of the sample before into the cut's path.
    pub swept_lines: usize,
}

/// One fight weapon as the picker names it and the page draws it.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct FightWeapon {
    /// The rule file's name: `sword`, `bow`, …
    pub name: String,
    /// `blade`, `axe`, `mace`, `staff`, `wand` or `bow`.
    pub kind: String,
    /// One in each hand.
    pub dual: bool,
    /// Whether its basic chain looses shots instead of striking.
    pub ranged: bool,
}

/// The zone's fresh fighters this tick.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct FightSkeletons {
    pub fighters: Vec<FightSkeleton>,
}

/// The fight weapons in index order.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct FightWeapons {
    pub weapons: Vec<FightWeapon>,
}

fn metres(point: V) -> [f32; 3] {
    point.map(|axis| axis / METRES)
}

fn line(line: Line) -> [[f32; 3]; 2] {
    line.map(metres)
}

/// Every fresh fighter of `zone` this tick; `None` outside the fresh rules.
#[must_use]
pub fn skeletons(zone: &mmorpg_core::ZoneSimulation) -> Option<FightSkeletons> {
    let skeletons = zone.fight_skeletons();
    if skeletons.is_empty() {
        return None;
    }
    let fighters = skeletons
        .into_iter()
        .map(|(player, skeleton)| {
            let parts = skeleton.parts;
            let weapon = skeleton.arms.weapon;
            FightSkeleton {
                player,
                weapon: weapon.map(mmorpg_core::FightWeapon::index),
                weapon_model: skeleton.models.weapon.map(str::to_owned),
                shield_model: skeleton.models.shield.map(str::to_owned),
                parts: FightParts {
                    capsules: parts
                        .capsules
                        .iter()
                        .map(|capsule| {
                            let ([ax, ay, az], [bx, by, bz]) =
                                (metres(capsule.a), metres(capsule.b));
                            [ax, ay, az, bx, by, bz, capsule.r / METRES]
                        })
                        .collect(),
                    hand: metres(parts.hand),
                    off: metres(parts.off),
                    weapon: weapon.map(|_| line(parts.weapon)),
                    weapon2: parts.weapon2.map(line),
                    muzzle: metres(parts.muzzle),
                    off_arm: line(parts.off_arm),
                    shield: parts.shield.map(|shield| FightShield {
                        centre: metres(shield.centre),
                        normal: shield.normal,
                        radius: shield.radius / METRES,
                    }),
                },
                swept: skeleton.swept.into_iter().map(line).collect(),
                swept_lines: skeleton.swept_lines,
            }
        })
        .collect();
    Some(FightSkeletons { fighters })
}

/// The fight weapons in index order: a fighter's view and a skeleton's `weapon` name one by its
/// place here. Which one a fighter holds is its equipped items' to say (#1908).
#[must_use]
pub fn weapons() -> FightWeapons {
    let rules = mmorpg_core::fight_rules();
    let weapons = mmorpg_core::FightWeapon::all()
        .map(|named| {
            let weapon = &rules.kit(rules.arms(Some(named), false), None).kit.weapon;
            FightWeapon {
                name: named.name().to_owned(),
                kind: match weapon.gear.kind {
                    GearKind::Blade => "blade",
                    GearKind::Axe => "axe",
                    GearKind::Mace => "mace",
                    GearKind::Staff => "staff",
                    GearKind::Wand => "wand",
                    GearKind::Bow => "bow",
                    GearKind::None => "none",
                }
                .to_owned(),
                dual: weapon.gear.dual,
                ranged: weapon.ranged,
            }
        })
        .collect();
    FightWeapons { weapons }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weapons_are_the_rule_files_in_index_order() {
        let weapons = weapons().weapons;
        let names: Vec<_> = weapons.iter().map(|weapon| weapon.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "axes",
                "bow",
                "dagger",
                "daggers",
                "greatsword",
                "mace",
                "staff",
                "sword",
                "wand"
            ]
        );
        let bow = &weapons[1];
        assert_eq!(
            (bow.kind.as_str(), bow.ranged, bow.dual),
            ("bow", true, false)
        );
        let kinds: Vec<_> = weapons.iter().map(|weapon| weapon.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "axe", "bow", "blade", "blade", "blade", "mace", "staff", "blade", "wand"
            ]
        );
    }
}
