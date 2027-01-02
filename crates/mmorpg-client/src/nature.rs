//! Greyhaven's trees, rocks and bushes from the embedded `greyhaven-nature` bundle (#49), its
//! ladders, ropes and ivy from the embedded `climbing-kit` (#621) and the market square's wooden
//! props from the embedded `settlement-props` (#421, their PBR materials #53), imported once into
//! render-engine's mesh, texture and material data. The bundles' entries share one library and
//! one level selection ([`entries`], [`lods`]).
//!
//! Every level of every entry keeps its textures (mipmapped here, since the engine never
//! generates mipmaps), normal maps with MikkTSpace tangents, vertex colours and alpha masks.
//! A level cross-fading into the next ([`mmorpg_presentation::nature::Shown`]) draws its one
//! mesh and material with render-engine's per-instance dither fade (#1705, render-engine #277),
//! so the outgoing level dissolves away exactly where the incoming one dissolves in. A plant's
//! primitives know their [`Plant`]: how they move in the wind and whether they are leaves.
//!
//! A kit whose descriptor declares a layered surface (#732, `mmorpg_presentation::surface`)
//! has untextured pieces with a per-vertex surface mask instead. Each of its primitives becomes
//! limestone from the shared library, box-projected in the piece's frame with a normal map,
//! and two blended overlays on the same triangles, soil and then moss, whose vertex alphas
//! composite to the blend's weights; the vertex colours carry the cavity shade. Presentation
//! only.
use crate::bundled::Files;
use std::{
    collections::BTreeMap,
    mem,
    sync::{LazyLock, OnceLock},
};

use mmorpg_presentation::{
    foliage::PlantKind,
    lod::EntryLods,
    surface::{self, LayeredSurface},
    surface_detail::{self, KitSurfaceDetail},
};
use render_engine::{
    glam::{Mat4, Quat, Vec2, Vec3, Vec4},
    material::{AlphaMode, FoliageVolume, NormalMapSpace, Sampler, StandardMaterial, TextureData},
    mesh::MeshData,
};

/// The bundles' entries (`<key>` and `<key>/<variant>`) and resources, embedded by `build.rs`.
mod bundle {
    include!(concat!(env!("OUT_DIR"), "/nature_bundle.rs"));
}

mod descriptor {
    include!(concat!(env!("OUT_DIR"), "/nature_descriptor.rs"));
}

mod climbing_bundle {
    include!(concat!(env!("OUT_DIR"), "/climbing_bundle.rs"));
}

mod climbing_descriptor {
    include!(concat!(env!("OUT_DIR"), "/climbing_descriptor.rs"));
}

mod crag_bundle {
    include!(concat!(env!("OUT_DIR"), "/crag_bundle.rs"));
}

mod crag_descriptor {
    include!(concat!(env!("OUT_DIR"), "/crag_descriptor.rs"));
}

/// The shared tiling detail normal maps kits' `surfaceDetail` blocks name (#1745,
/// `mmorpg_presentation::surface_detail`), one swatch entry per map.
mod surface_detail_bundle {
    include!(concat!(env!("OUT_DIR"), "/surface_detail_bundle.rs"));
}

mod settlement_bundle {
    include!(concat!(env!("OUT_DIR"), "/settlement_bundle.rs"));
}

mod settlement_descriptor {
    include!(concat!(env!("OUT_DIR"), "/settlement_descriptor.rs"));
}

/// The Outpost building kit's modules, roof variants and resources, embedded by `build.rs`
/// (#420).
pub(crate) mod outpost_bundle {
    include!(concat!(env!("OUT_DIR"), "/outpost_bundle.rs"));
}

/// Greyhaven's authored fort, each piece with its levels of detail (#1742), embedded by
/// `build.rs`, and their descriptor.
pub(crate) mod fort_bundle {
    include!(concat!(env!("OUT_DIR"), "/fort_bundle.rs"));
}
mod fort_descriptor {
    include!(concat!(env!("OUT_DIR"), "/fort_descriptor.rs"));
}

/// The Outpost kit's wear masks entry, which no placement draws.
const OUTPOST_WEAR_MASKS: &str = "outpost.kit.wear-masks";

/// The kits drawn at one level with their textures (#753), after the bundles' entries in the
/// library: the Outpost kit's modules (`mmorpg_presentation::outpost_kit::parts`). The browser
/// draws them textured; baked into vertex colours their stone walls read flat. The authored
/// fort's pieces are a [`Source`] with levels of detail instead (#1742).
fn kit_entries() -> impl Iterator<Item = (&'static str, &'static str, Files)> {
    outpost_bundle::ENTRIES
        .iter()
        .filter(|(key, _)| *key != OUTPOST_WEAR_MASKS)
        .map(|&(key, path)| (key, path, outpost_bundle::files()))
}

mod gatherables_bundle {
    include!(concat!(env!("OUT_DIR"), "/gatherables_bundle.rs"));
}
mod gatherables_descriptor {
    include!(concat!(env!("OUT_DIR"), "/gatherables_descriptor.rs"));
}
/// Every ordinary placed kit of the shared inventory (#683), embedded by `build.rs` in
/// `mmorpg_presentation::world_dressing::placed_kits` order.
mod placed_kits {
    /// One embedded ordinary kit: its glTF entries, files and descriptor JSON.
    pub struct Kit {
        pub entries: &'static [(&'static str, &'static str)],
        pub files: fn() -> super::Files,
        pub descriptor: &'static str,
    }
    include!(concat!(env!("OUT_DIR"), "/placed_kits.rs"));
}

/// One embedded bundle: the entries the presentation places, its glTF entries and files.
struct Source {
    keys: &'static [&'static str],
    entries: &'static [(&'static str, &'static str)],
    files: fn() -> Files,
    /// The bundle's descriptor JSON, which may declare a layered surface.
    descriptor: &'static str,
}

impl Source {
    /// The bundle's files, read on first use in dev and test builds (#1326).
    fn files(&self) -> Files {
        (self.files)()
    }
}

/// Every embedded bundle: the ones with entries of their own, then each ordinary placed kit of the
/// shared inventory.
fn sources() -> &'static [Source] {
    static ALL: OnceLock<Vec<Source>> = OnceLock::new();
    static SETTLEMENT: LazyLock<Vec<&str>> =
        LazyLock::new(mmorpg_presentation::settlement_props::entries);
    // The workings kit's moving pieces, which the unit presenter places.
    static MOVING: LazyLock<Vec<&str>> = LazyLock::new(|| {
        mmorpg_presentation::units::workings::ENTRIES
            .iter()
            .map(|row| row.key)
            .collect()
    });
    ALL.get_or_init(|| {
        let kits = mmorpg_presentation::world_dressing::placed_kits();
        assert_eq!(
            kits.len(),
            placed_kits::KITS.len(),
            "build.rs embeds every placed kit"
        );
        [
            Source {
                keys: &mmorpg_presentation::world_dressing::GATHERABLE_ENTRIES,
                entries: gatherables_bundle::ENTRIES,
                files: gatherables_bundle::files,
                descriptor: gatherables_descriptor::DESCRIPTOR,
            },
            Source {
                keys: &mmorpg_presentation::nature::ENTRIES,
                entries: bundle::ENTRIES,
                files: bundle::files,
                descriptor: descriptor::DESCRIPTOR,
            },
            Source {
                keys: &mmorpg_presentation::climbing::ENTRIES,
                entries: climbing_bundle::ENTRIES,
                files: climbing_bundle::files,
                descriptor: climbing_descriptor::DESCRIPTOR,
            },
            Source {
                keys: &mmorpg_presentation::crag::OUTCROPS,
                entries: crag_bundle::ENTRIES,
                files: crag_bundle::files,
                descriptor: crag_descriptor::DESCRIPTOR,
            },
            Source {
                keys: &SETTLEMENT,
                entries: settlement_bundle::ENTRIES,
                files: settlement_bundle::files,
                descriptor: settlement_descriptor::DESCRIPTOR,
            },
            // The authored fort's pieces (#1742), each drawn where it stands.
            Source {
                keys: &mmorpg_presentation::outpost_kit::FORT_ENTRIES,
                entries: fort_bundle::ENTRIES,
                files: fort_bundle::files,
                descriptor: fort_descriptor::DESCRIPTOR,
            },
        ]
        .into_iter()
        .chain(
            kits.iter()
                .zip(placed_kits::KITS)
                .map(|(kit, embedded)| Source {
                    keys: &kit.entries,
                    entries: embedded.entries,
                    files: embedded.files,
                    descriptor: embedded.descriptor,
                }),
        )
        .chain(
            kits.iter()
                .zip(placed_kits::KITS)
                .filter(|(kit, _)| kit.owns(MOVING[0]))
                .map(|(_, embedded)| Source {
                    keys: &MOVING,
                    entries: embedded.entries,
                    files: embedded.files,
                    descriptor: embedded.descriptor,
                }),
        )
        .collect()
    })
}

