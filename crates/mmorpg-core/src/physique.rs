//! Player physique (#633, #1370): bounded local cosmetic morphs, with no gameplay effect.
//!
//! Appearance is cosmetic only (owner decision 2026-11-30, Atlas 5.1.i1370, superseding the
//! bounded stat effect of 5.1.i633). Every ordinary player has the same stature, capsule, hit
//! geometry, reach, movement, maximum health and melee damage whatever the body or slider values.
//!
//! A [`Physique`] keeps the eleven normalized values of the original layout in fixed point,
//! `0..=PHYSIQUE_SCALE` standing for `[0, 1]` with [`PHYSIQUE_NEUTRAL`] (0.5) neutral, so durable
//! records and canonical snapshots keep their byte layout. Only the four [`COSMETIC`] morphs
//! (bust and glute fullness, jaw width and projection) are still player choices; the build and
//! height sliders (frame, muscularity, body fat, shoulder width, height) and the general
//! proportions (waist and hip width) are retired and held neutral. A character saved with legacy
//! values has them reset to neutral when it is admitted to a zone or customized
//! ([`Physique::cosmetic`]), and its health is capped at the fixed maximum without healing it.
//!
//! [`COSMETIC`]: PhysiqueParam::COSMETIC

/// Fixed-point scale of a normalized slider value: `PHYSIQUE_SCALE` is 1.0.
pub const PHYSIQUE_SCALE: u16 = 10_000;
/// The neutral value of every slider (0.5).
pub const PHYSIQUE_NEUTRAL: u16 = PHYSIQUE_SCALE / 2;
/// Number of physique values in the durable and canonical layout, retired ones included.
pub const PHYSIQUE_PARAMS: usize = 11;
/// The largest positive stat modifier the retired physique gave (+2 %, Atlas 5.1.i633), in basis
/// points: it bounds legacy health in records and snapshots saved before #1370 and nothing else.
const LEGACY_MAX_MODIFIER_BP: i64 = 200;
const BP_SCALE: i64 = 10_000;

/// One physique value, in canonical (wire) order.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum PhysiqueParam {
    /// Retired (#1370): held neutral.
    Frame,
    /// Retired (#1370): held neutral.
    Muscularity,
    /// Retired (#1370): held neutral.
    BodyFat,
    /// Retired (#1370): held neutral.
    ShoulderWidth,
    /// Retired (#1370): every player has the one ordinary stature.
    Height,
    BustFullness,
    /// Retired (#1370): held neutral.
    WaistWidth,
    /// Retired (#1370): held neutral.
    HipWidth,
    GluteFullness,
    JawWidth,
    JawProjection,
}

impl PhysiqueParam {
    /// Every parameter in canonical order, retired ones included.
    pub const ALL: [Self; PHYSIQUE_PARAMS] = [
        Self::Frame,
        Self::Muscularity,
        Self::BodyFat,
        Self::ShoulderWidth,
        Self::Height,
        Self::BustFullness,
        Self::WaistWidth,
        Self::HipWidth,
        Self::GluteFullness,
        Self::JawWidth,
        Self::JawProjection,
    ];

    /// The bounded local cosmetic morphs a player still chooses (#1370).
    pub const COSMETIC: [Self; 4] = [
        Self::BustFullness,
        Self::GluteFullness,
        Self::JawWidth,
        Self::JawProjection,
    ];

    /// Index in canonical order (and in the wire layout).
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The canonical camel-case key.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Frame => "frame",
            Self::Muscularity => "muscularity",
            Self::BodyFat => "bodyFat",
            Self::ShoulderWidth => "shoulderWidth",
            Self::Height => "height",
            Self::BustFullness => "bustFullness",
            Self::WaistWidth => "waistWidth",
            Self::HipWidth => "hipWidth",
            Self::GluteFullness => "gluteFullness",
            Self::JawWidth => "jawWidth",
            Self::JawProjection => "jawProjection",
        }
    }

    /// Whether the parameter is a cosmetic morph a player still chooses; the others are retired
    /// and held neutral.
    #[must_use]
    pub const fn is_cosmetic(self) -> bool {
        matches!(
            self,
            Self::BustFullness | Self::GluteFullness | Self::JawWidth | Self::JawProjection
        )
    }
}

/// The eleven physique values of one character, `0..=PHYSIQUE_SCALE` each.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Physique {
    values: [u16; PHYSIQUE_PARAMS],
}

impl Default for Physique {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

/// A refused physique: a value that is not finite or lies outside `[0, 1]`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidPhysique;

impl std::fmt::Display for InvalidPhysique {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("physique values must be finite and within [0, 1]")
    }
}

impl std::error::Error for InvalidPhysique {}

impl Physique {
    /// Every value neutral: the average body.
    pub const NEUTRAL: Self = Self {
        values: [PHYSIQUE_NEUTRAL; PHYSIQUE_PARAMS],
    };

    /// From fixed-point values; each must be at most [`PHYSIQUE_SCALE`]. Retired values are kept
    /// as given (a legacy record decodes unchanged); [`Self::cosmetic`] resets them.
    pub fn from_fixed(values: [u16; PHYSIQUE_PARAMS]) -> Result<Self, InvalidPhysique> {
        if values.iter().all(|&value| value <= PHYSIQUE_SCALE) {
            Ok(Self { values })
        } else {
            Err(InvalidPhysique)
        }
    }

