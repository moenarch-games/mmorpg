//! The zone's fresh fighters for the browser to draw (#1904), in metres:
//! [`mmorpg_core::ZoneSimulation::fight_skeletons`], the skeletons the zone strikes and is struck
//! with, the models its equipped items name (#1910) and the fight weapons' names and shapes. The
//! page draws a fresh fighter from this alone, so its body, its weapon and its cut's path cannot
//! disagree with the zone's. A page that hosts the zone reads the zone's own ([`skeletons`]); an
//! online page rebuilds the same skeletons from its projections (#1945,
//! [`mmorpg_core::projected_fight`]) through the same conversion ([`fighter`], [`foe`]).

use mmorpg_core::sim_fight::figure::{GearKind, Line, Part, V};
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
    /// Facing (x,z) then the 18 turns (xyzw), bind-relative except for absolute hand sockets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<Vec<f32>>,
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
    /// The tick this body is of, where it is not the newest projection's: an online page draws
    /// others a little behind it and its own fighter ahead (#1945).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<f64>,
    pub player: u32,
    /// The fight weapon in hand, as the fighter's equipped items say: its index among
    /// [`weapons`], including fists, or null for an item without moves.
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
    pub sweep_radius: f32,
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
    /// The creatures that fight on a skeleton (#1916), the fallen among them.
    pub foes: Vec<FoeSkeleton>,
}

/// A heavy blow's ground ring (#1916): its centre and radius in metres, and how far the blow
/// has wound up, from 0 to 1.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct FoeRing {
    pub centre: [f32; 3],
    pub radius: f32,
    pub fill: f32,
}

/// The authored animal clip and its exact simulated root, in metres.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
pub struct AnimalPose {
    pub clip: String,
    pub time: f32,
    pub feet: [f32; 3],
    pub forward: [f32; 2],
    pub height: f32,
}

/// One creature that fights on a skeleton as the zone has it this tick (#1916,
/// `mmorpg_core::FoeSkeleton`): the page draws it from this alone.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct FoeSkeleton {
    /// As [`FightSkeleton::tick`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose: Option<AnimalPose>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bite: Option<[f32; 7]>,
    /// Current tick and the three phase boundaries of the beast's attack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lunge: Option<[u16; 4]>,
    pub creature: u32,
    /// Which foe it is: `bandit`, `brute`, `wolf`.
    pub foe: String,
    /// Its capsules, `[ax, ay, az, bx, by, bz, radius]` each: a humanoid's ten in the fighter's
    /// order, a wolf's eight demo or thirteen sampled capsules in body order.
    pub capsules: Vec<[f32; 7]>,
    /// What each capsule is: `head`, `torso`, `arm`, `leg` or `tail`.
    pub parts: Vec<String>,
    /// A humanoid's club, from the hand to the tip; null for a beast.
    pub weapon: Option<[[f32; 3]; 2]>,
    /// The lines its club lay along through this tick's cut, sample by sample.
    pub swept: Vec<[[f32; 3]; 2]>,
    /// A heavy blow's ring while it winds up.
    pub ring: Option<FoeRing>,
    pub alive: bool,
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
    all(
        zone.fight_skeletons()
            .into_iter()
            .map(|(player, skeleton)| (player, skeleton, None)),
        zone.foe_skeletons()
            .into_iter()
            .map(|(creature, skeleton)| (creature, skeleton, None)),
    )
}

/// Fighters and foes for the page, each with its tick where that is not the newest projection's;
/// `None` without any.
#[must_use]
pub fn all(
    fighters: impl Iterator<
        Item = (
            mmorpg_core::PlayerId,
            mmorpg_core::FightSkeleton,
            Option<u64>,
        ),
    >,
    foes: impl Iterator<
        Item = (
            mmorpg_core::CreatureId,
            mmorpg_core::FoeSkeleton,
            Option<u64>,
        ),
    >,
) -> Option<FightSkeletons> {
    let skeletons = FightSkeletons {
        fighters: fighters
            .map(|(player, skeleton, tick)| fighter(player, skeleton, tick))
            .collect(),
        foes: foes
            .map(|(creature, skeleton, tick)| foe(creature, skeleton, tick))
            .collect(),
    };
    (!skeletons.fighters.is_empty() || !skeletons.foes.is_empty()).then_some(skeletons)
}