/// The site paths of the images the library samples: a page decodes them on a worker (#1919).
#[cfg(mmorpg_provided_bundles)]
#[must_use]
pub fn site_textures() -> Vec<&'static str> {
    (sources().iter().map(Source::files))
        .chain([outpost_bundle::files(), surface_detail_bundle::files()])
        .flat_map(Files::site_textures)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The library's entries in library-index order: `sources`' keys, then the single-level kits'
/// (`<key>` and `<key>/<variant>`, [`kit_entries`]), which have no [`lods`].
#[must_use]
pub fn entries() -> Vec<&'static str> {
    sources()
        .iter()
        .flat_map(|source| source.keys.iter().copied())
        .chain(kit_entries().map(|(key, _, _)| key))
        .collect()
}

/// The library index of single-level kit entry `key`, drawn at level 0.
#[must_use]
pub fn kit_entry(key: &str) -> Option<usize> {
    let bundled: usize = sources().iter().map(|source| source.keys.len()).sum();
    kit_entries()
        .position(|(entry, _, _)| entry == key)
        .map(|index| bundled + index)
}

/// The library index of each moving piece of the workings kit, by
/// `mmorpg_presentation::units::workings::Entry::index`.
#[must_use]
pub fn moving_pieces() -> &'static [usize] {
    static PIECES: LazyLock<Vec<usize>> = LazyLock::new(|| {
        let library = entries();
        mmorpg_presentation::units::workings::ENTRIES
            .iter()
            .map(|row| {
                library
                    .iter()
                    .position(|entry| *entry == row.key)
                    .expect("the workings kit has every moving piece")
            })
            .collect()
    });
    &PIECES
}

/// Every entry's levels of detail from the embedded descriptors.
#[must_use]
pub fn lods() -> Vec<EntryLods> {
    sources()
        .iter()
        .flat_map(|source| {
            // Compared, not matched: a constant pattern of a descriptor this long exceeds the
            // compiler's limit (the crag kit's, since it lists its collision pieces).
            let lods = if source.descriptor == crag_descriptor::DESCRIPTOR {
                mmorpg_presentation::crag::descriptor_lods
            } else if source.descriptor == settlement_descriptor::DESCRIPTOR {
                mmorpg_presentation::settlement_props::descriptor_lods
            } else {
                mmorpg_presentation::nature::descriptor_lods
            };
            lods(source.descriptor).unwrap_or_else(|error| {
                panic!("the descriptor of {} is valid: {error}", source.keys[0])
            })
        })
        .collect()
}

/// Which textures a primitive's material samples, by index into [`Library::textures`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Textures {
    pub base_color: Option<usize>,
    pub normal: Option<usize>,
    pub metallic_roughness: Option<usize>,
    /// A level baked from full detail's occlusion map (#1791): read only beside an
    /// object-space normal map ([`Part::material`]'s `normal_map_space`), the bake's.
    pub occlusion: Option<usize>,
    /// The kit's detail normal map for its material (#1745), with its repeat and fade.
    pub detail_normal: Option<DetailSlot>,
}

/// A detail normal map (render-engine `DetailNormal`) by index into [`Library::textures`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetailSlot {
    pub texture: usize,
    /// Repeats per unit of `TEXCOORD_0`: the entry's own (`KitSurfaceDetail::uv_scale`).
    pub uv_scale: f32,
    pub strength: f32,
    pub fade_start: f32,
    pub fade_end: f32,
}

/// One primitive of one level, in the entry frame.
pub struct Part {
    pub mesh: MeshData,
    /// The kit's wind weights (`COLOR_1`: red branch, green leaf flutter, blue phase; the
    /// old-growth kit's convention, asset-tooling#974), empty without them.
    pub wind_weights: Vec<Vec4>,
    /// The plant it belongs to, if its entry is one (#1705).
    pub plant: Option<Plant>,
    /// The material without its textures, which [`Part::textures`] names.
    pub material: StandardMaterial,
    pub textures: Textures,
    /// A layered surface's blended overlay (#732): drawn over its level's limestone only while
    /// the level is settled, never through a dissolve copy.
    pub overlay: bool,
    /// How its tree's or bush's crown shades it (render-engine #342, #1791, [`crown_of`]): the
    /// leaves, a canopy core and an impostor take the whole crown, the wood inside only its
    /// interior shade; `None` outside a crowned entry.
    pub crown: Option<FoliageVolume>,
}

/// How a plant's primitive moves in the wind and takes the light (#1705,
/// `mmorpg_presentation::foliage`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plant {
    pub kind: PlantKind,
    /// The plant's height over its origin in metres (its level's tallest vertex).
    pub height: f32,
    /// A leaf or blade card (masked or double-sided), not bark: it flutters and lets light
    /// through.
    pub leaves: bool,
    /// Its normals are authored (bent up or out of the plant) rather than its faces': kept on
    /// back faces, they shade both sides alike (render-engine `BackFaceNormals::Keep`).
    pub bent_normals: bool,
    /// Its mesh's colours are the kit's wind weights ([`Part::wind_weights`]).
    pub vertex_weights: bool,
}

/// Whether `mesh`'s vertex normals stray from its faces' (on average more than about 18°):
/// authored foliage normals rather than flat cards'.
fn bent_normals(mesh: &MeshData) -> bool {
    let (mut sum, mut count) = (0.0_f32, 0_u32);
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| mesh.positions[i as usize]);
        let face = (b - a).cross(c - a).normalize_or_zero();
        if face == Vec3::ZERO {
            continue;
        }
        for &i in triangle {
            sum += mesh.normals[i as usize].dot(face).abs();
            count += 1;
        }
    }
    count > 0 && sum / (count as f32) < 0.95
}

/// Marks a plant entry's primitives (`parts` of one level of library entry `entry`) with their
/// [`Plant`]; a kit's `COLOR_1` wind weights replace the vertex colours, which become data.
fn mark_plant(entry: usize, parts: &mut [Part]) {
    static KEYS: OnceLock<Vec<&'static str>> = OnceLock::new();
    let Some(kind) = KEYS
        .get_or_init(entries)
        .get(entry)
        .and_then(|key| mmorpg_presentation::foliage::plant_kind(key))
    else {
        return;
    };
    let height = parts
        .iter()
        .flat_map(|part| part.mesh.positions.iter())
        .fold(0.1_f32, |top, p| top.max(p.y));
    for part in parts {
        let vertex_weights = part.wind_weights.len() == part.mesh.positions.len();
        if vertex_weights {
            part.mesh.colors = mem::take(&mut part.wind_weights);
        }
        let leaves =
            part.material.double_sided || !matches!(part.material.alpha_mode, AlphaMode::Opaque);
        part.plant = Some(Plant {
            kind,
            height,
            leaves,
            bent_normals: leaves && part.material.double_sided && bent_normals(&part.mesh),
            vertex_weights,
        });
    }
}

/// Every entry level's primitives and their shared textures.
pub struct Library {
    pub textures: Vec<TextureData>,
    /// Per [`entries`] index, per level (as [`lods`] orders them), the primitives.
    pub levels: Vec<Vec<Vec<Part>>>,
}

