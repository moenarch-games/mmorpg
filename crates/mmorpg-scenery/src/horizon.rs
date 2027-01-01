//! A terrain zone's horizon (#2102): the atlas's far terrain round the zone and its sea level,
//! committed by `atlas.py horizon-export <zone>` as `content/<zone>/presentation/horizon.json`. Beyond the
//! zone's own ground the scenery's relief follows it, so the drawn far terrain is the atlas's
//! (the firth, the Crown) instead of generic ranges, and clients draw the sea as water at
//! [`Horizon::sea_level`] where it lies below. Presentation only: it never collides and is not
//! part of the zone's content revision. Greyhaven has none and keeps its generic far ring.

use mmorpg_core::XzBounds;
use mmorpg_greyhaven::terrain_zone::TerrainZone;

/// A zone's far terrain: heights in units on a square grid in the zone frame, and the sea level.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Horizon {
    /// The atlas's sea level in units: its sea lies below it, its land above.
    pub sea_level: i32,
    origin: [i32; 2],
    step: i32,
    columns: usize,
    rows: usize,
    heights: Vec<i32>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct File {
    #[allow(dead_code)]
    version: u32,
    #[allow(dead_code)]
    note: String,
    sea_level: i32,
    origin: [i32; 2],
    step: i32,
    columns: usize,
    rows: usize,
    heights: Vec<Vec<i32>>,
}

impl Horizon {
    /// A `horizon.json`.
    ///
    /// # Errors
    ///
    /// For malformed JSON or a grid whose rows do not match its shape.
    pub fn from_json(json: &str) -> Result<Self, String> {
        let file: File = serde_json::from_str(json).map_err(|error| format!("horizon: {error}"))?;
        if file.step <= 0
            || file.columns < 2
            || file.heights.len() != file.rows
            || file.heights.iter().any(|row| row.len() != file.columns)
        {
            return Err("horizon: the heights do not match the grid's shape".into());
        }
        Ok(Self {
            sea_level: file.sea_level,
            origin: file.origin,
            step: file.step,
            columns: file.columns,
            rows: file.rows,
            heights: file.heights.into_iter().flatten().collect(),
        })
    }

    /// The horizon terrain zone `zone` is drawn with: its own `content/<zone>/presentation/horizon.json`, or
    /// none (Greyhaven's generic far ring).
    #[must_use]
    pub fn of(zone: TerrainZone) -> Option<&'static Self> {
        static ISENDALE: std::sync::LazyLock<Horizon> = std::sync::LazyLock::new(|| {
            Horizon::from_json(include_str!(
                "../../../content/isendale/presentation/horizon.json"
            ))
            .expect("Isendale's horizon parses")
        });
        match zone {
            TerrainZone::Isendale => Some(&ISENDALE),
            TerrainZone::Greyhaven => None,
        }
    }

    /// The rectangle the grid covers, in units.
    #[must_use]
    pub fn bounds(&self) -> XzBounds {
        let span = |count: usize| self.step * i32::try_from(count - 1).unwrap_or(0);
        XzBounds {
            min: self.origin,
            max: [
                self.origin[0] + span(self.columns),
                self.origin[1] + span(self.rows),
            ],
        }
    }

    /// The far terrain's height at `(x, z)` in units: bilinear between samples, clamped to the
    /// edge outside the grid.
    #[must_use]
    pub fn height_at(&self, x: i32, z: i32) -> i32 {
        let step = i64::from(self.step);
        let cell = |value: i32, origin: i32, count: usize| {
            let last = i64::try_from(count - 1).unwrap_or(0) * step;
            let offset = (i64::from(value) - i64::from(origin)).clamp(0, last);
            let index = (offset / step).min(i64::try_from(count).unwrap_or(2) - 2);
            (usize::try_from(index).unwrap_or(0), offset - index * step)
        };
        let (column, fx) = cell(x, self.origin[0], self.columns);
        let (row, fz) = cell(z, self.origin[1], self.rows);
        let at = |c: usize, r: usize| i64::from(self.heights[r * self.columns + c]);
        let near = at(column, row) * (step - fx) + at(column + 1, row) * fx;
        let far = at(column, row + 1) * (step - fx) + at(column + 1, row + 1) * fx;
        i32::try_from((near * (step - fz) + far * fz) / (step * step)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Isendale's horizon is the atlas's: the firth to the north lies under the sea level, the
    /// Crown to the south far above it, and it reaches well past the cameras' far plane from the
    /// zone's walls on every side.
    #[test]
    fn isendales_horizon_holds_the_firth_and_the_crown() {
        let horizon = Horizon::of(TerrainZone::Isendale).expect("Isendale has a horizon");
        assert!(Horizon::of(TerrainZone::Greyhaven).is_none());
        assert_eq!(horizon.sea_level, -15_615);
        assert!(
            horizon.height_at(0, -250_000) < horizon.sea_level,
            "the firth"
        );
        assert!(horizon.height_at(0, 250_000) > 20_000, "the Crown");
        let bounds = horizon.bounds();
        let outline =
            mmorpg_greyhaven::land::Land::outline_bounds(mmorpg_greyhaven::isendale::land().region);
        for axis in 0..2 {
            assert!(bounds.min[axis] <= outline.min[axis] - 150_000);
            assert!(bounds.max[axis] >= outline.max[axis] + 150_000);
        }
    }
}
