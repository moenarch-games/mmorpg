//! Greyhaven's combat tuning (#1770, Atlas 5.2.i1770): `content/greyhaven/combat.json` holds the
//! punish window, how long a beast whose charge or heavy attack missed stands winded and how
//! much more damage it takes meanwhile. The rules stay in [`crate::combat`]; the tuning is part
//! of the content revision.
//!
//! It stays in core while core's combat reads it process-wide (#1633), like the class kits and
//! creature specials of the ability catalog.

use std::sync::LazyLock;

use serde::Deserialize;

use crate::content::sources::{self, File, Sources, shape};

const SOURCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/combat.json"
));

#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(default, rename = "note")]
    _note: crate::content::sources::Note,
    winded: WindedSource,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct WindedSource {
    /// Damage a winded beast takes, in percent of the blow (100 to 300).
    damage_percent: u16,
    /// How long a set-piece attacker stands winded after its missed charge, pounce or dive,
    /// from its contact (at most 5 s).
    charge_ms: u32,
    /// How long an ordinary beast stands winded after its missed heavy attack, from its contact
    /// (at most 5 s).
    heavy_ms: u32,
}

/// The punish window (#1770): a beast whose charge or heavy attack missed stands winded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Winded {
    /// Damage it takes while winded, in percent of the blow.
    pub damage_percent: u16,
    /// Ticks a set-piece attacker stands winded after its missed attack.
    pub charge_ticks: u16,
    /// Ticks an ordinary beast stands winded after its missed heavy attack.
    pub heavy_ticks: u16,
}

impl Winded {
    /// The longest a beast stands winded, which a restored snapshot may hold.
    #[must_use]
    pub const fn max_ticks(&self) -> u16 {
        if self.charge_ticks > self.heavy_ticks {
            self.charge_ticks
        } else {
            self.heavy_ticks
        }
    }

    /// `amount` of damage dealt to a beast standing winded.
    #[must_use]
    pub const fn punish(&self, amount: u32) -> u32 {
        amount.saturating_mul(self.damage_percent as u32) / 100
    }
}

/// The longest winded time the file may set.
const MAX_WINDED_MS: u32 = 5_000;

fn parse(source: &str) -> Result<Winded, String> {
    let source: Source = serde_json::from_str(source).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    let winded = source.winded;
    if !(100..=300).contains(&winded.damage_percent) {
        return Err(format!(
            "winded.damage_percent {} is not within 100 to 300",
            winded.damage_percent
        ));
    }
    let ticks = |ms: u32, name: &str| {
        if ms > MAX_WINDED_MS {
            return Err(format!("winded.{name} {ms} is over {MAX_WINDED_MS} ms"));
        }
        Ok(crate::ticks_from_ms(ms))
    };
    Ok(Winded {
        damage_percent: winded.damage_percent,
        charge_ticks: ticks(winded.charge_ms, "charge_ms")?,
        heavy_ticks: ticks(winded.heavy_ms, "heavy_ms")?,
    })
}

const PATH: &str = "greyhaven/combat.json";

/// The tuning's file (#1591).
pub(crate) fn files() -> Vec<File> {
    vec![File::new(PATH, "combat", SOURCE, shape::<Source>)]
}

/// The combat tuning of `sources`.
pub(crate) fn load(sources: Sources) -> Result<Winded, String> {
    parse(sources.text(PATH, SOURCE)).map_err(|error| format!("combat.json: {error}"))
}

#[cfg(feature = "schemas")]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("combat", schemars::schema_for!(Source))]
}

static WINDED: LazyLock<Winded> =
    LazyLock::new(|| load(sources::active()).expect("committed Greyhaven combat tuning is valid"));

/// The committed punish window.
#[must_use]
pub fn winded() -> &'static Winded {
    &WINDED
}