include!(concat!(env!("OUT_DIR"), "/motion_nodes.rs"));

struct LevelSource {
    path: &'static str,
    files: Files,
    source: Option<usize>,
    node: Option<usize>,
    training_part: bool,
}

struct Catalog {
    levels: Vec<Vec<LevelSource>>,
    /// First separately drawn moving piece for each entry.
    first_mover: Vec<Option<usize>>,
    motions: Vec<OnceLock<Vec<Mover>>>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let lods = lods();
        let mut levels: Vec<Vec<LevelSource>> = Vec::new();
        for (index, source) in sources().iter().enumerate() {
            for &entry in source.keys {
                let mut pieces = Vec::new();
                if let Some(record) = lods.iter().find(|lod| lod.entry == entry) {
                    for (variant, _) in &record.levels {
                        let key = if variant == "default" {
                            entry.to_owned()
                        } else {
                            format!("{entry}/{variant}")
                        };
                        let (_, path) = source
                            .entries
                            .iter()
                            .find(|(name, _)| *name == key)
                            .expect("a listed level");
                        pieces.push(LevelSource {
                            path,
                            files: source.files(),
                            source: Some(index),
                            node: None,
                            training_part: entry
                                == mmorpg_presentation::settlement_props::SCARECROW,
                        });
                    }
                }
                levels.push(pieces);
            }
        }
        levels.extend(kit_entries().map(|(_, path, files)| {
            vec![LevelSource {
                path,
                files,
                source: None,
                node: None,
                training_part: false,
            }]
        }));
        let mut first_mover = vec![None; levels.len()];
        for (entry, key) in entries().iter().enumerate() {
            if let Some((_, nodes)) = MOTION_NODES.iter().find(|(name, _)| name == key) {
                first_mover[entry] = Some(levels.len());
                for &node in *nodes {
                    let level = &levels[entry][0];
                    levels.push(vec![LevelSource {
                        path: level.path,
                        files: level.files,
                        source: level.source,
                        node: Some(node),
                        training_part: level.training_part,
                    }]);
                }
            }
        }
        Catalog {
            motions: (0..first_mover.len()).map(|_| OnceLock::new()).collect(),
            levels,
            first_mover,
        }
    })
}

pub(crate) fn is_training_part(entry: usize, level: usize) -> bool {
    catalog().levels[entry][level].training_part
}

/// Whether library entry `entry` passes `test`, asked of every entry once and kept in `cache`.
fn flagged(cache: &OnceLock<Vec<bool>>, entry: usize, test: fn(&str) -> bool) -> bool {
    let flags = cache.get_or_init(|| entries().into_iter().map(test).collect());
    flags.get(entry).copied().unwrap_or(false)
}

/// Whether library entry `entry` is one of the authored fort's pieces (#1742,
/// `mmorpg_presentation::outpost_kit::FORT_ENTRIES`), whose coarsest level is their shadow and
/// reflection proxy.
pub(crate) fn is_fort(entry: usize) -> bool {
    static FORT: OnceLock<Vec<bool>> = OnceLock::new();
    flagged(&FORT, entry, mmorpg_presentation::outpost_kit::is_fort)
}

/// Whether library entry `entry` is the meadow kit's grass or flower cards
/// (`mmorpg_presentation::foliage::PlantKind::Grass`), which review can leave out (#1719).
pub(crate) fn is_grass(entry: usize) -> bool {
    static GRASS: OnceLock<Vec<bool>> = OnceLock::new();
    flagged(&GRASS, entry, |key| {
        mmorpg_presentation::foliage::plant_kind(key)
            == Some(mmorpg_presentation::foliage::PlantKind::Grass)
    })
}

/// Whether library entry `entry` is a meadow or old-growth kit piece, the ground cover an area's
/// art pass places (#1737, #1750), which review can leave out in a rectangle.
pub(crate) fn is_ground_cover(entry: usize) -> bool {
    static COVER: OnceLock<Vec<bool>> = OnceLock::new();
    flagged(&COVER, entry, |key| {
        key.starts_with("greyhaven-meadow.kit.") || key.starts_with("greyhaven-old-growth.kit.")
    })
}

pub(crate) fn level_count(entry: usize) -> usize {
    catalog().levels.get(entry).map_or(0, Vec::len)
}

/// The textures shared across decoded levels, with each kit's optional layered surface and
/// surface detail.
#[derive(Default)]
pub struct Decoder {
    textures: TextureSet,
    layered: BTreeMap<usize, Option<Layered>>,
    detail: BTreeMap<usize, Option<KitSurfaceDetail>>,
    /// Each `surface-detail` map's texture, by its swatch entry key.
    detail_maps: BTreeMap<String, usize>,
    /// Each entry's crown once fitted ([`crown_of`]), `None` for an entry without.
    crowns: BTreeMap<usize, Option<FoliageVolume>>,
}

impl Decoder {
    pub(crate) fn textures(&self) -> &[TextureData] {
        &self.textures.data
    }

    /// Decodes the next texture `level` samples that is not at hand yet, so a page takes a frame for
    /// each instead of one for a whole level's (#1919). False once its own files give none:
    /// [`Self::level`] then makes its parts.
    pub(crate) fn texture_ahead(&mut self, entry: usize, level: usize) -> bool {
        let Some(piece) = (catalog().levels.get(entry)).and_then(|levels| levels.get(level)) else {
            return false;
        };
        crate::bundled::whole(|| {
            if !piece.files.ready(piece.path) {
                return false;
            }
            let layered = (piece.source).and_then(|index| self.layered.get(&index)?.as_ref());
            let before = self.textures.data.len();
            let gltf = parse(piece.path, piece.files);
            gltf.meshes()
                .flat_map(|mesh| mesh.primitives())
                .any(|primitive| {
                    // A masked primitive draws with its library's textures instead.
                    if layered.is_some_and(|layered| layered.mask(&primitive).is_some()) {
                        return false;
                    }
                    maps(&primitive.material()).into_iter().any(|(map, srgb)| {
                        slot(&mut self.textures, piece.files, piece.path, map, srgb);
                        self.textures.data.len() > before
                    })
                })
        })
        .unwrap_or(false)
    }

    pub fn level(&mut self, entry: usize, level: usize) -> Option<Vec<Part>> {
        let piece = catalog().levels.get(entry)?.get(level)?;
        static KEYS: OnceLock<Vec<&'static str>> = OnceLock::new();
        // Every level of a tree or bush shades by the one crown fitted to its full detail's
        // leaves ([`crown_of`]), so a level switch keeps the crown's light. A page fetches that
        // level's glTF for it (not its buffers or textures), asked with the level's own files.
        let full = &catalog().levels[entry][0];
        let crowned = piece.node.is_none()
            && mmorpg_presentation::foliage::has_crown(KEYS.get_or_init(entries)[entry]);
        crate::bundled::whole(|| {
            let ready = piece.files.ready(piece.path);
            let crown_ready =
                !crowned || self.crowns.contains_key(&entry) || full.files.file_ready(full.path);
            if !(ready && crown_ready) {
                return Vec::new();
            }
            let mut layered = None;
            if let Some(index) = piece.source {
                if !self.layered.contains_key(&index) {
                    let source = &sources()[index];
                    let surface = LayeredSurface::from_descriptor(source.descriptor)
                        .expect("a valid surface");
                    if let Some(surface) = &surface {
                        let (_, path) = source
                            .entries
                            .iter()
                            .find(|(key, _)| *key == surface.library)
                            .expect("listed surface library");
                        if !piece.files.ready(path) {
                            return Vec::new();
                        }
                    }
                    self.layered.insert(
                        index,
                        surface.map(|s| Layered::import(s, source, &mut self.textures)),
                    );
                }
                layered = self.layered[&index].as_ref();
            }
            let detail = match piece.source {
                Some(index) => self
                    .detail
                    .entry(index)
                    .or_insert_with(|| {
                        KitSurfaceDetail::from_descriptor(sources()[index].descriptor)
                            .expect("a valid surfaceDetail block")
                            .map(|detail| {
                                detail.in_look(mmorpg_presentation::look::Look::greyhaven())
                            })
                    })
                    .as_ref(),
                None => None,
            };
            if let Some(detail) = detail {
                for key in detail.maps() {
                    if self.detail_maps.contains_key(key) {
                        continue;
                    }
                    let Some(texture) = detail_map(key, &mut self.textures) else {
                        return Vec::new();
                    };
                    self.detail_maps.insert(key.to_owned(), texture);
                }
            }
            let detail = detail.map(|detail| SurfaceInput {
                detail,
                entry: KEYS.get_or_init(entries)[entry],
                maps: &self.detail_maps,
            });
            let crown = *self
                .crowns
                .entry(entry)
                .or_insert_with(|| crowned.then(|| crown_of(full.path, full.files)).flatten());
            let mut parts = import(
                piece.path,
                piece.files,
                &mut self.textures,
                layered,
                detail.as_ref(),
                piece.node,
                crown,
            );
            mark_plant(entry, &mut parts);
            parts
        })
    }
}

