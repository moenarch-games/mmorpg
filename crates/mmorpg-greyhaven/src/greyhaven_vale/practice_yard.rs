//! Greyhaven Outpost's combat practice yard as content (#1466, #1575):
//! `content/greyhaven/practice-yard.json` places the yard's bounds and its three dummies. The
//! practice rules stay generic in [`mmorpg_core::training`]; the zone binds this yard through
//! [`mmorpg_core::ZoneContent::with_training_yard`], and clients read it back from
//! [`mmorpg_core::ZoneContent::training_yard`].

use std::sync::LazyLock;

use serde::Deserialize;

use super::spawns::Facing;
use mmorpg_core::content_sources::{self as sources, File, Sources, shape};
use mmorpg_core::training::{DUMMY_COUNT, Dummy, Yard};
use mmorpg_core::{CreatureId, PropKind};
use mmorpg_core::{CreatureSpawn, CreatureTemplate};

mmorpg_core::content_file!(PATH, SOURCE = "greyhaven/practice-yard.json");

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    bounds: Bounds,
    facing: Facing,
    dummies: Vec<DummyRow>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Bounds {
    min: [i32; 3],
    max: [i32; 3],
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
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
pub(crate) struct PracticeYard {
    yard: Yard,
    facing: u16,
}

fn parse(source: &str, templates: &[CreatureTemplate]) -> Result<PracticeYard, String> {
    let source: Source = serde_json::from_str(source).map_err(|error| error.to_string())?;
    sources::version(source.version)?;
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

/// The yard's file (#1591).
pub(crate) fn files() -> Vec<File> {
    vec![file(PATH, SOURCE)]
}

/// A zone's yard file at `path`.
pub(crate) fn file(path: &str, compiled: &'static str) -> File {
    File::new(path, "practice-yard", compiled, shape::<Source>)
}

/// The yard of `sources`, its dummies resolved against `templates`.
pub(crate) fn load(
    sources: Sources,
    templates: &[CreatureTemplate],
) -> Result<PracticeYard, String> {
    load_from(sources, PATH, SOURCE, templates)
}

/// A zone's yard at `path`, its dummies resolved against `templates`.
pub(crate) fn load_from(
    sources: Sources,
    path: &str,
    compiled: &'static str,
    templates: &[CreatureTemplate],
) -> Result<PracticeYard, String> {
    parse(sources.text(path, compiled), templates).map_err(|error| format!("{path}: {error}"))
}

impl PracticeYard {
    pub(crate) const fn yard(&self) -> Yard {
        self.yard
    }

    /// The dummies' spawns: stationary, facing as the file says.
    pub(crate) fn spawns(&self) -> impl Iterator<Item = CreatureSpawn> {
        self.yard.dummies.iter().map(|dummy| CreatureSpawn {
            id: dummy.id,
            template: dummy.template,
            position: dummy.position,
            facing: self.facing,
            wander_radius: 0,
            levels: None,
        })
    }
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("practice-yard", schemars::schema_for!(Source))]
}

static YARD: LazyLock<PracticeYard> = LazyLock::new(|| {
    load(sources::active(), &super::units::creature_templates())
        .expect("committed Greyhaven practice yard is valid")
});

/// The Outpost's practice yard and its dummies.
#[must_use]
pub fn practice_yard() -> Yard {
    YARD.yard
}

/// Its dummies' spawns.
pub(super) fn spawns() -> impl Iterator<Item = CreatureSpawn> {
    YARD.spawns()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_yard_refuses_a_creature_that_is_no_dummy() {
        let wolf = SOURCE.replacen("Small Practice Dummy", "Timber Wolf", 1);
        let error = parse(&wolf, &super::super::units::creature_templates())
            .err()
            .unwrap();
        assert!(error.contains("no training dummy"), "{error}");
    }
}
