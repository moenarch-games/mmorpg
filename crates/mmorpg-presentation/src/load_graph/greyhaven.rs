//! Greyhaven's load plan (#1810): which art pieces each area needs, and the plan for a client,
//! a selected character and a spawn area.

use std::collections::{BTreeMap, BTreeSet};

use mmorpg_core::{Area, ZoneAreas, ZoneContent};
use mmorpg_scenery::{PropKind, Scenery};

use super::plan::{Closures, LoadPlan, NodeKind, PartSpec, PlanBuilder, Tier};
use crate::units::imported::{Figure, Kind, Resident};

/// Areas whose bounds come within this distance of the spawn area's (60 m, in units) are its
/// neighbours: the browser's streaming radius (`STREAM_RADIUS_UNITS`).
pub const STREAM_RADIUS_UNITS: i64 = 6_000;

/// Which client a plan is for: what derived work it does and how it names files.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, strum::VariantArray)]
pub enum Client {
    /// The browser's three.js renderer.
    WebGl2,
    /// The browser's WebGPU world (#1382).
    WebGpu,
    /// The native wgpu client.
    Native,
}

impl Client {
    /// `webgl2`, `webgpu` or `native`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::WebGl2 => "webgl2",
            Self::WebGpu => "webgpu",
            Self::Native => "native",
        }
    }

    /// The client named `name`.
    #[must_use]
    pub fn of_name(name: &str) -> Option<Self> {
        <Self as strum::VariantArray>::VARIANTS
            .iter()
            .copied()
            .find(|client| client.name() == name)
    }

    /// The derived work the client does before the world draws, each with the work it needs.
    fn derived_work(self) -> &'static [(&'static str, &'static [&'static str])] {
        match self {
            // `wasm-runtime.ts` and its worker (#855): the content seed, the sliced scenery
            // build, the terrain grids, the worker's static scene, far terrain and grass seed,
            // the local world, and the terrain physics prewarm before Enter World.
            Self::WebGl2 => &[
                ("content-seed", &[]),
                ("scenery-build", &["content-seed"]),
                ("terrain-tiles", &["scenery-build"]),
                ("static-scene", &["scenery-build"]),
                ("terrain-far", &["terrain-tiles"]),
                ("grass-seed", &["terrain-tiles"]),
                ("world-build", &["scenery-build", "terrain-tiles"]),
                ("physics-prewarm", &["world-build"]),
                // The expected entry's figures, created hidden to compile their programs (#1812).
                ("unit-warm", &["world-build"]),
            ],
            // The same, and the WebGPU world composing the zone ahead of entry (`warmStep`).
            Self::WebGpu => &[
                ("content-seed", &[]),
                ("scenery-build", &["content-seed"]),
                ("terrain-tiles", &["scenery-build"]),
                ("static-scene", &["scenery-build"]),
                ("terrain-far", &["terrain-tiles"]),
                ("grass-seed", &["terrain-tiles"]),
                ("world-build", &["scenery-build", "terrain-tiles"]),
                ("physics-prewarm", &["world-build"]),
                ("gpu-warm", &["world-build"]),
            ],
            // `desktop.rs`'s `prepare_zone` (#726): the scenery and static world, the nature and
            // ground libraries, and one composed frame around the viewer.
            Self::Native => &[
                ("scenery-build", &[]),
                ("world-build", &["scenery-build"]),
                ("nature-library", &[]),
                ("ground-library", &[]),
                (
                    "first-view",
                    &["world-build", "nature-library", "ground-library"],
                ),
                // `preload_zone`: the first frame uploaded a share per stage frame.
                ("first-upload", &["first-view"]),
            ],
        }
    }

    /// The static world's parts with the pipeline families and derived work each needs.
    fn world_parts(self) -> Vec<PartSpec> {
        let native = self == Self::Native;
        let part =
            |name: &str, pipelines: Vec<&'static str>, derived: Vec<&'static str>| PartSpec {
                name: name.to_owned(),
                entries: Vec::new(),
                material: true,
                pipelines,
                derived,
            };
        let world = |browser: &'static [&'static str]| -> Vec<&'static str> {
            if native {
                vec!["world-build"]
            } else {
                browser.to_vec()
            }
        };
        vec![
            part(
                "terrain",
                vec!["terrain"],
                world(&["terrain-tiles", "terrain-far"]),
            ),
            part("grass", vec!["grass"], world(&["grass-seed"])),
            part("water", vec!["water"], world(&["scenery-build"])),
            part(
                "static-scenery",
                vec!["batched", "static"],
                world(&["static-scene"]),
            ),
            part(
                "kit:nature",
                vec!["batched"],
                if native {
                    vec!["nature-library"]
                } else {
                    vec!["scenery-build"]
                },
            ),
        ]
    }
}

