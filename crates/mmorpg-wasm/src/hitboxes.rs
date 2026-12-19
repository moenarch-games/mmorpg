//! The zone's hit geometry for the browser's hitbox debug overlay (#1311), in metres and
//! radians: [`mmorpg_core::ZoneSimulation::hitbox_debug`], which reads what the hit tests read.
//! Only the browser's local zone host has it; an online client has no authoritative zone.

use serde::{Deserialize, Serialize};
use tsify::Tsify;

const METRES: f32 = mmorpg_core::UNITS_PER_METRE as f32;

/// One hurt volume (#1539): a capsule's axis ends and radius, in metres.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct HitVolume {
    /// `head`, `torso`, `arm`, `leg`, `tail` or `wing`.
    pub part: String,
    pub ends: [[f32; 3]; 2],
    pub radius: f32,
}

/// One unit's collision body, an axis-aligned box, and the hurt volumes attacks land on
/// (#1539).
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct HitBody {
    /// `player`, `creature`, `npc` or `minion`.
    pub kind: String,
    pub id: u32,
    pub centre: [f32; 3],
    pub half: [f32; 3],
    /// How much of the box its collision capsule leaves out below, above and all round, in
    /// metres: a jump's tucked legs, a roll's or a ceiling's low body (#1605), a Druid in wolf
    /// form (#1692).
    pub trim: [f32; 3],
    pub volumes: Vec<HitVolume>,
    /// Radians, as a strike's.
    pub facing: f32,
    /// A player's hands and weapon mode as the zone holds them (#1839); null for other units.
    pub carried: Option<HitCarried>,
}

/// A player's actual hands (#1839): its main- and off-hand catalog item IDs, null for an empty
/// hand (never a class stand-in), and whether its weapon is drawn.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct HitCarried {
    pub main_hand: Option<u32>,
    pub off_hand: Option<u32>,
    pub weapon_drawn: bool,
}

/// A basic strike while it winds up: its weapon's slash, or a jumping strike's sector from the
/// feet.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct HitStrike {
    pub player: u32,
    pub family: String,
    pub variant: String,
    pub feet: [f32; 3],
    /// Radians, 0 toward +Z and a quarter turn toward +X.
    pub facing: f32,
    pub reach: f32,
    /// Radians either side of the facing.
    pub half_width: f32,
    /// Metres above the feet a body must overlap.
    pub band: [f32; 2],
    pub contact_ticks: u16,
    /// The weapon's slash (#1315): each frame's segment, grip end then far end, in metres;
    /// empty for a jumping strike, whose sector applies.
    pub slash: Vec<[f32; 6]>,
    /// How far from a segment the slash reaches, in metres.
    pub slash_radius: f32,
    /// How many of the slash's frames, from its first, the blade has passed by now (#1603): the
    /// cut drawn tick by tick toward its contact, which tests them all.
    pub swept_frames: u16,
}

/// A creature's reach to the unit it fights: a circle about its centre.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct HitBite {
    pub creature: u32,
    pub centre: [f32; 3],
    /// Radians, as a strike's.
    pub facing: f32,
    /// Radians either side of the facing it bites in.
    pub half_arc: f32,
    pub target_kind: String,
    pub target_id: u32,
    /// XZ centre distance from which it begins an attack.
    pub reach: f32,
    /// Ticks to the attack's contact; null while none winds up.
    pub contact_ticks: Option<u16>,
    /// Where its attack strikes from if its contact were now (#1539): its striking part's
    /// ball centre, in metres; null for a humanoid, whose sword slash strikes.
    pub blow_centre: Option<[f32; 3]>,
    /// That ball's radius, in metres; 0 without one.
    pub blow_radius: f32,
}

/// Everything the overlay draws.
#[derive(Clone, Debug, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct HitboxView {
    pub bodies: Vec<HitBody>,
    pub strikes: Vec<HitStrike>,
    pub bites: Vec<HitBite>,
}

fn metres(value: [i32; 3]) -> [f32; 3] {
    value.map(|axis| axis as f32 / METRES)
}