    /// From normalized values in canonical order: each must be finite and within `[0, 1]`, and
    /// is rounded to the nearest fixed-point step.
    pub fn from_normalized(values: [f64; PHYSIQUE_PARAMS]) -> Result<Self, InvalidPhysique> {
        let mut fixed = [0; PHYSIQUE_PARAMS];
        for (slot, value) in fixed.iter_mut().zip(values) {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(InvalidPhysique);
            }
            // In range by the check above.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                *slot = (value * f64::from(PHYSIQUE_SCALE)).round() as u16;
            }
        }
        Self::from_fixed(fixed)
    }

    /// Fixed-point values in canonical order.
    #[must_use]
    pub const fn fixed(&self) -> [u16; PHYSIQUE_PARAMS] {
        self.values
    }

    #[must_use]
    pub const fn get(&self, param: PhysiqueParam) -> u16 {
        self.values[param.index()]
    }

    /// `self` with `param` set; the value must be at most [`PHYSIQUE_SCALE`].
    pub fn with(mut self, param: PhysiqueParam, value: u16) -> Result<Self, InvalidPhysique> {
        if value > PHYSIQUE_SCALE {
            return Err(InvalidPhysique);
        }
        self.values[param.index()] = value;
        Ok(self)
    }

    /// The normalized value of `param`.
    #[must_use]
    pub fn normalized(&self, param: PhysiqueParam) -> f64 {
        f64::from(self.get(param)) / f64::from(PHYSIQUE_SCALE)
    }

    /// `self` with every retired value neutral (#1370): the cosmetic morphs are kept. The
    /// explicit migration of a legacy physique, applied on admission and customization.
    #[must_use]
    pub fn cosmetic(mut self) -> Self {
        for param in PhysiqueParam::ALL {
            if !param.is_cosmetic() {
                self.values[param.index()] = PHYSIQUE_NEUTRAL;
            }
        }
        self
    }
}

/// The highest health a record or snapshot saved before #1370 could hold at `max_health`: the
/// retired physique raised the maximum by at most 2 %. Such health is accepted and capped at the
/// fixed maximum on load, never raised.
#[must_use]
pub(crate) fn legacy_health_ceiling(max_health: u32) -> u32 {
    let scaled =
        (i64::from(max_health) * (BP_SCALE + LEGACY_MAX_MODIFIER_BP) + BP_SCALE / 2) / BP_SCALE;
    u32::try_from(scaled).unwrap_or(u32::MAX)
}

impl crate::ZoneSimulation {
    /// The explicit physique customization (#633): replaces `player_id`'s cosmetic morphs with
    /// `physique`'s, retired values held neutral (#1370). Purely cosmetic: health, damage,
    /// collision, reach and timing are unchanged.
    pub fn customize_physique(
        &mut self,
        player_id: crate::PlayerId,
        physique: Physique,
    ) -> Result<(), crate::ZoneError> {
        let player = self
            .players
            .get_mut(&player_id)
            .ok_or_else(|| crate::ZoneError::new("unknown player"))?;
        player.appearance.physique = physique.cosmetic();
        Ok(())
    }

    /// `player_id`'s physique values.
    #[must_use]
    pub fn player_physique(&self, player_id: crate::PlayerId) -> Option<Physique> {
        self.players
            .get(&player_id)
            .map(|player| player.appearance.physique)
    }
}

impl crate::CharacterRecord {
    /// The same customization for a stored character that is not in a zone, such as one edited
    /// at character selection; the caller commits the record under the character's lease. It
    /// also migrates a legacy record (#1370): retired values neutral, health capped at the fixed
    /// maximum and never raised.
    pub fn customize_physique(&mut self, physique: Physique) {
        self.appearance.physique = physique.cosmetic();
        self.health = self
            .health
            .min(crate::equipment::max_health(self.level, &self.equipment));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_four_morphs_are_cosmetic_choices() {
        let chosen: Vec<_> = PhysiqueParam::ALL
            .into_iter()
            .filter(|param| param.is_cosmetic())
            .collect();
        assert_eq!(chosen, PhysiqueParam::COSMETIC);
        let extreme = Physique::from_fixed([PHYSIQUE_SCALE; PHYSIQUE_PARAMS]).unwrap();
        let kept = extreme.cosmetic();
        for param in PhysiqueParam::ALL {
            let expected = if param.is_cosmetic() {
                PHYSIQUE_SCALE
            } else {
                PHYSIQUE_NEUTRAL
            };
            assert_eq!(kept.get(param), expected, "{param:?}");
        }
        assert_eq!(Physique::NEUTRAL.cosmetic(), Physique::NEUTRAL);
        assert_eq!(Physique::default(), Physique::NEUTRAL);
    }

    #[test]
    fn normalized_values_are_validated() {
        let mut values = [0.5; PHYSIQUE_PARAMS];
        assert_eq!(Physique::from_normalized(values), Ok(Physique::NEUTRAL));
        values[3] = 1.0;
        values[9] = 0.0;
        let physique = Physique::from_normalized(values).unwrap();
        assert_eq!(physique.get(PhysiqueParam::ShoulderWidth), PHYSIQUE_SCALE);
        assert_eq!(physique.normalized(PhysiqueParam::JawWidth), 0.0);
        for bad in [f64::NAN, f64::INFINITY, -0.01, 1.01] {
            values[10] = bad;
            assert_eq!(Physique::from_normalized(values), Err(InvalidPhysique));
        }
        assert!(Physique::from_fixed([PHYSIQUE_SCALE + 1; PHYSIQUE_PARAMS]).is_err());
        assert_eq!(PhysiqueParam::JawProjection.key(), "jawProjection");
    }

    #[test]
    fn the_legacy_ceiling_is_the_old_two_percent_bound() {
        assert_eq!(legacy_health_ceiling(50), 51);
        assert_eq!(legacy_health_ceiling(935), 954);
        assert_eq!(legacy_health_ceiling(0), 0);
    }
}