/// One area's bounds and the art pieces it needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaArt {
    pub id: u32,
    pub name: String,
    pub min_xz: [i32; 2],
    pub max_xz: [i32; 2],
    /// The browser's art piece names, in the order `RegionArt` loads them: the humanoid figure,
    /// the area's creature models and residents, then the inn, the Outpost kit, the settlement
    /// props and the ambient animals that stand in it.
    pub pieces: Vec<String>,
}

/// Greyhaven's art by area (#240): what each area needs, from the zone's content and scenery.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZoneArt {
    pub areas: Vec<AreaArt>,
    /// Every piece in the order the browser loads all of them.
    pub all_pieces: Vec<String>,
    /// The kit entries each kit piece decodes (`outpost`, `settlement`, `ambient`).
    kit_entries: BTreeMap<String, Vec<String>>,
    /// The placed kits' names (`world_dressing::placed_kits`).
    placed_kits: Vec<String>,
    /// The area the inn stands in.
    pub inn_area: Option<u32>,
    /// Each area's index in [`Self::areas`], by area.
    area_index: BTreeMap<u32, usize>,
    /// Per placed kit whose placements are known ([`Self::place_kits`]), the areas within
    /// [`KIT_PADDING_UNITS`] of one of them: where the kit belongs to the surroundings.
    kit_areas: BTreeMap<String, BTreeSet<u32>>,
}

/// A placed kit belongs to an area's surroundings when one of its placements is within this
/// distance of the area's ground ([`AreaGround`]): 50 m, in units.
pub const KIT_PADDING_UNITS: f64 = 5_000.;

/// The ground of an area whose surroundings placed kits belong to ([`ZoneArt::place_kits`]):
/// an inclusive rectangle in units. It may be smaller than the area's outline
/// ([`AreaArt::min_xz`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaGround {
    pub id: u32,
    pub min_xz: [i32; 2],
    pub max_xz: [i32; 2],
}

/// Per area in area order, the imported unit models its creature spawns use, and `residents`
/// where a named resident (#418) or a humanoid enemy (#39) with an appearance preset stands
/// (`regionModels`).
#[must_use]
pub fn region_models(content: &ZoneContent, areas: &ZoneAreas) -> Vec<(u32, Vec<&'static str>)> {
    areas
        .areas()
        .iter()
        .map(|area| {
            let inside =
                |[x, z]: [i32; 2]| areas.area_at(x, z).is_some_and(|at| at.id() == area.id());
            let mut models: Vec<_> = content
                .creature_spawns()
                .iter()
                .filter(|spawn| inside(spawn.position))
                .filter_map(|spawn| {
                    let family = content.creature_template(spawn.template)?.family;
                    Kind::of_family(family)
                })
                .collect();
            models.sort();
            models.dedup();
            let mut names: Vec<_> = models.iter().map(|model| model.name()).collect();
            let enemies = content.creature_spawns().iter().any(|spawn| {
                inside(spawn.position)
                    && content
                        .creature_template(spawn.template)
                        .is_some_and(|template| Resident::of_creature(&template.name).is_some())
            });
            if enemies
                || content
                    .npcs()
                    .iter()
                    .any(|npc| inside(npc.position) && Resident::of_name(&npc.name).is_some())
            {
                names.push("residents");
            }
            (area.id().get(), names)
        })
        .collect()
}