/// A tick as the page counts them.
#[allow(clippy::cast_precision_loss)]
fn as_number(tick: u64) -> f64 {
    tick as f64
}

fn fighter(
    player: mmorpg_core::PlayerId,
    skeleton: mmorpg_core::FightSkeleton,
    tick: Option<u64>,
) -> FightSkeleton {
    let parts = skeleton.parts;
    let weapon = skeleton.arms.weapon;
    FightSkeleton {
        tick: tick.map(as_number),
        player,
        weapon: weapon.map(mmorpg_core::FightWeapon::index),
        weapon_model: skeleton.models.weapon.map(str::to_owned),
        shield_model: skeleton.models.shield.map(str::to_owned),
        parts: FightParts {
            turns: skeleton.clip.and_then(|(frame, forward)| {
                let turns = mmorpg_core::sim_fight::clip::turns(frame)?;
                Some(
                    forward
                        .into_iter()
                        .chain(turns.into_iter().flatten())
                        .collect(),
                )
            }),
            capsules: parts
                .capsules
                .iter()
                .map(|capsule| {
                    let ([ax, ay, az], [bx, by, bz]) = (metres(capsule.a), metres(capsule.b));
                    [ax, ay, az, bx, by, bz, capsule.r / METRES]
                })
                .collect(),
            hand: metres(parts.hand),
            off: metres(parts.off),
            weapon: weapon
                .filter(|_| parts.weapon[0] != parts.weapon[1])
                .map(|_| line(parts.weapon)),
            weapon2: parts.weapon2.filter(|[a, b]| a != b).map(line),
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
        sweep_radius: skeleton.sweep_radius / METRES,
    }
}

fn foe(
    creature: mmorpg_core::CreatureId,
    skeleton: mmorpg_core::FoeSkeleton,
    tick: Option<u64>,
) -> FoeSkeleton {
    FoeSkeleton {
        tick: tick.map(as_number),
        creature: creature.get(),
        foe: skeleton.foe.to_owned(),
        pose: skeleton.pose.map(|p| AnimalPose {
            clip: p.clip.to_owned(),
            time: p.seconds,
            feet: p.feet,
            forward: p.forward,
            height: mmorpg_core::sim_fight::wolf::HEIGHT,
        }),
        bite: skeleton.bite.map(|c| {
            let ([x, y, z], [a, b, d]) = (metres(c.a), metres(c.b));
            [x, y, z, a, b, d, c.r / METRES]
        }),
        lunge: skeleton.lunge,
        capsules: skeleton
            .capsules
            .iter()
            .map(|capsule| {
                let ([ax, ay, az], [bx, by, bz]) = (metres(capsule.a), metres(capsule.b));
                [ax, ay, az, bx, by, bz, capsule.r / METRES]
            })
            .collect(),
        parts: skeleton
            .parts
            .iter()
            .map(|part| {
                match part {
                    Part::Head => "head",
                    Part::Torso => "torso",
                    Part::Arm => "arm",
                    Part::Leg => "leg",
                    Part::Tail => "tail",
                }
                .to_owned()
            })
            .collect(),
        weapon: skeleton.weapon.map(line),
        swept: skeleton.swept.into_iter().map(line).collect(),
        ring: skeleton.ring.map(|ring| FoeRing {
            centre: ring.centre.map(|axis| axis / METRES),
            radius: ring.radius / METRES,
            fill: ring.fill,
        }),
        alive: skeleton.alive,
    }
}

/// A fighter's own view of the fresh rules as JSON (`LocalZone.fightView`).
#[must_use]
pub fn view_json(view: &mmorpg_core::FightView) -> String {
    let name = |ability: mmorpg_core::AbilityId| {
        mmorpg_core::ability_by_id(ability).map(|ability| ability.name)
    };
    serde_json::json!({
        "weapon": view.arms.weapon.map(mmorpg_core::FightWeapon::index),
        "shield": view.arms.shield,
        "ring": view.ring,
        "ranged": view.ranged,
        "chain": view.chain,
        "charge": view.charge,
        "tiers": view.tiers.iter().map(|&(hold, ability)| serde_json::json!({
            "hold": hold,
            // A weapon's own blow names no ability (#1904).
            "ability": ability.map(mmorpg_core::AbilityId::get),
            "name": ability.and_then(name),
        })).collect::<Vec<_>>(),
        "opening": view.opening,
        "openingTotal": view.opening_total,
        "bar": view.bar,
        "slots": view.slots.iter().map(|slot| serde_json::json!({
            "ability": slot.ability.get(),
            "name": name(slot.ability),
            "empowered": slot.empowered.map(mmorpg_core::AbilityId::get),
            "empoweredName": slot.empowered.and_then(name),
            "cost": slot.cost,
            "cooldown": slot.cooldown,
            "cooldownTotal": slot.cooldown_total,
            "placed": slot.placed,
        })).collect::<Vec<_>>(),
    })
    .to_string()
}

/// The aim `[yaw, pitch]` of a camera at `eye` looking toward `toward` (metres), by `reticle`.
pub fn reticle(
    eye: &[f64],
    toward: &[f64],
    reticle: impl FnOnce([f32; 3], [f32; 3]) -> Option<mmorpg_core::FightAim>,
) -> Option<Vec<i32>> {
    #[allow(clippy::cast_possible_truncation)]
    let units = |point: &[f64]| -> Option<[f32; 3]> {
        match point {
            [x, y, z] => Some([(x * 100.0) as f32, (y * 100.0) as f32, (z * 100.0) as f32]),
            _ => None,
        }
    };
    let aim = reticle(units(eye)?, units(toward)?)?;
    Some(vec![i32::from(aim.yaw), i32::from(aim.pitch)])
}

/// What input `input` would aim at along `yaw` and `pitch`, by `preview`, as JSON.
pub fn aim_json(
    input: u8,
    yaw: u16,
    pitch: i16,
    preview: impl FnOnce(
        mmorpg_core::FightInput,
        mmorpg_core::FightAim,
    ) -> Option<mmorpg_core::FightAimPreview>,
) -> Option<String> {
    let input = mmorpg_core::FightInput::from_code(input)?;
    let aim = mmorpg_core::FightAim {
        yaw,
        pitch: pitch.clamp(-mmorpg_core::MAX_AIM_PITCH, mmorpg_core::MAX_AIM_PITCH),
    };
    let preview = preview(input, aim)?;
    let ground = preview.ground;
    let unit = preview.unit.map(|unit| {
        let (kind, id) = match unit {
            mmorpg_core::EntityRef::Player(id) => ("player", id),
            mmorpg_core::EntityRef::Creature(id) => ("creature", id.get()),
            mmorpg_core::EntityRef::Npc(id) => ("npc", id.get()),
            mmorpg_core::EntityRef::Minion(id) => ("minion", id.get()),
        };
        serde_json::json!({ "kind": kind, "id": id })
    });
    Some(
        serde_json::json!({
            "unit": unit,
            "ground": ground.map(|(point, _)| point),
            "radius": ground.map_or(0, |(_, radius)| radius),
        })
        .to_string(),
    )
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
                    GearKind::Club => "club",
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
                "fists",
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
                "axe", "bow", "blade", "blade", "none", "blade", "mace", "staff", "blade", "wand"
            ]
        );
    }
}