fn radians(yaw: u16) -> f32 {
    f32::from(yaw) / 65_536.0 * std::f32::consts::TAU
}

fn entity(entity: mmorpg_core::EntityRef) -> (String, u32) {
    use mmorpg_core::EntityRef;
    match entity {
        EntityRef::Player(id) => ("player".into(), id),
        EntityRef::Creature(id) => ("creature".into(), id.get()),
        EntityRef::Npc(id) => ("npc".into(), id.get()),
        EntityRef::Minion(id) => ("minion".into(), id.get()),
    }
}

/// The zone's hit geometry now.
#[must_use]
pub fn view(zone: &mmorpg_core::ZoneSimulation) -> HitboxView {
    of(&zone.hitbox_debug())
}

/// Hit geometry the zone reported, such as an inspected decision's (#1785).
#[must_use]
pub fn of(debug: &mmorpg_core::HitboxDebug) -> HitboxView {
    HitboxView {
        bodies: debug
            .bodies
            .iter()
            .map(|body| {
                let (kind, id) = entity(body.entity);
                HitBody {
                    kind,
                    id,
                    centre: metres(body.centre),
                    half: metres(body.half),
                    trim: body.trim.map(|units| units as f32 / METRES),
                    volumes: body
                        .volumes
                        .iter()
                        .map(|volume| HitVolume {
                            part: volume.part.name().into(),
                            ends: volume.ends.map(metres),
                            radius: volume.radius as f32 / METRES,
                        })
                        .collect(),
                    facing: radians(body.facing),
                    carried: body.carried.map(|carried| HitCarried {
                        main_hand: carried.main_hand.map(mmorpg_core::ItemId::get),
                        off_hand: carried.off_hand.map(mmorpg_core::ItemId::get),
                        weapon_drawn: carried.weapon_drawn,
                    }),
                }
            })
            .collect(),
        strikes: debug
            .strikes
            .iter()
            .map(|strike| HitStrike {
                player: strike.player,
                family: format!("{:?}", strike.family).to_lowercase(),
                variant: format!("{:?}", strike.variant).to_lowercase(),
                feet: metres(strike.feet),
                facing: radians(strike.facing),
                reach: strike.reach as f32 / METRES,
                half_width: radians(strike.half_width),
                band: strike.band.map(|height| height as f32 / METRES),
                contact_ticks: strike.contact,
                slash: strike
                    .slash
                    .segments
                    .iter()
                    .map(|&[grip, far]| {
                        let ([a, b, c], [d, e, f]) = (metres(grip), metres(far));
                        [a, b, c, d, e, f]
                    })
                    .collect(),
                slash_radius: strike.slash.radius as f32 / METRES,
                swept_frames: u16::try_from(strike.swept).unwrap_or(u16::MAX),
            })
            // The inspector shows the accepted sample, with no projected sector.
            .chain(debug.cuts.iter().map(|cut| {
                let [grip, tip] = cut.ends.map(metres);
                let [a, b, c] = grip;
                let [d, e, f] = tip;
                HitStrike {
                    player: cut.player,
                    family: "limb".into(),
                    variant: "contact".into(),
                    feet: grip,
                    facing: 0.,
                    reach: 0.,
                    half_width: 0.,
                    band: [0.; 2],
                    contact_ticks: 0,
                    slash: vec![[a, b, c, d, e, f]],
                    slash_radius: cut.radius as f32 / METRES,
                    swept_frames: 1,
                }
            }))
            .collect(),
        bites: debug
            .bites
            .iter()
            .map(|bite| {
                let (target_kind, target_id) = entity(bite.target);
                HitBite {
                    creature: bite.creature.get(),
                    centre: metres(bite.centre),
                    facing: radians(bite.facing),
                    half_arc: radians(bite.half_arc),
                    target_kind,
                    target_id,
                    reach: bite.reach as f32 / METRES,
                    contact_ticks: bite.contact,
                    blow_centre: bite.blow.map(|(centre, _)| metres(centre)),
                    blow_radius: bite.blow.map_or(0.0, |(_, radius)| radius as f32 / METRES),
                }
            })
            .collect(),
    }
}