/// JavaScript's `Math.round`: halves round up.
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// The area a kit model matrix (metres) stands in, as the browser rounds it.
fn area_of_model(areas: &ZoneAreas, model: &[f32; 16]) -> Option<u32> {
    let unit = f64::from(mmorpg_core::UNITS_PER_METRE);
    // Rounded to whole units first, as the page does.
    #[allow(clippy::cast_possible_truncation)]
    let at = |metres: f32| js_round(f64::from(metres) * unit) as i32;
    areas
        .area_at(at(model[12]), at(model[14]))
        .map(|area| area.id().get())
}

impl ZoneArt {
    /// The art pieces of `areas` over `scenery`, with each area's unit models `regions`
    /// ([`region_models`]).
    #[must_use]
    pub fn new(
        regions: Vec<(u32, Vec<&'static str>)>,
        areas: &ZoneAreas,
        scenery: &Scenery,
    ) -> Self {
        let regions: BTreeMap<u32, Vec<&'static str>> = regions.into_iter().collect();
        let inn_area = scenery
            .props
            .iter()
            .find(|prop| prop.kind == PropKind::Inn)
            .and_then(|prop| areas.area_at(prop.position[0], prop.position[2]))
            .map(|area| area.id().get());
        let outpost = crate::outpost_kit::parts(scenery);
        let settlement = crate::settlement_props::parts(scenery);
        let ambient = if scenery.greyhaven() {
            crate::ambient::poses(scenery, 0., false)
        } else {
            Vec::new()
        };
        let in_areas = |models: &mut dyn Iterator<Item = [f32; 16]>| -> BTreeSet<u32> {
            models
                .filter_map(|model| area_of_model(areas, &model))
                .collect()
        };
        // The kit pieces standing in each area, in the order the browser loads them.
        let mut kit_areas: BTreeMap<u32, Vec<&'static str>> = BTreeMap::new();
        for (piece, placed) in [
            (
                "outpost",
                in_areas(&mut outpost.iter().map(|part| part.model)),
            ),
            (
                "settlement",
                in_areas(&mut settlement.iter().map(|part| part.model)),
            ),
            (
                "ambient",
                in_areas(&mut ambient.iter().map(|pose| pose.model)),
            ),
        ] {
            for area in placed {
                kit_areas.entry(area).or_default().push(piece);
            }
        }
        let area_art = |area: &Area| {
            let id = area.id().get();
            let mut pieces = vec![Kind::Ranger.name().to_owned()];
            pieces.extend(
                regions
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .map(|&name| name.to_owned()),
            );
            if inn_area == Some(id) {
                pieces.push("inn".to_owned());
            }
            pieces.extend(
                kit_areas
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .map(|&piece| piece.to_owned()),
            );
            AreaArt {
                id,
                name: area.name().to_owned(),
                min_xz: area.min_xz(),
                max_xz: area.max_xz(),
                pieces,
            }
        };
        let all_pieces = <Kind as strum::VariantArray>::VARIANTS
            .iter()
            .map(|kind| kind.name())
            .chain(["residents", "inn", "outpost", "settlement", "ambient"])
            .map(str::to_owned)
            .collect();
        let entries = |list: &mut dyn Iterator<Item = &'static str>| -> Vec<String> {
            list.collect::<BTreeSet<_>>()
                .into_iter()
                .map(str::to_owned)
                .collect()
        };
        let kit_entries = [
            (
                "outpost",
                entries(&mut outpost.iter().map(|part| part.entry)),
            ),
            (
                "settlement",
                entries(&mut settlement.iter().map(|part| part.entry)),
            ),
            ("ambient", entries(&mut ambient.iter().map(|pose| pose.key))),
        ]
        .into_iter()
        .map(|(kit, list)| (kit.to_owned(), list))
        .collect();
        let areas: Vec<AreaArt> = areas.areas().iter().map(area_art).collect();
        let area_index = areas
            .iter()
            .enumerate()
            .map(|(index, area)| (area.id, index))
            .collect();
        Self {
            areas,
            area_index,
            all_pieces,
            kit_entries,
            // The browser's placed kits: the climbing, crag and gather kits beside the inventory's.
            placed_kits: ["climbing", "crag", "gather"]
                .into_iter()
                .chain(
                    crate::world_dressing::placed_kits()
                        .iter()
                        .map(|kit| kit.name),
                )
                .map(str::to_owned)
                .collect(),
            inn_area,
            kit_areas: BTreeMap::new(),
        }
    }

