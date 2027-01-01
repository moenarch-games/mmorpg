//! The terrain zones the offline terrain pipeline serves (#2088): one entry point, by the zone's
//! directory under `content/`, for what the geography fixture exports and a refinement is
//! checked against (`docs/GENERATION_FIXTURE.md`, `docs/TERRAIN_CANDIDATE.md`).
//! They are also the zones a world can start in (#2117): the browser's `?start=`, the native
//! Host World's `--start` and a new character's choice all name one by its directory.
//!
//! Each zone keeps its own ground, land and adopted refinements; this only names them. What
//! only one zone has (Greyhaven's hand-authored heart, paint and footbridge) is empty for the
//! other.

use std::sync::Arc;

use mmorpg_core::{Area, SpawnGrid, Terrain, ZoneAreas, ZoneContent, ZoneId};

use crate::greyhaven_vale::{self, crossings};
use crate::isendale;
use crate::land::Land;
use crate::site::Site;
use crate::terrain_refinement::Refinements;

/// A zone whose ground is a 4 m terrain grid built from its own `content/<zone>/` files.
/// Greyhaven, where a world starts unless asked otherwise, is the default.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TerrainZone {
    #[default]
    Greyhaven,
    Isendale,
}

impl TerrainZone {
    /// Every terrain zone.
    pub const ALL: [Self; 2] = [Self::Greyhaven, Self::Isendale];

    /// The zone whose directory under `content/` is `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|zone| zone.directory() == name)
    }

    /// The terrain zone that runs as the logical zone `id`.
    #[must_use]
    pub fn of_id(id: ZoneId) -> Option<Self> {
        Self::ALL.into_iter().find(|zone| zone.id() == id)
    }

    /// The zone's name as players read it.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Greyhaven => "Greyhaven Vale",
            Self::Isendale => "Isendale",
        }
    }

    /// The zone's named areas, read without building its content.
    #[must_use]
    pub fn areas(self) -> &'static ZoneAreas {
        match self {
            Self::Greyhaven => greyhaven_vale::areas(),
            Self::Isendale => isendale::areas(),
        }
    }

    /// Where new characters enter the zone.
    #[must_use]
    pub const fn spawn_grid(self) -> SpawnGrid {
        match self {
            Self::Greyhaven => greyhaven_vale::SPAWN_GRID,
            Self::Isendale => isendale::SPAWN_GRID,
        }
    }

    /// The named area a new character starts in, if its spawn lies in one.
    #[must_use]
    pub fn start_area(self) -> Option<&'static Area> {
        let grid = self.spawn_grid();
        let middle = i32::from(grid.columns) * grid.spacing / 2;
        let [x, z] = grid.origin;
        self.areas().area_at(x + middle, z)
    }

    /// The zone's directory under `content/`.
    #[must_use]
    pub const fn directory(self) -> &'static str {
        match self {
            Self::Greyhaven => greyhaven_vale::refinement::ZONE_DIRECTORY,
            Self::Isendale => isendale::ZONE_DIRECTORY,
        }
    }

    /// The logical zone it runs as.
    #[must_use]
    pub const fn id(self) -> ZoneId {
        match self {
            Self::Greyhaven => greyhaven_vale::ZONE,
            Self::Isendale => isendale::ZONE,
        }
    }

    /// The zone's hosted content.
    #[must_use]
    pub fn content(self) -> Arc<ZoneContent> {
        match self {
            Self::Greyhaven => greyhaven_vale::content(),
            Self::Isendale => isendale::content(),
        }
    }

    /// The zone's named areas.
    #[must_use]
    pub fn areas(self) -> &'static mmorpg_core::ZoneAreas {
        match self {
            Self::Greyhaven => greyhaven_vale::areas(),
            Self::Isendale => isendale::areas(),
        }
    }

    /// The zone's designed land: region, design and roads.
    #[must_use]
    pub fn land(self) -> &'static Land {
        match self {
            Self::Greyhaven => greyhaven_vale::land(),
            Self::Isendale => isendale::land(),
        }
    }

    /// The zone's built sites (#2118); Greyhaven's settlements are its own code's.
    #[must_use]
    pub fn sites(self) -> &'static [Site] {
        match self {
            Self::Greyhaven => &[],
            Self::Isendale => isendale::sites(),
        }
    }

    /// The zone's adopted refinements.
    #[must_use]
    pub fn refinements(self) -> &'static Refinements {
        match self {
            Self::Greyhaven => &greyhaven_vale::refinement::REFINEMENTS,
            Self::Isendale => &isendale::REFINEMENTS,
        }
    }

    /// The zone's terrain grid before any adopted refinement.
    #[must_use]
    pub fn unrefined_terrain(self) -> Terrain {
        match self {
            Self::Greyhaven => greyhaven_vale::unrefined_terrain(),
            Self::Isendale => isendale::unrefined_terrain(),
        }
    }

    /// The zone's terrain grid with the adopted refinements before `name`, or through it.
    #[must_use]
    pub fn terrain_at_refinement(self, name: &str, through: bool) -> Option<Terrain> {
        match self {
            Self::Greyhaven => greyhaven_vale::terrain_at_refinement(name, through),
            Self::Isendale => isendale::terrain_at_refinement(name, through),
        }
    }

    /// Whether `(x, z)` lies on a level pad of the zone, or within `margin` units of one: under
    /// Greyhaven's settlements, yards, fields and buildings, under Isendale's spawn grid.
    #[must_use]
    pub fn on_pad(self, x: i32, z: i32, margin: i32) -> bool {
        match self {
            Self::Greyhaven => greyhaven_vale::design::on_pad(x, z, margin),
            Self::Isendale => isendale::on_spawn_pad(x, z, margin),
        }
    }

    /// Units over which a hand-authored core blends into the designed land; none without one.
    #[must_use]
    pub const fn core_blend_units(self) -> i64 {
        match self {
            Self::Greyhaven => greyhaven_vale::terrain::BLEND_UNITS,
            Self::Isendale => 0,
        }
    }

    /// The footbridges over the zone's rivers.
    #[must_use]
    pub const fn bridges(self) -> &'static [crossings::Bridge] {
        match self {
            Self::Greyhaven => &crossings::BRIDGES,
            Self::Isendale => &[],
        }
    }

    /// The seed of the zone's hand-authored hills, if it has any.
    #[must_use]
    pub const fn hills_seed(self) -> Option<u64> {
        match self {
            Self::Greyhaven => Some(greyhaven_vale::terrain::SEED),
            Self::Isendale => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TerrainZone;

    #[test]
    fn every_zone_is_found_by_its_directory_and_its_refinements_name_it() {
        for zone in TerrainZone::ALL {
            assert_eq!(TerrainZone::named(zone.directory()), Some(zone));
            assert_eq!(TerrainZone::of_id(zone.id()), Some(zone));
            assert_eq!(zone.refinements().zone, zone.directory());
        }
        assert_eq!(TerrainZone::named("redbrand-depths"), None);
        assert_eq!(TerrainZone::of_id(mmorpg_core::ZoneId::new(99)), None);
    }
}