/// The crown of a tree or bush (render-engine #342, #1791): the ellipsoid inscribed in the box
/// round its full-detail level's cut-out cards at `path`, in the entry frame. The nature and
/// old-growth kits declare no crowns (asset-tooling #1023 declares them for the newer tree
/// kits), so it is fitted as render-engine's vegetation benchmark fits one for a kit without
/// (`render_engine_kits::presets::Plant::with_crown`). From the glTF's accessor bounds alone;
/// `None` without cards.
fn crown_of(path: &str, files: Files) -> Option<FoliageVolume> {
    let gltf = parse(path, files);
    let scene = gltf.default_scene().or_else(|| gltf.scenes().next())?;
    let point = |value: &serde_json::Value| -> Option<Vec3> {
        Some(Vec3::new(
            value[0].as_f64()? as f32,
            value[1].as_f64()? as f32,
            value[2].as_f64()? as f32,
        ))
    };
    let mut bounds: Option<(Vec3, Vec3)> = None;
    let mut stack: Vec<(gltf::Node<'_>, Mat4)> =
        scene.nodes().map(|node| (node, Mat4::IDENTITY)).collect();
    while let Some((node, parent)) = stack.pop() {
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|child| (child, world)));
        for primitive in node.mesh().iter().flat_map(gltf::Mesh::primitives) {
            if primitive.material().alpha_mode() == gltf::material::AlphaMode::Opaque {
                continue;
            }
            let Some(positions) = primitive.get(&gltf::Semantic::Positions) else {
                continue;
            };
            let (Some(min), Some(max)) = (
                positions.min().as_ref().and_then(point),
                positions.max().as_ref().and_then(point),
            ) else {
                continue;
            };
            for corner in 0..8 {
                let pick =
                    |bit: u32, low: f32, high: f32| if corner & bit == 0 { low } else { high };
                let p = world.transform_point3(Vec3::new(
                    pick(1, min.x, max.x),
                    pick(2, min.y, max.y),
                    pick(4, min.z, max.z),
                ));
                bounds = Some(bounds.map_or((p, p), |(low, high)| (low.min(p), high.max(p))));
            }
        }
    }
    bounds.map(|(min, max)| FoliageVolume::from_bounds(min, max))
}

/// How a crown shades a part (render-engine `render_engine_kits::presets::foliage`, #1791): the
/// leaf mass (cut-out cards, an impostor, a canopy core) takes the whole crown, the wood within
/// its interior shade alone, keeping its own normals and no leaf sheen.
fn crown_for(crown: FoliageVolume, leaf_mass: bool) -> FoliageVolume {
    if leaf_mass {
        crown
    } else {
        FoliageVolume {
            near_share: 0.,
            far_share: 0.,
            sheen: Vec3::ZERO,
            ..crown
        }
    }
}

/// The four nearest distinct missing levels for one browser frame. Equal distances keep
/// catalog order. Fixed storage avoids allocating or sorting the zone's placements.
#[derive(Default)]
pub struct NearestLevels {
    levels: [Option<((usize, usize), f32)>; 4],
}

impl NearestLevels {
    pub fn consider(&mut self, key: (usize, usize), distance_squared: f32) {
        if let Some(position) = self
            .levels
            .iter()
            .position(|slot| slot.is_some_and(|(existing, _)| existing == key))
        {
            if self.levels[position].is_some_and(|(_, distance)| distance <= distance_squared) {
                return;
            }
            self.levels[position..].rotate_left(1);
            self.levels[3] = None;
        }
        let rank = (distance_squared, key);
        if let Some(position) = self
            .levels
            .iter()
            .position(|slot| slot.is_none_or(|(other, distance)| rank < (distance, other)))
        {
            self.levels[position..].rotate_right(1);
            self.levels[position] = Some((key, distance_squared));
        }
    }

    pub fn keys(self) -> impl Iterator<Item = (usize, usize)> {
        self.levels.into_iter().flatten().map(|(key, _)| key)
    }
}

/// The complete library for a client that holds its files.
pub fn library() -> &'static Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let mut decoder = Decoder::default();
        let levels = catalog()
            .levels
            .iter()
            .enumerate()
            .map(|(entry, parts)| {
                (0..parts.len())
                    .map(|level| {
                        decoder
                            .level(entry, level)
                            .expect("native client holds its files")
                    })
                    .collect()
            })
            .collect();
        Library {
            textures: decoder.textures.data,
            levels,
        }
    })
}

/// A node one of an entry's looping clips turns (#891): a mill wheel, sails, a sign, a vane.
/// It draws as its own library piece, posed in the entry's frame each frame. Presentation only.
pub struct Mover {
    /// The piece's library index, drawn at level 0.
    pub piece: usize,
    node: usize,
    /// Its parent's frame in the entry, and its rest translation and scale.
    parent: Mat4,
    translation: Vec3,
    scale: Vec3,
    /// The clip's key times in seconds and rotations, interpolated linearly.
    times: Vec<f32>,
    rotations: Vec<Quat>,
}

impl Mover {
    /// The piece's frame in the entry at `seconds` on the presentation clock, looping.
    #[must_use]
    pub fn pose(&self, seconds: f64) -> Mat4 {
        let rotation = match (self.times.first(), self.times.last()) {
            (Some(&first), Some(&last)) if last > first => {
                let t = first + seconds.rem_euclid(f64::from(last - first)) as f32;
                let next = self
                    .times
                    .partition_point(|&time| time <= t)
                    .clamp(1, self.times.len() - 1);
                let (a, b) = (self.times[next - 1], self.times[next]);
                let s = ((t - a) / (b - a)).clamp(0., 1.);
                self.rotations[next - 1].slerp(self.rotations[next], s)
            }
            _ => self.rotations.first().copied().unwrap_or(Quat::IDENTITY),
        };
        self.parent * Mat4::from_scale_rotation_translation(self.scale, rotation, self.translation)
    }
}

/// Per [`entries`] index, the nodes its clips turn; their pieces follow every entry in the
/// library, in this order. Read from the glTFs alone, without importing the library.
pub fn movers_for(entry: usize) -> &'static [Mover] {
    let catalog = catalog();
    let Some(first) = catalog.first_mover[entry] else {
        return &[];
    };
    let level = &catalog.levels[entry][0];
    if !level.files.available(level.path) {
        return &[];
    }
    catalog.motions[entry].get_or_init(|| {
        let mut movers = clips(level.path, level.files);
        for (i, mover) in movers.iter_mut().enumerate() {
            mover.piece = first + i;
        }
        movers
    })
}

#[cfg(test)]
fn movers() -> Vec<&'static [Mover]> {
    (0..catalog().first_mover.len()).map(movers_for).collect()
}