    /// Greyhaven's art, built once per process (the browser's `areaPieces`).
    #[must_use]
    pub fn greyhaven(scenery: &Scenery) -> Self {
        let areas = mmorpg_greyhaven::greyhaven_vale::areas();
        let content = mmorpg_greyhaven::greyhaven_vale::content();
        Self::new(region_models(&content, areas), areas, scenery)
    }

    /// The placed kits' names, as the browser's placed kits name them.
    #[must_use]
    pub fn placed_kits(&self) -> &[String] {
        &self.placed_kits
    }

    /// Places the placed kits: each kit's name with its placements' model matrices (metres),
    /// as the browser's `kitModels` lists them. A kit then belongs to the surroundings of each
    /// area with one of its placements within [`KIT_PADDING_UNITS`] of the area's ground.
    pub fn place_kits<'a>(
        &mut self,
        grounds: &[AreaGround],
        kits: impl IntoIterator<Item = (&'a str, &'a [[f32; 16]])>,
    ) {
        let unit = f64::from(mmorpg_core::UNITS_PER_METRE);
        for (kit, models) in kits {
            let near = grounds
                .iter()
                .filter(|area| {
                    models.iter().any(|model| {
                        let (x, z) = (f64::from(model[12]) * unit, f64::from(model[14]) * unit);
                        let dx = (f64::from(area.min_xz[0]) - x)
                            .max(0.)
                            .max(x - f64::from(area.max_xz[0]));
                        let dz = (f64::from(area.min_xz[1]) - z)
                            .max(0.)
                            .max(z - f64::from(area.max_xz[1]));
                        dx * dx + dz * dz <= KIT_PADDING_UNITS * KIT_PADDING_UNITS
                    })
                })
                .map(|area| area.id)
                .collect();
            self.kit_areas.insert(kit.to_owned(), near);
        }
    }

    /// The placed kits of the spawn area `spawn`'s surroundings ([`Self::place_kits`]), which
    /// Enter World waits for with the rest of `T1` (#1811); empty while their placements are
    /// not known.
    #[must_use]
    pub fn entry_kits(&self, spawn: u32) -> Vec<&str> {
        self.placed_kits
            .iter()
            .filter(|kit| {
                self.kit_areas
                    .get(*kit)
                    .is_some_and(|near| near.contains(&spawn))
            })
            .map(String::as_str)
            .collect()
    }

    /// The pieces area `id` needs, empty for an unknown area.
    #[must_use]
    pub fn pieces(&self, id: u32) -> &[String] {
        self.area(id).map_or(&[], |area| &area.pieces)
    }

    /// Area `id`'s art, if the zone has that area.
    fn area(&self, id: u32) -> Option<&AreaArt> {
        self.area_index.get(&id).map(|&index| &self.areas[index])
    }

    /// The areas within [`STREAM_RADIUS_UNITS`] of area `id`'s bounds, in area order.
    #[must_use]
    pub fn neighbours(&self, id: u32) -> Vec<u32> {
        let Some(home) = self.area(id) else {
            return Vec::new();
        };
        self.areas
            .iter()
            .filter(|area| area.id != id)
            .filter(|area| {
                let gap = |a: [i32; 2], b: [i32; 2], c: [i32; 2], d: [i32; 2], axis: usize| {
                    i64::from(a[axis] - b[axis])
                        .max(0)
                        .max(i64::from(c[axis] - d[axis]))
                };
                let dx = gap(area.min_xz, home.max_xz, home.min_xz, area.max_xz, 0);
                let dz = gap(area.min_xz, home.max_xz, home.min_xz, area.max_xz, 1);
                dx * dx + dz * dz <= STREAM_RADIUS_UNITS * STREAM_RADIUS_UNITS
            })
            .map(|area| area.id)
            .collect()
    }

    /// Piece `piece` as a scene part: its entries, materials and pipelines.
    fn piece(&self, piece: &str) -> PartSpec {
        let kind = <Kind as strum::VariantArray>::VARIANTS
            .iter()
            .find(|kind| kind.name() == piece);
        let entries: Vec<String> = match kind {
            // Each figure's default entry and its release's base (index, clip families).
            Some(Kind::Ranger) => [Figure::Male, Figure::Female]
                .iter()
                .flat_map(|figure| {
                    ["default", "base"].map(|part| format!("{}.{part}", figure.character()))
                })
                .collect(),
            Some(kind) => kind
                .entry_key()
                .map(|key| vec![format!("{key}.default")])
                .unwrap_or_default(),
            None => self.kit_entries.get(piece).cloned().unwrap_or_default(),
        };
        let skinned = kind.is_some() || matches!(piece, "residents" | "ambient");
        PartSpec {
            name: piece.to_owned(),
            entries,
            material: true,
            pipelines: vec![if skinned { "skinned" } else { "static" }],
            derived: Vec::new(),
        }
    }

    /// The load plan for `client` with the selected character's figure and worn entries
    /// `viewer` and spawn area `spawn` (None while unknown: every area is then `T4`), decoding
    /// entries from `closures`.
    #[must_use]
    pub fn plan(
        &self,
        client: Client,
        viewer: &[String],
        spawn: Option<u32>,
        closures: Closures,
    ) -> LoadPlan {
        let mut plan = PlanBuilder::new(closures);
        // T0: the humanoid figure and the selected look.
        plan.part(&self.piece(Kind::Ranger.name()), Tier::Picker);
        plan.part(
            &PartSpec {
                name: "viewer".to_owned(),
                entries: viewer.to_vec(),
                material: true,
                pipelines: vec!["skinned"],
                derived: Vec::new(),
            },
            Tier::Picker,
        );
        // T1: derived work, the static world and the spawn area's entry-holding inn.
        for (work, needs) in client.derived_work() {
            let needs: Vec<String> = needs
                .iter()
                .map(|need| format!("{}:{need}", NodeKind::Derived.prefix()))
                .collect();
            plan.node(NodeKind::Derived, work, Tier::Entry, &needs);
        }
        for part in client.world_parts() {
            plan.part(&part, Tier::Entry);
        }
        // A placed kit is part of the entry's surroundings when it stands near the spawn area,
        // a neighbour's when near one of those, else the rest; one whose placements are not
        // known stays with the entry.
        let neighbours = spawn.map(|id| self.neighbours(id)).unwrap_or_default();
        for kit in &self.placed_kits {
            let tier = match self.kit_areas.get(kit) {
                None => Tier::Entry,
                Some(near) if spawn.is_some_and(|area| near.contains(&area)) => Tier::Entry,
                Some(near) if neighbours.iter().any(|area| near.contains(area)) => Tier::Neighbours,
                Some(_) => Tier::Rest,
            };
            plan.part(
                &PartSpec {
                    name: format!("kit:{kit}"),
                    entries: Vec::new(),
                    material: true,
                    pipelines: vec!["batched"],
                    derived: Vec::new(),
                },
                tier,
            );
        }
        let area = |plan: &mut PlanBuilder, id: u32, tier: Tier| {
            let parts: Vec<String> = self
                .pieces(id)
                .iter()
                .map(|piece| {
                    // Only the inn holds Enter World, and only in its own area (#395).
                    let at = if piece == "inn" && Some(id) == spawn {
                        Tier::Entry
                    } else {
                        tier
                    };
                    plan.part(&self.piece(piece), at)
                })
                .collect();
            plan.node(NodeKind::Area, &id.to_string(), tier, &parts);
        };
        if let Some(spawn) = spawn {
            area(&mut plan, spawn, Tier::Spawn);
            for id in self.neighbours(spawn) {
                area(&mut plan, id, Tier::Neighbours);
            }
        }
        for id in self.areas.iter().map(|area| area.id) {
            area(&mut plan, id, Tier::Rest);
        }
        for piece in &self.all_pieces {
            plan.part(&self.piece(piece), Tier::Rest);
        }
        // Every other entry of the figure and equipment releases: what the world's humanoids may
        // wear, which the plan does not attribute to anyone.
        let wardrobe = plan.undecoded_entries();
        if !wardrobe.is_empty() {
            plan.part(
                &PartSpec {
                    name: "wardrobe".to_owned(),
                    entries: wardrobe,
                    material: true,
                    pipelines: vec!["skinned"],
                    derived: Vec::new(),
                },
                Tier::Rest,
            );
        }
        plan.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_graph::NodeKind;

    fn art() -> ZoneArt {
        ZoneArt::greyhaven(&mmorpg_scenery::greyhaven_vale_scenery())
    }

    fn outpost(art: &ZoneArt) -> u32 {
        art.areas
            .iter()
            .find(|area| area.name == "Greyhaven Outpost")
            .expect("the Outpost")
            .id
    }

    /// The Outpost spawn's entry tiers hold the viewer figure's closure, the inn kit and
    /// their materials and pipelines; every node is listed once, after what it needs.
    #[test]
    fn the_outpost_spawn_enters_with_the_viewer_and_the_inn() {
        mmorpg_greyhaven::install();
        let art = art();
        let spawn = outpost(&art);
        assert_eq!(art.inn_area, Some(spawn), "the inn stands in the Outpost");
        let viewer = vec!["humanoid.body.male.default".to_owned()];
        let closures: Closures = [(
            "humanoid.body.male.default".to_owned(),
            vec![
                "characters/humanoid.body.male/humanoid.body.male.default.gltf".to_owned(),
                "characters/humanoid.body.male/tex-1.ktx2".to_owned(),
            ],
        )]
        .into_iter()
        .collect();
        let plan = art.plan(Client::WebGl2, &viewer, Some(spawn), closures);
        let entry: BTreeSet<&str> = plan
            .through(Tier::Entry)
            .map(|node| node.id.as_str())
            .collect();
        for node in [
            "file:characters/humanoid.body.male/humanoid.body.male.default.gltf",
            "file:characters/humanoid.body.male/tex-1.ktx2",
            "decoded:humanoid.body.male.default",
            "part:viewer",
            "part:Ranger",
            "part:inn",
            "material:inn",
            "upload:inn",
            "pipeline:static",
            "pipeline:skinned",
            "derived:scenery-build",
            "derived:physics-prewarm",
            "part:terrain",
        ] {
            assert!(entry.contains(node), "T1 lacks {node}");
        }
        assert_eq!(
            plan.get("part:viewer").map(|node| node.tier),
            Some(Tier::Picker)
        );
        assert_eq!(
            plan.get(&format!("area:{spawn}")).map(|node| node.tier),
            Some(Tier::Spawn)
        );
        // The Outpost's creature art waits for the spawn area, not entry.
        let ids: Vec<&str> = plan.nodes().iter().map(|node| node.id.as_str()).collect();
        let unique: BTreeSet<&str> = ids.iter().copied().collect();
        assert_eq!(ids.len(), unique.len(), "a node listed twice");
        for (at, node) in plan.nodes().iter().enumerate() {
            assert!(node.deps.iter().all(|&dep| dep < at));
            assert!(
                node.deps
                    .iter()
                    .all(|&dep| plan.nodes()[dep].tier <= node.tier)
            );
        }
        // Every area is planned, each piece once.
        assert_eq!(
            plan.nodes()
                .iter()
                .filter(|node| node.kind == NodeKind::Area)
                .count(),
            art.areas.len()
        );
        for piece in &art.all_pieces {
            assert!(
                plan.get(&format!("part:{piece}")).is_some(),
                "{piece} unplanned"
            );
        }
    }

    /// The same inputs make the same plan, and the native client's derived work differs.
    #[test]
    fn plans_are_deterministic_per_client() {
        mmorpg_greyhaven::install();
        let art = art();
        let spawn = Some(outpost(&art));
        let plan = |client| art.plan(client, &[], spawn, Closures::new());
        assert_eq!(plan(Client::WebGl2), plan(Client::WebGl2));
        assert!(plan(Client::Native).get("derived:first-view").is_some());
        assert!(plan(Client::WebGpu).get("derived:first-view").is_none());
    }

    /// A placed kit standing in the spawn area is the entry's (`T1`, Enter World waits for it,
    /// #1811); one standing far from it and its neighbours streams in with the rest.
    #[test]
    fn placed_kits_are_tiered_by_where_they_stand() {
        mmorpg_greyhaven::install();
        let mut art = art();
        let spawn = outpost(&art);
        let home = art.area(spawn).expect("the Outpost").clone();
        let metres = |units: i32| units as f32 / mmorpg_core::UNITS_PER_METRE as f32;
        let at = |x: i32, z: i32| {
            let mut model = [0.; 16];
            model[12] = metres(x);
            model[14] = metres(z);
            model
        };
        let centre = at(
            (home.min_xz[0] + home.max_xz[0]) / 2,
            (home.min_xz[1] + home.max_xz[1]) / 2,
        );
        let far_area = art
            .areas
            .iter()
            .filter(|area| area.id != spawn)
            .filter(|area| art.neighbours(spawn).iter().all(|&near| near != area.id))
            .max_by_key(|area| {
                (area.min_xz[0] - home.min_xz[0]).abs() + (area.min_xz[1] - home.min_xz[1]).abs()
            })
            .expect("a far area")
            .clone();
        let far = at(far_area.min_xz[0] + 10, far_area.min_xz[1] + 10);
        let grounds: Vec<AreaGround> = art
            .areas
            .iter()
            .map(|area| AreaGround {
                id: area.id,
                min_xz: area.min_xz,
                max_xz: area.max_xz,
            })
            .collect();
        art.place_kits(
            &grounds,
            [("crag", &[centre][..]), ("climbing", &[far][..])],
        );
        assert_eq!(art.entry_kits(spawn), vec!["crag"]);
        let plan = art.plan(Client::WebGl2, &[], Some(spawn), Closures::new());
        assert_eq!(
            plan.get("part:kit:crag").map(|node| node.tier),
            Some(Tier::Entry)
        );
        assert_eq!(
            plan.get("part:kit:climbing").map(|node| node.tier),
            Some(Tier::Rest)
        );
        // A kit whose placements are not known stays with the entry.
        assert_eq!(
            plan.get("part:kit:gather").map(|node| node.tier),
            Some(Tier::Entry)
        );
    }

    /// Each area's pieces start with the figure, list each piece once, and are pieces the
    /// browser knows; neighbours are other areas.
    #[test]
    fn area_pieces_are_known_pieces() {
        mmorpg_greyhaven::install();
        let art = art();
        let known: BTreeSet<&str> = art.all_pieces.iter().map(String::as_str).collect();
        for area in &art.areas {
            assert_eq!(area.pieces[0], "Ranger");
            let unique: BTreeSet<&str> = area.pieces.iter().map(String::as_str).collect();
            assert_eq!(unique.len(), area.pieces.len());
            assert!(unique.is_subset(&known), "{} lists {unique:?}", area.name);
            assert!(
                art.neighbours(area.id)
                    .iter()
                    .all(|&other| other != area.id)
            );
        }
        assert!(art.pieces(outpost(&art)).contains(&"outpost".to_owned()));
    }
}
