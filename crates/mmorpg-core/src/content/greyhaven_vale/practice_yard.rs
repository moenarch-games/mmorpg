//! Greyhaven Outpost's combat practice yard as content (#1466, #1575):
//! `content/greyhaven/practice-yard.json` places the yard's bounds and its three dummies. The
//! practice rules stay generic in [`crate::training`]; the zone binds this yard through
//! [`crate::ZoneContent::with_training_yard`], and clients read it back from
//! [`crate::ZoneContent::training_yard`].

use std::sync::LazyLock;

use serde::Deserialize;

use super::spawns::Facing;
use crate::content::CreatureSpawn;
use crate::training::{DUMMY_COUNT, Dummy, Yard};
use crate::{CreatureId, PropKind};

const SOURCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/practice-yard.json"
));

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(default, rename = "note")]
    _note: serde::de::IgnoredAny,
    bounds: Bounds,
    facing: Facing,
    dummies: Vec<DummyRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bounds {
    min: [i32; 3],
    max: [i32; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DummyRow {
    id: u32,
    /// A training-dummy prop template's name.
    creature: String,
    at: [i32; 2],
    /// Times the scarecrow model's size.
    scale: f64,
}

/// The yard and the facing its dummies stand at.
struct PracticeYard {
    yard: Yard,
    facing: u16,
}

fn parse(source: &str) -> Result<PracticeYard, String> {
    let source: Source = serde_json::from_str(source).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    let templates = super::units::creature_templates();
    let dummies = source.dummies.into_iter().map(|row| {
        let template = templates
            .iter()
            .find(|template| template.name == row.creature)
            .ok_or_else(|| format!("unknown creature {:?}", row.creature))?;
        if template.prop() != Some(PropKind::TrainingDummy) {
            return Err(format!("{:?} is no training dummy", row.creature));
        }
        let scale = (row.scale * 1_000.).round();
        if !(1. ..=f64::from(u16::MAX)).contains(&scale) {
            return Err(format!("dummy {} has scale {}", row.id, row.scale));
        }
        Ok(Dummy {
            id: CreatureId::new(row.id),
            template: template.id,
            position: row.at,
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "checked to lie in 1..=u16::MAX"
            )]
            scale: scale as u16,
        })
    });
    let dummies: [Dummy; DUMMY_COUNT] = dummies
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|rows: Vec<_>| format!("{} dummies, not {DUMMY_COUNT}", rows.len()))?;
    Ok(PracticeYard {
        yard: Yard {
            min: source.bounds.min,
            max: source.bounds.max,
            dummies,
        },
        facing: source.facing.yaw()?,
    })
}

static YARD: LazyLock<PracticeYard> = LazyLock::new(|| {
    parse(SOURCE)
        .map_err(|error| format!("practice-yard.json: {error}"))
        .expect("committed Greyhaven practice yard is valid")
});

/// The Outpost's practice yard and its dummies.
#[must_use]
pub fn practice_yard() -> Yard {
    YARD.yard
}

/// The dummies' spawns: stationary, facing as the file says.
pub(super) fn spawns() -> impl Iterator<Item = CreatureSpawn> {
    YARD.yard.dummies.iter().map(|dummy| CreatureSpawn {
        id: dummy.id,
        template: dummy.template,
        position: dummy.position,
        facing: YARD.facing,
        wander_radius: 0,
        levels: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_yard_loads_and_refuses_a_creature_that_is_no_dummy() {
        assert_eq!(practice_yard().dummies.len(), DUMMY_COUNT);
        let wolf = SOURCE.replacen("Small Practice Dummy", "Timber Wolf", 1);
        let error = parse(&wolf).err().unwrap();
        assert!(error.contains("no training dummy"), "{error}");
    }
}