/// The rotation clips of the glTF at `path`, one [`Mover`] per node (its first clip), with
/// [`Mover::piece`] unset.
fn clips(path: &str, files: Files) -> Vec<Mover> {
    let gltf = parse(path, files);
    if gltf.animations().len() == 0 {
        return Vec::new();
    }
    let buffers = buffers(&gltf, path, files);
    let mut parents = BTreeMap::new();
    let mut stack: Vec<(gltf::Node<'_>, Mat4)> = gltf
        .default_scene()
        .or_else(|| gltf.scenes().next())
        .into_iter()
        .flat_map(|scene| scene.nodes())
        .map(|node| (node, Mat4::IDENTITY))
        .collect();
    while let Some((node, parent)) = stack.pop() {
        parents.insert(node.index(), parent);
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|child| (child, world)));
    }
    let mut movers: Vec<Mover> = Vec::new();
    for channel in gltf.animations().flat_map(|animation| animation.channels()) {
        let node = channel.target().node();
        if channel.target().property() != gltf::animation::Property::Rotation
            || movers.iter().any(|mover| mover.node == node.index())
        {
            continue;
        }
        let reader = channel.reader(|buffer| buffers.get(buffer.index()).copied());
        let (Some(times), Some(gltf::animation::util::ReadOutputs::Rotations(rotations))) =
            (reader.read_inputs(), reader.read_outputs())
        else {
            continue;
        };
        let (translation, _, scale) = node.transform().decomposed();
        movers.push(Mover {
            piece: 0,
            node: node.index(),
            parent: parents
                .get(&node.index())
                .copied()
                .unwrap_or(Mat4::IDENTITY),
            translation: Vec3::from(translation),
            scale: Vec3::from(scale),
            times: times.collect(),
            rotations: rotations.into_f32().map(Quat::from_array).collect(),
        });
    }
    movers
}

/// The external buffers of the bundle glTF at `path`.
fn buffers(gltf: &gltf::Gltf, path: &str, files: Files) -> Vec<&'static [u8]> {
    gltf.buffers()
        .map(|buffer| match buffer.source() {
            gltf::buffer::Source::Uri(uri) => file(files, &resolve(path, uri)),
            gltf::buffer::Source::Bin => panic!("nature entries use external buffers"),
        })
        .collect()
}

#[derive(Default)]
struct TextureSet {
    data: Vec<TextureData>,
    by_path: BTreeMap<(String, bool), usize>,
}

fn file(files: Files, path: &str) -> &'static [u8] {
    files
        .get(path)
        .unwrap_or_else(|| panic!("a bundle embeds {path}"))
}

/// Normalizes `base`'s directory joined with a relative `uri`.
pub(crate) fn resolve(base: &str, uri: &str) -> String {
    let mut parts: Vec<&str> = base.split('/').collect();
    parts.pop();
    for part in uri.split('/') {
        match part {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// A decoded PNG or JPEG with a box-filtered mip chain, or a KTX2 (Basis Universal) texture
/// transcoded to RGBA8 with its own mip chain, here or by a page's worker; colour textures are sRGB.
pub(crate) fn texture(bytes: &[u8], srgb: bool) -> TextureData {
    let format = if srgb {
        render_engine::wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        render_engine::wgpu::TextureFormat::Rgba8Unorm
    };
    if let Some((width, height, levels)) = crate::ground::decoded_mips(bytes).or_else(|| {
        crate::ground::is_ktx2(bytes).then(|| {
            crate::ground::transcode_ktx2(bytes, None).expect("a bundle KTX2 texture transcodes")
        })
    }) {
        return TextureData {
            width,
            height,
            format,
            levels,
            sampler: Sampler::default(),
        };
    }
    let image = image::load_from_memory(bytes)
        .expect("bundle textures are PNG, JPEG or KTX2")
        .to_rgba8();
    let (width, height) = image.dimensions();
    mipmapped(width, height, image.into_raw(), format)
}

/// RGBA8 texels `rgba` of a `width` × `height` image with a box-filtered mip chain.
pub(crate) fn mipmapped(
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    format: render_engine::wgpu::TextureFormat,
) -> TextureData {
    let mut levels = vec![rgba];
    let (mut w, mut h) = (width as usize, height as usize);
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let previous = levels.last().expect("level 0 exists");
        let mut next = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                for channel in 0..4 {
                    let mut sum = 0u32;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let sx = (x * 2 + dx).min(w - 1);
                        let sy = (y * 2 + dy).min(h - 1);
                        sum += u32::from(previous[(sy * w + sx) * 4 + channel]);
                    }
                    next[(y * nw + x) * 4 + channel] = ((sum + 2) / 4) as u8;
                }
            }
        }
        levels.push(next);
        (w, h) = (nw, nh);
    }
    TextureData {
        width,
        height,
        format,
        levels,
        sampler: Sampler::default(),
    }
}

/// The bundle glTF at `path`; KTX2 textures (`KHR_texture_basisu`) become core sources that
/// [`texture`] transcodes.
fn parse(path: &str, files: Files) -> gltf::Gltf {
    let mut json: serde_json::Value =
        serde_json::from_slice(file(files, path)).expect("a bundle entry is JSON");
    crate::ground::basisu_as_core(&mut json);
    gltf::Gltf::from_slice(&serde_json::to_vec(&json).expect("JSON serializes"))
        .expect("a bundle entry is valid glTF")
}

/// The [`TextureSet`] index of `info`'s image, imported once per path and colour space.
fn slot(
    textures: &mut TextureSet,
    files: Files,
    path: &str,
    info: Option<gltf::texture::Texture<'_>>,
    srgb: bool,
) -> Option<usize> {
    let info = info?;
    let gltf::image::Source::Uri { uri, .. } = info.source().source() else {
        return None;
    };
    let resolved = resolve(path, uri);
    Some(
        *textures
            .by_path
            .entry((resolved.clone(), srgb))
            .or_insert_with(|| {
                let bytes = file(files, &resolved);
                let decoded = files.take_decoded(&resolved);
                textures
                    .data
                    .push(texture(decoded.as_deref().unwrap_or(bytes), srgb));
                textures.data.len() - 1
            }),
    )
}

/// A layered kit's surface with its library's textures in the [`TextureSet`] (#732).
struct Layered {
    surface: LayeredSurface,
    thresholds: surface::Thresholds,
    /// The limestone's colour and normal map.
    limestone: Textures,
    moss: Option<usize>,
    soil: Option<usize>,
}

impl Layered {
    fn import(surface: LayeredSurface, source: &Source, textures: &mut TextureSet) -> Self {
        let path = source
            .entries
            .iter()
            .find(|(name, _)| *name == surface.library)
            .map(|(_, path)| *path)
            .unwrap_or_else(|| panic!("a layered bundle embeds {}", surface.library));
        let gltf = parse(path, source.files());
        let mut layer = |name: &str| {
            let material = gltf
                .materials()
                .find(|material| material.name() == Some(name))
                .unwrap_or_else(|| panic!("the surface library has {name}"));
            let pbr = material.pbr_metallic_roughness();
            Textures {
                base_color: slot(
                    textures,
                    source.files(),
                    path,
                    pbr.base_color_texture().map(|t| t.texture()),
                    true,
                ),
                normal: slot(
                    textures,
                    source.files(),
                    path,
                    material.normal_texture().map(|t| t.texture()),
                    false,
                ),
                metallic_roughness: None,
                occlusion: None,
                detail_normal: None,
            }
        };
        let limestone = layer(&surface.layers.limestone.material);
        let moss = layer(&surface.layers.moss.material).base_color;
        let soil = layer(&surface.layers.soil.material).base_color;
        Self {
            thresholds: surface.thresholds(surface::GREYHAVEN_WEATHERING),
            surface,
            limestone,
            moss,
            soil,
        }
    }

    /// The accessor of `primitive`'s layer mask, `None` for one drawn with its own material.
    fn mask<'a>(&self, primitive: &gltf::Primitive<'a>) -> Option<gltf::Accessor<'a>> {
        let name = self.surface.mask_attribute.trim_start_matches('_');
        primitive.get(&gltf::Semantic::Extras(name.to_owned()))
    }

    /// One layered primitive (positions, normals and indices in the entry frame, one mask per
    /// vertex) as its limestone part and its soil and moss overlays.
    fn parts(&self, data: &MeshData, mask: &[[f32; 4]], source: &StandardMaterial) -> Vec<Part> {
        // Each triangle projects along its normal's major axis; a vertex is split once per
        // axis its triangles use, so every projection stays continuous within it.
        let mut split: BTreeMap<(u32, usize), u32> = BTreeMap::new();
        let mut original = Vec::new();
        let mut axes = Vec::new();
        let mut indices = Vec::with_capacity(data.indices.len());
        for triangle in data.indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| data.positions[triangle[i] as usize]);
            let normal = (b - a).cross(c - a).abs();
            let axis = if normal.x >= normal.y && normal.x >= normal.z {
                0
            } else if normal.y >= normal.z {
                1
            } else {
                2
            };
            for &index in triangle {
                indices.push(*split.entry((index, axis)).or_insert_with(|| {
                    original.push(index as usize);
                    axes.push(axis);
                    (original.len() - 1) as u32
                }));
            }
        }
        let blends: Vec<surface::Blend> = original
            .iter()
            .map(|&i| surface::blend(mask.get(i).copied().unwrap_or_default(), self.thresholds))
            .collect();
        let mesh = |tile: f32, alpha: &dyn Fn(&surface::Blend) -> f32| {
            let mut mesh = MeshData {
                positions: original.iter().map(|&i| data.positions[i]).collect(),
                normals: original.iter().map(|&i| data.normals[i]).collect(),
                indices: indices.clone(),
                ..MeshData::default()
            };
            mesh.uvs = mesh
                .positions
                .iter()
                .zip(&axes)
                .map(|(p, axis)| {
                    let uv = match axis {
                        0 => Vec2::new(p.z, -p.y),
                        1 => Vec2::new(p.x, p.z),
                        _ => Vec2::new(p.x, -p.y),
                    };
                    uv / tile.max(1e-3)
                })
                .collect();
            mesh.colors = blends
                .iter()
                .map(|blend| Vec3::from(blend.shade).extend(alpha(blend)))
                .collect();
            mesh
        };
        let layers = &self.surface.layers;
        let mut limestone = mesh(layers.limestone.tile_metres, &|_| 1.);
        let normal = self
            .limestone
            .normal
            .filter(|_| limestone.generate_tangents().is_ok());
        let base = StandardMaterial {
            base_color: Vec4::ONE,
            alpha_mode: AlphaMode::Opaque,
            ..*source
        };
        let mut parts = vec![Part {
            mesh: limestone,
            wind_weights: Vec::new(),
            plant: None,
            material: base,
            textures: Textures {
                normal,
                ..self.limestone
            },
            overlay: false,
            crown: None,
        }];
        // Soil under moss: limestone, then soil at its alpha, then moss at its alpha.
        type Alpha = fn(&surface::Blend) -> f32;
        let soil: Alpha = |blend| blend.overlay_alphas().0;
        let moss: Alpha = |blend| blend.overlay_alphas().1;
        for (layer, texture, alpha) in [
            (&layers.soil, self.soil, soil),
            (&layers.moss, self.moss, moss),
        ] {
            if texture.is_none() || blends.iter().all(|blend| alpha(blend) < 1. / 255.) {
                continue;
            }
            let overlay = mesh(layer.tile_metres, &alpha);
            parts.push(Part {
                mesh: overlay,
                wind_weights: Vec::new(),
                plant: None,
                material: StandardMaterial {
                    alpha_mode: AlphaMode::Blend,
                    // Only the limestone casts the piece's shadow.
                    blend_shadow_alpha_cutoff: 1.,
                    double_sided: false,
                    ..base
                },
                textures: Textures {
                    base_color: texture,
                    ..Textures::default()
                },
                overlay: true,
                crown: None,
            });
        }
        parts
    }
}

/// One mask per vertex from `accessor` (normalized integers or floats).
fn read_mask<'a, 's, F>(accessor: gltf::Accessor<'a>, buffers: F) -> Vec<[f32; 4]>
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    use gltf::accessor::{DataType, Iter};
    match accessor.data_type() {
        DataType::U8 => Iter::<[u8; 4]>::new(accessor, buffers)
            .map(|values| values.map(|v| v.map(|c| f32::from(c) / 255.)).collect()),
        DataType::U16 => Iter::<[u16; 4]>::new(accessor, buffers)
            .map(|values| values.map(|v| v.map(|c| f32::from(c) / 65535.)).collect()),
        DataType::F32 => Iter::<[f32; 4]>::new(accessor, buffers).map(Iterator::collect),
        _ => None,
    }
    .unwrap_or_default()
}

/// A kit's surface detail (#1745) for one of its entries, with the maps' textures.
struct SurfaceInput<'a> {
    detail: &'a KitSurfaceDetail,
    entry: &'a str,
    maps: &'a BTreeMap<String, usize>,
}

impl SurfaceInput<'_> {
    /// Material `name`'s detail normal and moss, if the kit gives it any.
    fn of(&self, name: &str) -> (Option<DetailSlot>, Option<render_engine::material::Moss>) {
        use render_engine::material::{Channel, Moss, SurfaceMask};
        let Some(material) = self.detail.material(name) else {
            return (None, None);
        };
        let detail = material.detail_normal.as_ref().and_then(|map| {
            Some(DetailSlot {
                texture: *self.maps.get(&map.key)?,
                uv_scale: self.detail.uv_scale(self.entry, name)?,
                strength: map.strength,
                fade_start: map.fade_start,
                fade_end: map.fade_end,
            })
        });
        let moss = material.moss.map(|moss| Moss {
            color: Vec3::from(moss.color),
            perceptual_roughness: moss.perceptual_roughness,
            amount: moss.amount,
            facing: moss.facing,
            softness: moss.softness,
            flatten: moss.flatten,
            mask: match moss.mask {
                surface_detail::Mask::None => SurfaceMask::None,
                surface_detail::Mask::VertexColor(c) => SurfaceMask::VertexColor(
                    [Channel::R, Channel::G, Channel::B, Channel::A][usize::from(c)],
                ),
            },
        });
        (detail, moss)
    }
}

/// The texture of `surface-detail` map `key` (its swatch entry's normal texture), or `None`
/// while its files are still to come (a page asks for them, `crate::bundled`).
fn detail_map(key: &str, textures: &mut TextureSet) -> Option<usize> {
    let files = surface_detail_bundle::files();
    let (_, path) = surface_detail_bundle::ENTRIES
        .iter()
        .find(|(name, _)| *name == key)
        .unwrap_or_else(|| panic!("the {} bundle has {key}", surface_detail::BUNDLE));
    if !files.ready(path) {
        return None;
    }
    let gltf = parse(path, files);
    let normal = gltf
        .materials()
        .find_map(|material| material.normal_texture().map(|t| t.texture()));
    Some(
        slot(textures, files, path, normal, false)
            .unwrap_or_else(|| panic!("{key} has a normal texture")),
    )
}

/// Whether glTF `material` keeps its normal map in object space (`extras.normalMapSpace`, the
/// convention of asset-tooling's levels baked from full detail, asset-tooling #1024): RGB the
/// mesh's local normal, read through the instance's normal matrix without tangents
/// (render-engine #329), rather than glTF's tangent space.
pub(crate) fn object_space_normals(material: &gltf::Material<'_>) -> bool {
    material
        .extras()
        .as_ref()
        .and_then(|extras| serde_json::from_str::<serde_json::Value>(extras.get()).ok())
        .is_some_and(|extras| extras["normalMapSpace"] == "object")
}

/// The textures a part of `material` samples, each with whether it holds colour: base colour, normal,
/// metallic-roughness and, beside a normal map in object space, occlusion.
fn maps<'a>(material: &gltf::Material<'a>) -> [(Option<gltf::texture::Texture<'a>>, bool); 4] {
    let pbr = material.pbr_metallic_roughness();
    let occlusion = (material.occlusion_texture()).filter(|_| object_space_normals(material));
    [
        (pbr.base_color_texture().map(|t| t.texture()), true),
        (material.normal_texture().map(|t| t.texture()), false),
        (pbr.metallic_roughness_texture().map(|t| t.texture()), false),
        (occlusion.map(|t| t.texture()), false),
    ]
}

/// Every primitive of the bundle glTF at `path`, in its scene frame; a layered kit's masked
/// primitives as their limestone and overlays ([`Layered::parts`]); a material the kit's
/// surface detail names with its detail normal and moss (#1745). A node a clip turns is a
/// separate piece (#891, [`Mover`]): without `node` it is left out, with `node` only that
/// node's primitives are imported, in its own frame. A crowned entry's primitives take its
/// `crown` ([`crown_for`]).
fn import(
    path: &str,
    files: Files,
    textures: &mut TextureSet,
    layered: Option<&Layered>,
    surface: Option<&SurfaceInput<'_>>,
    node: Option<usize>,
    crown: Option<FoliageVolume>,
) -> Vec<Part> {
    let gltf = parse(path, files);
    let buffers = buffers(&gltf, path, files);
    let moving: BTreeMap<usize, ()> = gltf
        .animations()
        .flat_map(|animation| animation.channels())
        .map(|channel| (channel.target().node().index(), ()))
        .collect();
    let mut slot = |info: Option<gltf::texture::Texture<'_>>, srgb: bool| {
        slot(textures, files, path, info, srgb)
    };
    let scene = gltf
        .default_scene()
        .or_else(|| gltf.scenes().next())
        .expect("a nature entry has a scene");
    let mut parts = Vec::new();
    let mut stack: Vec<(gltf::Node<'_>, Mat4)> =
        scene.nodes().map(|node| (node, Mat4::IDENTITY)).collect();
    while let Some((current, parent)) = stack.pop() {
        let world = parent * Mat4::from_cols_array_2d(&current.transform().matrix());
        stack.extend(current.children().map(|child| (child, world)));
        let world = match node {
            None if moving.contains_key(&current.index()) => continue,
            None => world,
            Some(index) if index == current.index() => Mat4::IDENTITY,
            Some(_) => continue,
        };
        let Some(mesh) = current.mesh() else {
            continue;
        };
        let normal_matrix = world.inverse().transpose();
        for primitive in mesh.primitives() {
            let reader = primitive.reader(|buffer| buffers.get(buffer.index()).copied());
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let mut data = MeshData {
                positions: positions
                    .map(|p| world.transform_point3(Vec3::from(p)))
                    .collect(),
                ..MeshData::default()
            };
            data.normals = reader.read_normals().map_or_else(
                || vec![Vec3::Y; data.positions.len()],
                |normals| {
                    normals
                        .map(|n| {
                            normal_matrix
                                .transform_vector3(Vec3::from(n))
                                .normalize_or(Vec3::Y)
                        })
                        .collect()
                },
            );
            if let Some(uvs) = reader.read_tex_coords(0) {
                data.uvs = uvs.into_f32().map(Vec2::from).collect();
            }
            if let Some(colors) = reader.read_colors(0) {
                data.colors = colors.into_rgba_f32().map(Vec4::from).collect();
            }
            let wind_weights = reader
                .read_colors(1)
                .map(|colors| colors.into_rgba_f32().map(Vec4::from).collect())
                .unwrap_or_default();
            data.indices = reader.read_indices().map_or_else(
                || (0..data.positions.len() as u32).collect(),
                |indices| indices.into_u32().collect(),
            );
            let source = primitive.material();
            let pbr = source.pbr_metallic_roughness();
            let masked = layered.and_then(|layered| {
                Some((
                    layered,
                    read_mask(layered.mask(&primitive)?, |buffer| {
                        buffers.get(buffer.index()).copied()
                    }),
                ))
            });
            if let Some((layered, mask)) = masked {
                let material = StandardMaterial {
                    metallic: pbr.metallic_factor(),
                    perceptual_roughness: pbr.roughness_factor(),
                    double_sided: source.double_sided(),
                    ..StandardMaterial::default()
                };
                parts.extend(layered.parts(&data, &mask, &material));
                continue;
            }
            let (detail_normal, moss) = match (surface, source.name()) {
                (Some(surface), Some(name)) => surface.of(name),
                _ => (None, None),
            };
            // A level baked from full detail (#1791, asset-tooling #1024) keeps its normal map
            // in object space, with the bake's occlusion beside it.
            let object_space = object_space_normals(&source);
            let [base_color, normal, metallic_roughness, occlusion] =
                maps(&source).map(|(map, srgb)| slot(map, srgb));
            let textures = Textures {
                base_color,
                normal,
                metallic_roughness,
                occlusion,
                detail_normal,
            };
            if textures.normal.is_some() && !object_space && data.generate_tangents().is_err() {
                data.tangents.clear();
            }
            let material = StandardMaterial {
                base_color: Vec4::from(pbr.base_color_factor()),
                // An ember's glow (#891), at the brightness the world's glowing parts draw with.
                emissive: Vec3::from(source.emissive_factor()) * crate::graphics::EMISSIVE_NITS,
                metallic: pbr.metallic_factor(),
                perceptual_roughness: pbr.roughness_factor(),
                alpha_mode: match source.alpha_mode() {
                    gltf::material::AlphaMode::Mask => {
                        AlphaMode::Mask(source.alpha_cutoff().unwrap_or(0.5))
                    }
                    gltf::material::AlphaMode::Blend => AlphaMode::Blend,
                    gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
                },
                double_sided: source.double_sided(),
                moss,
                normal_map_space: if object_space {
                    NormalMapSpace::Object
                } else {
                    NormalMapSpace::Tangent
                },
                ..StandardMaterial::default()
            };
            // The leaf mass: cut-out cards and impostors, and the nature kit's opaque canopy
            // cores (`Leaves_Core`), its far levels' crown hull.
            let leaf_mass = !matches!(material.alpha_mode, AlphaMode::Opaque)
                || source.name().is_some_and(|name| name.starts_with("Leaves"));
            parts.push(Part {
                mesh: data,
                wind_weights,
                plant: None,
                material,
                textures,
                overlay: false,
                crown: crown.map(|crown| crown_for(crown, leaf_mass)),
            });
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_level_imports_with_its_textures() {
        let library = library();
        let lods = lods();
        let pieces: usize = movers().iter().map(|pieces| pieces.len()).sum();
        assert_eq!(entries().len() + pieces, library.levels.len());
        for (entry, levels) in entries().iter().zip(&library.levels) {
            // The single-level kits (#753) have no levels of detail.
            let expected = lods
                .iter()
                .find(|lods| lods.entry == *entry)
                .map_or(1, |lods| lods.levels.len());
            assert_eq!(levels.len(), expected, "{entry}");
            for parts in levels {
                assert!(!parts.is_empty(), "{entry}");
                assert!(
                    parts.iter().all(|part| part.textures.base_color.is_none()
                        || part.mesh.uvs.len() == part.mesh.positions.len()),
                    "{entry}"
                );
            }
        }
        assert!(library.textures.iter().all(|t| t.levels.len() > 1));
    }

    /// A tree shades by one crown fitted round its full-detail leaf cards at every level
    /// (#1791): in its upper part, its leaves, canopy core and impostor taking the whole crown
    /// and its bark only the interior shade. A rock has none.
    #[test]
    fn a_tree_shades_every_level_by_one_crown_round_its_leaves() {
        let library = library();
        let keys = entries();
        let entry = |key: &str| keys.iter().position(|k| *k == key).unwrap();
        let levels = &library.levels[entry("greyhaven.nature.tree.broadleaf")];
        let crown = levels[0]
            .iter()
            .find(|part| !matches!(part.material.alpha_mode, AlphaMode::Opaque))
            .and_then(|part| part.crown)
            .expect("the broadleaf's leaf cards have a crown");
        assert!(crown.centre.y > 2. && crown.radii.y > 1., "{crown:?}");
        for part in levels.iter().flatten() {
            let shade = part.crown.expect("every level shades by the crown");
            assert_eq!((shade.centre, shade.radii), (crown.centre, crown.radii));
        }
        assert!(
            levels[0]
                .iter()
                .filter_map(|part| part.crown)
                .any(|shade| shade.far_share == 0. && shade.interior_shade > 0.),
            "the bark takes the interior shade alone"
        );
        let rock = &library.levels[entry("limestone-rocks.kit.block-1")];
        assert!(rock.iter().flatten().all(|part| part.crown.is_none()));
    }

    /// The crag's outcrops draw the levels their kit bakes from full detail (#1791,
    /// asset-tooling #1024): an object-space normal map without tangents at every level.
    #[test]
    fn the_crag_outcrops_draw_their_baked_levels_in_object_space() {
        let library = library();
        let keys = entries();
        let spire = keys
            .iter()
            .position(|key| *key == "crag.kit.outcrop-spire")
            .unwrap();
        for parts in &library.levels[spire] {
            assert!(parts.iter().all(|part| part.textures.normal.is_some()
                && part.material.normal_map_space == NormalMapSpace::Object
                && part.mesh.tangents.is_empty()));
        }
    }

    /// The settlement props' clips (#891) turn their pieces, each imported on its own: the
    /// mills' wheels and sails, the forge's bellows, the windlass, the spit, the potter's wheel,
    /// the signs, the vane and the scarecrow's hat and sleeves.
    #[test]
    fn settlement_props_clips_turn_their_pieces() {
        let entries = entries();
        let library = library();
        let moving: Vec<_> = entries
            .iter()
            .zip(movers())
            .filter(|(_, movers)| !movers.is_empty())
            .map(|(entry, movers)| (*entry, movers.len()))
            .collect();
        for key in [
            "watermill",
            "water-wheel",
            "windmill",
            "forge",
            "well-windlass",
            "spit-roast",
            "potters-wheel",
            "shop-sign-smith",
            "shop-sign-baker",
            "shop-sign-tailor",
            "weather-vane",
        ] {
            let entry = format!("settlement.props.{key}");
            assert_eq!(
                moving.iter().find(|(name, _)| *name == entry).map(|m| m.1),
                Some(1),
                "{entry}"
            );
        }
        assert!(moving.contains(&("settlement.props.scarecrow", 3)));
        for mover in movers().into_iter().flatten() {
            assert!(!library.levels[mover.piece][0].is_empty());
            assert_ne!(mover.pose(0.), mover.pose(0.37), "a clip moves its piece");
        }
    }

    /// A layered limestone kit (#732) draws each piece as textured, normal-mapped limestone
    /// first, then its blended overlays; a baked kit has none.
    #[test]
    fn a_layered_kit_draws_limestone_under_its_overlays() {
        let (index, kit) = mmorpg_presentation::world_dressing::placed_kits()
            .iter()
            .enumerate()
            .find(|(_, kit)| kit.name == "limestone")
            .expect("the inventory registers the limestone kit");
        let layered = LayeredSurface::from_descriptor(placed_kits::KITS[index].descriptor)
            .unwrap()
            .is_some();
        let library = library();
        for (entry, levels) in entries().iter().zip(&library.levels) {
            let limestone = kit.entries.contains(entry);
            for parts in levels {
                let overlays = parts.iter().filter(|part| part.overlay).count();
                if !(layered && limestone) {
                    assert_eq!(overlays, 0, "{entry}");
                    continue;
                }
                let base = &parts[0];
                assert!(
                    !base.overlay && base.textures.base_color.is_some(),
                    "{entry}"
                );
                assert!(base.textures.normal.is_some(), "{entry}");
                assert!(overlays > 0, "{entry}");
            }
        }
    }

    /// The Wolfrun ruins', the shrine's (#1745) and the river stones' stone draw with their kit's
    /// detail normal at each entry's own repeat, mossy where the kit's block gives moss.
    #[test]
    fn kit_stone_takes_its_surface_detail() {
        let mut decoder = Decoder::default();
        let keys = entries();
        for (kit, embedded) in mmorpg_presentation::world_dressing::placed_kits()
            .iter()
            .zip(placed_kits::KITS)
            .filter(|(kit, _)| ["monuments", "shrine", "river"].contains(&kit.name))
        {
            let detail = KitSurfaceDetail::from_descriptor(embedded.descriptor).unwrap();
            assert!(detail.is_some(), "{}", kit.name);
            let mut detailed = 0;
            for &entry_key in &kit.entries {
                let entry = keys.iter().position(|key| *key == entry_key).unwrap();
                for level in 0..level_count(entry) {
                    for part in decoder.level(entry, level).expect("held files") {
                        let Some(slot) = part.textures.detail_normal else {
                            continue;
                        };
                        let detail = detail.as_ref().expect("only a kit with the block");
                        assert!(detail.uv_scale(entry_key, "").is_none());
                        assert!(slot.uv_scale > 1. && slot.strength > 0., "{entry_key}");
                        let texture = &decoder.textures()[slot.texture];
                        assert!(texture.levels.len() > 1, "{entry_key}: a mipmapped map");
                        if let Some(moss) = part.material.moss {
                            assert_eq!(
                                moss.mask,
                                render_engine::material::SurfaceMask::VertexColor(
                                    render_engine::material::Channel::A
                                )
                            );
                            assert_eq!(part.mesh.colors.len(), part.mesh.positions.len());
                        }
                        detailed += 1;
                    }
                }
            }
            assert!(detailed > 0, "{}", kit.name);
        }
    }

    /// The core rock proxies (`mmorpg_core::ROCK_PROXIES`) transcribe the bundle's
    /// `collisionProxy` hulls and bounds to the centimetre (vertices within rounding).
    #[test]
    fn core_rock_proxies_match_the_bundle() {
        let value: serde_json::Value = serde_json::from_str(descriptor::DESCRIPTOR).unwrap();
        let rocks: Vec<_> = value["assets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|asset| asset["family"] == "rock")
            .collect();
        assert_eq!(rocks.len(), mmorpg_core::ROCK_PROXIES.len());
        let cm = |v: &serde_json::Value| (v.as_f64().unwrap() * 100.).round() as i32;
        for (rock, proxy) in rocks.iter().zip(&mmorpg_core::ROCK_PROXIES) {
            let vertices: Vec<[i32; 3]> = rock["collisionProxy"]["vertices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| std::array::from_fn(|axis| cm(&v[axis])))
                .collect();
            assert_eq!(vertices.len(), proxy.vertices.len(), "{}", rock["key"]);
            for (bundle, core) in vertices.iter().zip(proxy.vertices) {
                assert!(
                    (0..3).all(|axis| (bundle[axis] - core[axis]).abs() <= 1),
                    "{}: {bundle:?} vs {core:?}",
                    rock["key"]
                );
            }
            let bound = |side: &str| -> [i32; 3] {
                std::array::from_fn(|axis| cm(&rock["bounds"][side][axis]))
            };
            assert_eq!((bound("min"), bound("max")), (proxy.min, proxy.max));
        }
    }

    /// The bush footprints the presentation fits bushes by are the bundle's (#596).
    #[test]
    fn bush_sizes_match_the_bundle() {
        use mmorpg_presentation::nature::{BUSH_SIZES, BUSHES};
        let value: serde_json::Value = serde_json::from_str(descriptor::DESCRIPTOR).unwrap();
        for (key, size) in BUSHES.iter().zip(BUSH_SIZES) {
            let asset = value["assets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|asset| asset["key"] == *key)
                .unwrap_or_else(|| panic!("the bundle declares {key}"));
            let footprint = &asset["footprint"];
            let bundle = ["width", "height", "depth"].map(|axis| footprint[axis].as_f64().unwrap());
            assert!(
                (0..3).all(|axis| (bundle[axis] - size[axis]).abs() < 0.01),
                "{key}: {bundle:?} vs {size:?}"
            );
        }
    }
}
