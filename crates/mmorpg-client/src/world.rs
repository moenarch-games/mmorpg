//! Native lowering of the shared static world (`mmorpg-presentation`, #184):
//! both clients draw the same procedural terrain, roads, water and props; this
//! module lowers those draws into immutable meshes once (render-engine uploads each
//! resource once) and only selects visible groups and animated transforms per frame.
//! Legacy blockout fields remain available for picking and tests.
pub(crate) mod geometry;
pub(crate) mod keys;
pub use crate::environment::Lighting;
pub use keys::{DrawKey, ResourceKey};
use std::{collections::BTreeMap, sync::Arc};
use three_d_animation::Mat4;

#[derive(Clone, Debug, PartialEq)]
pub struct DrawMaterial {
    pub color: [f32; 3],
    pub emissive: [f32; 3],
    pub opacity: f32,
    pub unlit: bool,
    pub double_sided: bool,
    /// A terrain ground layer's draw (#525): textured from the `greyhaven-terrain` bundle.
    pub ground: Option<GroundMaterial>,
    /// An imported model's glTF base-colour texture (#1001) and its material's other maps,
    /// sampled per fragment at the mesh's UVs; its vertex colours then hold only the material's
    /// colour factor and the file's own vertex colour.
    pub texture: Option<DrawTexture>,
    /// A water surface (#1342): render-engine's `WaterMaterial` with this preset.
    pub water: Option<WaterSurface>,
}

/// A water surface draw's material (#1342): its preset, and the mesh's per-vertex inputs
/// when the preset reads them (`Geometry::water`, #1530).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterSurface {
    pub water: mmorpg_presentation::water::Water,
    /// One local current factor and foam allowance per mesh vertex; empty without inputs.
    pub inputs: Arc<[[f32; 2]]>,
}

/// An imported model's base-colour texture and its material's authored roughness, uploaded
/// once by `id`.
#[derive(Clone, Debug)]
pub struct DrawTexture {
    /// Unique per imported image; draws sharing it share the upload.
    pub id: u32,
    pub data: Arc<render_engine::material::TextureData>,
    /// The glTF material's `roughnessFactor`.
    pub roughness: f32,
    /// Its metalness: 0 for an animal's hide, a garment layer's library `metallic` (1 for
    /// the metal family, #1338).
    pub metallic: f32,
    /// Its tangent-space normal map (a garment texture layer's, #1338), drawn when the mesh
    /// has tangents.
    pub normal: Option<MaterialMap>,
    /// Its glTF metallic-roughness map (roughness in G, metalness in B, linear), which scales
    /// `roughness` and `metallic` per fragment: a held item's (#1699) or a creature's (#1962).
    pub metallic_roughness: Option<MaterialMap>,
    /// Its glTF occlusion map (in R, linear; often the same image as `metallic_roughness`),
    /// which darkens the ambient light (#1962).
    pub occlusion: Option<MaterialMap>,
    /// Its glTF emissive map (sRGB), which scales [`DrawMaterial::emissive`] (#1962).
    pub emissive: Option<MaterialMap>,
    /// Its glTF `MASK` cutoff: a fragment whose texture alpha is below it is not drawn, so a
    /// card keeps only its strands (#1962). None: the alpha is not read.
    pub alpha_cutoff: Option<f32>,
}

impl DrawTexture {
    /// Its maps beside the base colour, in a fixed order.
    #[must_use]
    pub fn maps(&self) -> [Option<&MaterialMap>; 4] {
        [
            self.normal.as_ref(),
            self.metallic_roughness.as_ref(),
            self.occlusion.as_ref(),
            self.emissive.as_ref(),
        ]
    }
}

/// A texture of a glTF material beside its base colour, uploaded once by `id`: a tangent-space
/// normal map (OpenGL convention), a metallic-roughness or an occlusion map, all linear, or an
/// sRGB emissive map.
#[derive(Clone, Debug)]
pub struct MaterialMap {
    /// Unique per imported image, from the same counter as [`DrawTexture::id`].
    pub id: u32,
    pub data: Arc<render_engine::material::TextureData>,
}

impl PartialEq for DrawTexture {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.roughness.to_bits() == other.roughness.to_bits()
            && self.metallic.to_bits() == other.metallic.to_bits()
            && self.alpha_cutoff.map(f32::to_bits) == other.alpha_cutoff.map(f32::to_bits)
            && self.maps().map(|map| map.map(|m| m.id)) == other.maps().map(|map| map.map(|m| m.id))
    }
}

/// A ground layer draw's material: the layer, and an overlay's vertex colour alpha, which the
/// mask cuts by (`mmorpg_presentation::ground`).
#[derive(Clone, Debug, PartialEq)]
pub struct GroundMaterial {
    pub ground: mmorpg_presentation::ground::Ground,
    /// One alpha per mesh vertex (`Geometry::alpha`); empty for the opaque base layer.
    pub alpha: Arc<[f32]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneDraw {
    pub id: DrawKey,
    pub resource_key: ResourceKey,
    pub mesh: Arc<three_d_core::Mesh>,
    pub model: Mat4,
    pub material: DrawMaterial,
    /// A GPU-skinned draw's pose (#595): `mesh` stays in its bind pose.
    pub skin: Option<DrawSkin>,
}

/// The pose of a GPU-skinned draw: its bind-pose mesh's per-vertex influences and the figure's
/// joint palette, which the renderer blends per vertex (render-engine's skinned meshes).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawSkin {
    /// The posed figure; its draws share one palette, uploaded once per frame.
    pub figure: DrawKey,
    /// Per bind-pose vertex, four palette indices and their weights.
    pub influences: Arc<Influences>,
    /// Per joint, the column-major mesh-local matrix that moves a bind-pose vertex with it:
    /// the joint's model-space transform times its inverse bind matrix.
    pub palette: Arc<[[f32; 16]]>,
    /// A primitive drawn at its authored levels of detail (#1735): `mesh` is the level its
    /// figure chose, so the renderer neither simplifies it nor swaps it far away
    /// (`shadow::unit_proxies`), and its sun cascades cast these coarser levels of it. None:
    /// a primitive without authored levels.
    pub authored: Option<AuthoredShadows>,
}

/// The coarser authored levels a primitive's sun cascades cast (#1735): the near cascade's
/// and the farther ones', each `None` where it casts the drawn mesh itself.
#[derive(Clone, Debug, PartialEq)]
pub struct AuthoredShadows {
    pub near: Option<(ResourceKey, Arc<three_d_core::Mesh>)>,
    pub far: Option<(ResourceKey, Arc<three_d_core::Mesh>)>,
}

#[derive(Debug, PartialEq)]
pub struct Influences {
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
}

impl DrawSkin {
    /// `mesh` posed on the CPU: for picking a clicked body and for baking static geometry
    /// once, never per rendered frame.
    #[must_use]
    pub fn pose(&self, mesh: &three_d_core::Mesh) -> three_d_core::Mesh {
        use three_d_core::Vec3;
        let blend = |v: Vec3, joints: &[u16; 4], weights: &[f32; 4], w: f32| {
            let mut out = [0.; 3];
            for (&joint, &weight) in joints.iter().zip(weights) {
                if weight <= 0. {
                    continue;
                }
                let m = &self.palette[usize::from(joint).min(self.palette.len() - 1)];
                for (r, out) in out.iter_mut().enumerate() {
                    *out += (m[r] * v.x + m[4 + r] * v.y + m[8 + r] * v.z + m[12 + r] * w) * weight;
                }
            }
            Vec3::new(out[0], out[1], out[2])
        };
        let influences = self.influences.joints.iter().zip(&self.influences.weights);
        let positions = mesh
            .vertices()
            .iter()
            .zip(influences.clone())
            .map(|(p, (j, w))| blend(*p, j, w, 1.))
            .collect();
        let mut attributes = mesh.attributes().clone();
        if let Some(normals) = &mut attributes.normals {
            for (n, (j, w)) in normals.iter_mut().zip(influences.clone()) {
                let b = blend(*n, j, w, 0.);
                let len = (b.x * b.x + b.y * b.y + b.z * b.z).sqrt().max(1e-6);
                *n = Vec3::new(b.x / len, b.y / len, b.z / len);
            }
        }
        // A normal-mapped garment's tangents turn with it; the bitangent sign stays.
        if let Some(tangents) = &mut attributes.tangents {
            for (t, (j, w)) in tangents.iter_mut().zip(influences) {
                let b = blend(Vec3::new(t.x, t.y, t.z), j, w, 0.);
                let len = (b.x * b.x + b.y * b.y + b.z * b.z).sqrt().max(1e-6);
                *t = three_d_core::Tangent4::new(b.x / len, b.y / len, b.z / len, t.w);
            }
        }
        three_d_core::Mesh::with_attributes(positions, mesh.indices().to_vec(), attributes)
            .expect("posing keeps the mesh's topology")
    }
}

/// Draws that never change while they live: the static scenery's visibility groups and water,
/// placed kit modules. A frame shares them by reference; the renderer resolves each batch into
/// GPU instances once and reuses them until the batch is dropped (#588).
pub type DrawBatch = Arc<[SceneDraw]>;

/// The scenery's cosmetic GPU particle anchors (#769), derived once per scene from authored
/// presentation data, never from gameplay or network state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleSites {
    /// Each campfire's embers, 0.45 m under its flickering point light: flames, sparks, smoke.
    pub campfires: Vec<[f32; 3]>,
    /// Low mist wisps over the scenery's still water (lake and marsh pools).
    pub mist: Vec<MistPatch>,
    /// The ambient life's sites (#1698): fireflies, butterflies, dust and leaves.
    pub life: mmorpg_presentation::ambient_life::AmbientLife,
}

/// A box of mist over one water body: its centre on the surface and its half extents (x, z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MistPatch {
    pub centre: [f32; 3],
    pub half: [f32; 2],
}

/// Which authored impact a confirmed event plays: hits puff, blocks ring (shared, #1058).
pub use mmorpg_client_model::impact::ImpactKind;

/// One zone-confirmed impact on a presented unit, in world metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImpactBurst {
    pub kind: ImpactKind,
    /// The struck unit's presented body centre.
    pub position: [f32; 3],
    /// Unit vector from the striking unit towards the struck one (up when unknown).
    pub direction: [f32; 3],
}

impl ParticleSites {
    fn new(
        scenery: &Scenery,
        point_lights: &[mmorpg_presentation::lights::PointLight],
        placements: &[mmorpg_presentation::lod::Placement],
    ) -> Self {
        let campfires = point_lights
            .iter()
            .filter(|light| {
                light.flicker.is_some()
                    && light.lumens == mmorpg_presentation::lights::CAMPFIRE.lumens
            })
            .map(|light| {
                let [x, y, z] = light.position.map(|axis| axis as f32);
                [x, y - 0.45, z]
            })
            .collect();
        // Boxes inside each ellipse, so few wisps stray over the shore.
        let mist = scenery
            .water
            .iter()
            .map(|water| MistPatch {
                centre: [
                    metres(water.centre[0]),
                    metres(water.surface),
                    metres(water.centre[1]),
                ],
                half: [metres(water.radii[0]) * 0.75, metres(water.radii[1]) * 0.75],
            })
            .collect();
        let water: Vec<_> = scenery
            .water
            .iter()
            .map(|water| {
                (
                    [
                        metres(water.centre[0]),
                        metres(water.surface),
                        metres(water.centre[1]),
                    ],
                    [metres(water.radii[0]), metres(water.radii[1])],
                )
            })
            .collect();
        let mut life = mmorpg_presentation::ambient_life::AmbientLife::derive(placements, &water);
        if scenery.greyhaven() {
            life = life.with_sites(mmorpg_presentation::ambient_life::greyhaven_sites());
        }
        Self {
            campfires,
            mist,
            life,
        }
    }
}

/// Behind-camera placements may still cross the view at arm's length. Farther away only
/// the forward half of the shared entry ring competes for the first frame's files.
pub(crate) fn entry_art_in_view(offset: [f32; 2], forward: [f32; 2]) -> bool {
    let squared = offset[0] * offset[0] + offset[1] * offset[1];
    squared <= (mmorpg_presentation::GROUP_ENTRY_METRES as f32).powi(2)
        && (squared <= 8.0_f32.powi(2) || offset[0] * forward[0] + offset[1] * forward[1] >= 0.)
}

#[derive(Clone, Debug)]
pub struct WorldFrame {
    pub eye: [f32; 3],
    /// Planar direction toward the camera target for entry-art scheduling.
    pub forward: [f32; 2],
    /// The selected area or sheltered Outpost floor, used to order streamed entries.
    pub art_area: Option<[[f32; 2]; 2]>,
    /// Unchanging draws shown this frame.
    pub batches: Vec<DrawBatch>,
    /// Draws sampled this frame: units, effects, animated props and door swings.
    pub draws: Vec<SceneDraw>,
    pub lighting: Lighting,
    /// Where the scenery's GPU particle effects stand (#769): campfires and water mist.
    /// Shared with every frame so the GPU emitter lifetimes survive camera movement.
    pub particle_sites: Arc<ParticleSites>,
    /// The bodies of water the camera may look through from inside (#1530), in content order.
    pub water_bodies: Arc<[mmorpg_presentation::water::Body]>,
    /// Presentation-only time; never advances the authoritative zone simulation.
    pub particle_seconds: f64,
    /// Reduced motion retires the moving environment particles and plays impacts subtly.
    pub particles_animated: bool,
    /// Bursts of zone-confirmed hits and blocks first presented this frame (#769).
    pub impacts: Vec<ImpactBurst>,
    /// The `greyhaven-nature` trees, rocks and bushes and the climbing kit's parts drawn this
    /// frame (#49, #621).
    pub nature: Vec<NatureDraw>,
    /// Draws that picking tests clicks against but the frame does not draw: the Outpost
    /// kit's modules, drawn textured among `nature` (#753).
    pub occluders: Vec<DrawBatch>,
    /// The grass field's tiles resident around the eye (#1760), by terrain tile index: the
    /// renderer keeps each as render-engine's grass tile while it is listed.
    pub grass: Vec<(usize, Arc<mmorpg_presentation::grass::FieldTile>)>,
}

/// One drawn level of a placed tree, rock or climbing kit part (#49, #621):
/// `crate::nature::library` entry `entry`
/// (an index into `crate::nature::entries`) at level `level`, placed by
/// `model`; `fade` as `mmorpg_presentation::nature::Shown::fade`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NatureDraw {
    pub entry: usize,
    pub level: usize,
    pub fade: f32,
    pub model: [f32; 16],
    pub(crate) training_target: Option<mmorpg_core::CreatureId>,
    /// Colour variation in percent (`mmorpg_presentation::lod::Placement::tint`, #1675).
    pub tint: i8,
}

/// The trees' and rocks' placements and their level-of-detail state (#49).
#[derive(Clone, Debug)]
struct Nature {
    lods: mmorpg_presentation::nature::Lods,
    entries: Vec<usize>,
    models: Vec<[f32; 16]>,
    tints: Vec<i8>,
    training_targets: Vec<Option<mmorpg_core::CreatureId>>,
    /// The placements enclosed in the Sunken Shrine's cave (#1709,
    /// `mmorpg_presentation::enclosed`), hidden while the eye cannot see into it ...
    enclosed: Vec<usize>,
    /// ... and whether they are shown now.
    enclosed_shown: bool,
    /// The presentation clock of the last frame.
    seconds: Option<f64>,
    /// The graphics preset's level-of-detail bias (#1383): above 1, coarser levels sooner.
    bias: f64,
}

impl WorldFrame {
    /// Every draw of the frame, batched ones first.
    pub fn all_draws(&self) -> impl Iterator<Item = &SceneDraw> {
        self.batches
            .iter()
            .flat_map(|batch| batch.iter())
            .chain(&self.draws)
    }
}
use crate::presentation::SceneBox;
use mmorpg_presentation::StaticScene;
use mmorpg_presentation::geometry::metres_f32 as metres;
use mmorpg_scenery::{Prop, PropKind, RockSize, Scenery, TreeVariant};

/// Everything static the renderer uploads once per zone.
#[derive(Clone, Debug)]
pub struct WorldScene {
    pub props: Vec<SceneBox>,
    /// Additional caller-authored presentation geometry, rendered and picked with the world.
    pub additional_draws: Vec<SceneDraw>,
    scene: StaticScene,
    greyhaven: bool,
    building_interiors: mmorpg_presentation::buildings::WalkInSet,
    /// The static groups and terrain tiles resident around the camera (#526).
    statics: Locked<Statics>,
    water_draws: DrawBatch,
    animated: Vec<Vec<SceneDraw>>,
    /// The scenery's campfires and lantern posts (#529).
    point_lights: Vec<mmorpg_presentation::lights::PointLight>,
    particle_sites: Arc<ParticleSites>,
    /// Greyhaven's authoritative water volumes as bodies (#1530); none elsewhere.
    water_bodies: Arc<[mmorpg_presentation::water::Body]>,
    nature: NatureState,
    /// Each ore vein's full and spent nature placements, in wire order (#917).
    veins: Vec<[usize; 2]>,
    /// Where grass grows (#1760), for the grass field's tiles.
    grass: Arc<mmorpg_presentation::grass::Grass>,
}

/// State behind a lock, so frames advance it through `&WorldScene`.
#[derive(Debug)]
struct Locked<T>(std::sync::Mutex<T>);

impl<T> Locked<T> {
    fn new(value: T) -> Self {
        Self(std::sync::Mutex::new(value))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, T> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl<T: Clone> Clone for Locked<T> {
    fn clone(&self) -> Self {
        Self::new(self.lock().clone())
    }
}

type NatureState = Locked<Nature>;

/// Lowers shared draws, uploading each distinct resource's mesh once.
#[derive(Default)]
pub(crate) struct Lowering(BTreeMap<ResourceKey, Arc<three_d_core::Mesh>>);

impl Lowering {
    pub(crate) fn draw(&mut self, draw: &mmorpg_presentation::Draw) -> SceneDraw {
        use geometry::ToMesh;
        let resource_key = ResourceKey::from(draw.resource_key.as_str());
        let mesh = self
            .0
            .entry(resource_key.clone())
            .or_insert_with(|| Arc::new(draw.geometry.mesh()));
        SceneDraw {
            id: draw.id.as_str().into(),
            resource_key,
            mesh: Arc::clone(mesh),
            model: Mat4 {
                elements: draw.model,
            },
            material: material(&draw.material, &draw.geometry),
            skin: None,
        }
    }

    /// Drops meshes whose resources no longer appear in `draws`; per-frame
    /// unit and effect geometry would otherwise accumulate.
    pub(crate) fn retain_used(&mut self, draws: &[SceneDraw]) {
        let used: std::collections::BTreeSet<_> =
            draws.iter().map(|draw| &draw.resource_key).collect();
        self.0.retain(|key, _| used.contains(key));
    }
}

/// Lowers streamed static draws (#526): a resource's mesh is shared while any resident batch
/// holds it and lowered again once every holder was evicted, so the renderer frees it.
#[derive(Clone, Debug, Default)]
struct StreamedLowering(BTreeMap<ResourceKey, std::sync::Weak<three_d_core::Mesh>>);

impl StreamedLowering {
    fn batch(&mut self, draws: &[mmorpg_presentation::Draw]) -> DrawBatch {
        use geometry::ToMesh;
        draws
            .iter()
            .map(|draw| {
                let resource_key = ResourceKey::from(draw.resource_key.as_str());
                let mesh = self
                    .0
                    .get(&resource_key)
                    .and_then(std::sync::Weak::upgrade)
                    .unwrap_or_else(|| {
                        let mesh = Arc::new(draw.geometry.mesh());
                        self.0.insert(resource_key.clone(), Arc::downgrade(&mesh));
                        mesh
                    });
                SceneDraw {
                    id: draw.id.as_str().into(),
                    resource_key,
                    mesh,
                    model: Mat4 {
                        elements: draw.model,
                    },
                    material: material(&draw.material, &draw.geometry),
                    skin: None,
                }
            })
            .collect()
    }

    /// Forgets the meshes no batch holds any more.
    fn prune(&mut self) {
        self.0.retain(|_, mesh| mesh.strong_count() > 0);
    }
}

/// The static scenery and terrain tiles resident around the camera (#526): a group is lowered
/// when it is first shown and dropped (so the renderer frees its meshes) once the camera is
/// [`mmorpg_presentation::GROUP_RETAIN_METRES`] beyond its cull distance; terrain tiles keep their far levels and
/// stream their near levels (`mmorpg_presentation::tiles::Streamer`).
#[derive(Clone, Debug)]
struct Statics {
    lowering: StreamedLowering,
    groups: Vec<Option<DrawBatch>>,
    /// The far levels: per chunk level (`Tiles::chunks`), then per tile.
    far: Vec<Vec<Option<DrawBatch>>>,
    near: mmorpg_presentation::tiles::Streamer<DrawBatch>,
    /// The grass field's tiles around the eye (#1760).
    grass: mmorpg_presentation::grass::FieldStream,
}

impl Statics {
    fn new(scene: &StaticScene) -> Self {
        let tiles = &scene.terrain;
        let mut far: Vec<_> = tiles
            .chunks
            .iter()
            .map(|chunks| vec![None; chunks.len()])
            .collect();
        far.push(vec![None; tiles.tiles.len()]);
        Self {
            lowering: StreamedLowering::default(),
            groups: vec![None; scene.groups.len()],
            far,
            near: mmorpg_presentation::tiles::Streamer::default(),
            grass: mmorpg_presentation::grass::FieldStream::default(),
        }
    }

    /// The grass field's tiles resident around `eye` (#1760), as
    /// `mmorpg_presentation::grass::FieldStream` keeps them.
    fn grass(
        &mut self,
        grass: &mmorpg_presentation::grass::Grass,
        eye: [f32; 3],
    ) -> Vec<(usize, Arc<mmorpg_presentation::grass::FieldTile>)> {
        self.grass.update(grass, eye.map(f64::from));
        self.grass
            .tiles()
            .map(|(index, tile)| (index, Arc::clone(tile)))
            .collect()
    }

    /// The static batches drawn for the camera `eye`: shown groups and every terrain tile at
    /// its level.
    fn batches(
        &mut self,
        scene: &StaticScene,
        eye: [f32; 3],
        kits: mmorpg_presentation::Kits,
    ) -> Vec<DrawBatch> {
        let Self {
            lowering,
            groups,
            far,
            near,
            grass: _,
        } = self;
        let mut batches = Vec::new();
        let mut evicted = false;
        for (group, resident) in scene.groups.iter().zip(groups.iter_mut()) {
            if group.shown(eye, kits) {
                batches.push(Arc::clone(
                    resident.get_or_insert_with(|| lowering.batch(&group.draws)),
                ));
            } else if resident.is_some()
                && group.distance(eye)
                    > group.cull.reach() + mmorpg_presentation::GROUP_RETAIN_METRES
            {
                *resident = None;
                evicted = true;
            }
        }
        let tiles = &scene.terrain;
        evicted |= !near
            .update_entry(
                tiles,
                eye.map(f64::from),
                crate::bundled::holds_all(),
                mmorpg_presentation::tiles::BUILDS_PER_FRAME,
                |index| lowering.batch(&tiles.near(index)),
            )
            .is_empty();
        let shows_near =
            |index: usize| near.level(index) == mmorpg_presentation::tiles::Level::Near;
        for index in 0..tiles.tiles.len() {
            if shows_near(index) {
                batches.extend(near.resident(index).map(Arc::clone));
            }
        }
        for (level, index) in tiles.far_cover(&shows_near) {
            let batch = far[level][index].get_or_insert_with(|| {
                let draws = if level == tiles.chunks.len() {
                    &tiles.tiles[index].far
                } else {
                    &tiles.chunks[level][index].far
                };
                lowering.batch(draws)
            });
            batches.push(Arc::clone(batch));
        }
        if evicted {
            lowering.prune();
        }
        batches
    }
}

fn material(
    material: &mmorpg_presentation::Material,
    geometry: &mmorpg_presentation::geometry::Geometry,
) -> DrawMaterial {
    DrawMaterial {
        color: material.color,
        emissive: material.emissive,
        opacity: material.opacity,
        unlit: material.unlit,
        double_sided: material.double_sided,
        ground: material.ground.map(|ground| GroundMaterial {
            ground,
            alpha: geometry.alpha.iter().map(|&a| a as f32).collect(),
        }),
        texture: None,
        water: material.water.map(|water| WaterSurface {
            water,
            inputs: geometry
                .water
                .iter()
                .map(|input| input.map(|v| v as f32))
                .collect(),
        }),
    }
}

impl WorldScene {
    #[must_use]
    pub fn new(scenery: &Scenery) -> Self {
        Self::from_static(scenery, StaticScene::new(scenery))
    }

    pub(crate) fn from_static(scenery: &Scenery, scene: StaticScene) -> Self {
        let mut props = Vec::new();
        for prop in &scenery.props {
            // Collider-backed props are their exact physics body; decorations stand on the
            // physical ground (their y) raised by the presentation relief.
            let relief = if prop.collider.is_some() {
                0
            } else {
                scenery.height_at(prop.position[0], prop.position[2])
            };
            let base = metres(prop.position[1] + relief);
            blockout(prop, base, &mut props);
        }
        let mut lowering = Lowering::default();
        let statics = Locked::new(Statics::new(&scene));
        let grass = Arc::new(mmorpg_presentation::grass::Grass::new(&scene, scenery));
        let water_draws = scene.water.iter().map(|draw| lowering.draw(draw)).collect();
        let animated = scene
            .animated
            .iter()
            .map(|part| part.draws.iter().map(|draw| lowering.draw(draw)).collect())
            .collect();
        // The trees, rocks and bushes (#49), then the climbing kit's parts (#621): one library.
        // The mixed inventory comes from the shared derivation the browser uses (#1010).
        // The nature kit and the inventory's mixed kits each take their own entries' share.
        let mixed = mmorpg_presentation::world_dressing::MixedPlacements::new(scenery);
        let mut placements = mixed.of(&mmorpg_presentation::nature::ENTRIES);
        placements.extend(mmorpg_presentation::climbing::placements(scenery));
        // The crag kit's rock modules over the highland crags (#668).
        placements.extend(mmorpg_presentation::crag::placements(scenery));
        // The market square's wooden props through their packaged PBR materials (#53).
        placements.extend(mmorpg_presentation::settlement_props::placements(scenery));
        // The authored fort's pieces, each with its levels of detail (#1742).
        placements.extend(mmorpg_presentation::world_dressing::kit_placements(
            scenery,
            &mmorpg_presentation::outpost_kit::FORT_ENTRIES,
        ));
        // The ore veins (#917), each standing full or spent by the projection.
        let first_vein = placements.len();
        placements.extend(mmorpg_presentation::world_dressing::kit_placements(
            scenery,
            &mmorpg_presentation::world_dressing::GATHERABLE_ENTRIES,
        ));
        let veins: Vec<[usize; 2]> = mmorpg_presentation::world_dressing::vein_slots(scenery)
            .into_iter()
            .map(|slots| slots.map(|slot| first_vein + slot))
            .collect();
        // Every ordinary placed kit of the shared inventory (#683): the limestone blocks, river
        // stones, meadow, Wolfrun Den, optional discoveries, Sunken Shrine and any kit registered
        // after them.
        for kit in mmorpg_presentation::world_dressing::placed_kits() {
            placements.extend(kit.placements(scenery, &mixed));
        }
        let library = crate::nature::entries();
        let nature = Nature {
            lods: mmorpg_presentation::lod::Lods::new(
                crate::nature::lods(),
                placements
                    .iter()
                    .map(mmorpg_presentation::lod::Placement::placed),
            ),
            entries: placements
                .iter()
                .map(|placement| {
                    library
                        .iter()
                        .position(|entry| *entry == placement.entry)
                        .expect("placements name bundle entries")
                })
                .collect(),
            models: placements.iter().map(|placement| placement.model).collect(),
            tints: placements.iter().map(|placement| placement.tint).collect(),
            training_targets: placements
                .iter()
                .map(|placement| {
                    mmorpg_presentation::settlement_props::training_target(
                        placement.entry,
                        &placement.model,
                    )
                })
                .collect(),
            enclosed: placements
                .iter()
                .enumerate()
                .filter(|(_, placement)| {
                    let m = placement.model;
                    mmorpg_presentation::enclosed::is_enclosed(
                        placement.entry,
                        [m[12], m[13], m[14]].map(f64::from),
                    )
                })
                .map(|(index, _)| index)
                .collect(),
            enclosed_shown: true,
            seconds: None,
            bias: 1.,
        };
        let point_lights = mmorpg_presentation::lights::point_lights(&scene, scenery);
        let particle_sites = Arc::new(ParticleSites::new(scenery, &point_lights, &placements));
        Self {
            nature: NatureState::new(nature),
            veins,
            greyhaven: scenery.greyhaven(),
            building_interiors: mmorpg_presentation::buildings::WalkInSet::all(scenery),
            additional_draws: Vec::new(),
            point_lights,
            particle_sites,
            water_bodies: if scenery.greyhaven() {
                mmorpg_presentation::water::bodies(
                    mmorpg_greyhaven::greyhaven_vale::content().waters(),
                )
                .into()
            } else {
                Arc::new([])
            },
            statics,
            grass,
            water_draws,
            animated,
            props,
            scene,
        }
    }
    /// The graphics preset's level-of-detail bias for the trees, rocks and placed kits (#1383):
    /// it picks coarser levels nearer the camera, never hides a placement.
    pub fn set_lod_bias(&self, bias: f64) {
        self.nature.lock().bias = bias;
    }

    /// The graphics preset's level-of-detail bias ([`Self::set_lod_bias`]), which the held items
    /// take too (#1699).
    #[must_use]
    pub fn lod_bias(&self) -> f64 {
        self.nature.lock().bias
    }

    /// Shows each ore vein full, or spent when `spent` (the projection's spent veins) lists it
    /// (#917).
    pub fn show_veins(&self, spent: &[u32]) {
        let mut nature = self.nature.lock();
        for (index, [full, depleted]) in (0_u32..).zip(&self.veins) {
            let is_spent = spent.contains(&index);
            nature.lods.set_hidden(*full, is_spent);
            nature.lods.set_hidden(*depleted, !is_spent);
        }
    }

    /// Height of the rendered four-metre terrain triangles, in metres.
    #[must_use]
    pub fn surface_y(&self, x: f32, z: f32) -> f32 {
        self.scene.surface_y(f64::from(x), f64::from(z)) as f32
    }

    /// Presented world at a cosmetic clock and camera position, cave roofs cut away over the
    /// `viewer`'s feet (metres), for the default 50° field of view. Geometry is never copied.
    #[must_use]
    pub fn frame(
        &self,
        seconds: f64,
        animate: bool,
        eye: [f32; 3],
        viewer: Option<[f64; 3]>,
    ) -> WorldFrame {
        self.frame_viewed(seconds, animate, eye, 50.0, viewer)
    }

    /// [`Self::frame`] for a camera with a vertical field of view of `fov_y_degrees`, which
    /// picks the trees' and rocks' levels of detail (#49).
    #[must_use]
    pub fn frame_viewed(
        &self,
        seconds: f64,
        animate: bool,
        eye: [f32; 3],
        fov_y_degrees: f32,
        viewer: Option<[f64; 3]>,
    ) -> WorldFrame {
        // The native build embeds every kit (#420, #421, #49): no fallback is drawn.
        let kits = mmorpg_presentation::Kits::ALL;
        let mut batches = self.statics.lock().batches(&self.scene, eye, kits);
        batches.push(Arc::clone(&self.water_draws));
        let mut draws = Vec::new();
        for (part, model) in self
            .animated
            .iter()
            .zip(self.scene.motion(seconds, animate))
            // The native build embeds the Outpost kit (#420) and the settlement props (#421),
            // which the presentation draws, so the static scene never shows their fallbacks.
            .zip(self.scene.shown(viewer, kits))
            .filter_map(|(placed, shown)| shown.then_some(placed))
        {
            for draw in part {
                let mut draw = draw.clone();
                draw.model = Mat4 { elements: model };
                draws.push(draw);
            }
        }
        draws.extend(self.additional_draws.iter().cloned());
        let outpost = match viewer {
            Some([x, _, z]) if self.greyhaven => {
                mmorpg_presentation::lighting::outpost_weight(x, z)
            }
            _ => 0.,
        };
        let mut lighting = Lighting::for_outpost(
            mmorpg_presentation::clock::pages_hour(seconds, animate),
            outpost,
        );
        lighting.mist = self.greyhaven;
        if self.greyhaven {
            lighting.forest =
                mmorpg_presentation::grading::forest_weight(f64::from(eye[0]), f64::from(eye[2]));
        }
        lighting.interior = if self.greyhaven {
            mmorpg_presentation::lights::cave_interior(viewer)
        } else {
            0.
        };
        if let Some(viewer) = viewer {
            lighting.interior = lighting
                .interior
                .max(self.building_interiors.lighting(viewer));
        }
        lighting.point_lights = self
            .point_lights
            .iter()
            .map(|light| crate::environment::PointLight {
                position: light.position.map(|v| v as f32),
                color: mmorpg_presentation::colour::rgb(light.color),
                lumens: light.lumens_at(seconds, animate) as f32,
                range: light.range as f32,
            })
            .collect();
        WorldFrame {
            eye,
            forward: [0.; 2],
            art_area: None,
            batches,
            draws,
            lighting,
            particle_sites: Arc::clone(&self.particle_sites),
            water_bodies: Arc::clone(&self.water_bodies),
            particle_seconds: seconds,
            particles_animated: animate,
            impacts: Vec::new(),
            nature: self.nature_draws(seconds, animate, eye, fov_y_degrees),
            occluders: Vec::new(),
            grass: self.statics.lock().grass(&self.grass, eye),
        }
    }

    /// The trees, rocks and bushes at each one's level of detail for this camera (#49).
    fn nature_draws(
        &self,
        seconds: f64,
        animate: bool,
        eye: [f32; 3],
        fov_y_degrees: f32,
    ) -> Vec<NatureDraw> {
        let mut nature = self.nature.lock();
        let elapsed = nature
            .seconds
            .map_or(0., |last| (seconds - last).clamp(0., 0.25));
        nature.seconds = Some(seconds);
        let Nature {
            lods,
            entries,
            models,
            tints,
            training_targets,
            enclosed,
            enclosed_shown,
            bias,
            ..
        } = &mut *nature;
        // The shrine's cave interior is drawn only while the eye may see into it (#1709).
        let shown = mmorpg_presentation::enclosed::cave_in_view(eye.map(f64::from));
        if shown != *enclosed_shown {
            *enclosed_shown = shown;
            for &placement in &*enclosed {
                lods.set_hidden(placement, !shown);
            }
        }
        // The pieces the settlement props' clips turn (#891): mill wheels, sails, signs, vanes;
        // held at their first key under reduced motion.
        let clock = if animate { seconds } else { 0. };
        let mut draws = Vec::new();
        for shown in lods.update(
            eye.map(f64::from),
            f64::from(fov_y_degrees).to_radians(),
            elapsed,
            *bias,
            animate,
            None,
        ) {
            let (entry, model) = (entries[shown.placement], models[shown.placement]);
            let training_target = training_targets[shown.placement];
            let tint = tints[shown.placement];
            draws.push(NatureDraw {
                entry,
                level: shown.level,
                fade: shown.fade,
                model,
                training_target,
                tint,
            });
            for mover in crate::nature::movers_for(entry) {
                let posed = render_engine::glam::Mat4::from_cols_array(&model) * mover.pose(clock);
                draws.push(NatureDraw {
                    entry: mover.piece,
                    level: 0,
                    fade: shown.fade,
                    model: posed.to_cols_array(),
                    training_target,
                    tint,
                });
            }
        }
        draws
    }
}

const STONE: [f32; 3] = [0.42, 0.41, 0.38];
const DARK_STONE: [f32; 3] = [0.27, 0.26, 0.25];
const WOOD: [f32; 3] = [0.36, 0.23, 0.12];
const DARK_WOOD: [f32; 3] = [0.22, 0.14, 0.08];
const PLASTER: [f32; 3] = [0.72, 0.66, 0.52];
const ROOF: [f32; 3] = [0.42, 0.14, 0.09];
const THATCH: [f32; 3] = [0.55, 0.45, 0.22];
const LEAVES: [f32; 3] = [0.11, 0.3, 0.08];
const NEEDLES: [f32; 3] = [0.05, 0.19, 0.08];
const BIRCH_LEAVES: [f32; 3] = [0.3, 0.46, 0.12];

/// Kind-specific blockout: the first box of every collider-backed prop is
/// its exact collider body, so structures render where physics has them.
fn blockout(prop: &Prop, base: f32, boxes: &mut Vec<SceneBox>) {
    let half = prop.half_extents.map(metres);
    let size = half.map(|value| value * 2.0);
    let [x, _, z] = prop.position.map(metres);
    let yaw = f32::from(prop.yaw) / 65_536.0 * std::f32::consts::TAU;
    let scale = f32::from(prop.scale_permille) / 1_000.0;
    let top = base + size[1];
    let mut part = |offset: [f32; 3], size: [f32; 3], color: [f32; 3]| {
        // Offsets are local to the prop and turn with its yaw.
        let (sin, cos) = (yaw.sin(), yaw.cos());
        boxes.push(SceneBox {
            position: [
                x + offset[0] * cos + offset[2] * sin,
                offset[1],
                z + offset[2] * cos - offset[0] * sin,
            ],
            size,
            color,
            yaw,
        });
    };
    let body = |part: &mut dyn FnMut([f32; 3], [f32; 3], [f32; 3]), color| {
        part([0.0, base + half[1], 0.0], size, color);
    };
    let roof = |part: &mut dyn FnMut([f32; 3], [f32; 3], [f32; 3]), color| {
        part(
            [0.0, top + 0.25, 0.0],
            [size[0] + 0.6, 0.5, size[2] + 0.6],
            color,
        );
        part(
            [0.0, top + 0.9, 0.0],
            [size[0] + 0.2, 0.8, size[2] * 0.45],
            color,
        );
    };
    match prop.kind {
        PropKind::Keep => {
            body(&mut part, STONE);
            part(
                [0.0, top + 0.3, 0.0],
                [size[0] + 0.4, 0.6, size[2] + 0.4],
                DARK_STONE,
            );
            part(
                [half[0] - 1.5, top + 2.5, half[2] - 1.5],
                [3.0, 5.0, 3.0],
                STONE,
            );
        }
        PropKind::Inn | PropKind::House | PropKind::Farmhouse => {
            body(&mut part, PLASTER);
            roof(
                &mut part,
                if prop.kind == PropKind::Inn {
                    ROOF
                } else {
                    THATCH
                },
            );
        }
        PropKind::Smithy => {
            body(&mut part, DARK_STONE);
            roof(&mut part, DARK_WOOD);
            part([half[0] - 0.6, top + 1.5, 0.0], [0.8, 3.0, 0.8], STONE);
        }
        PropKind::Barn => {
            body(&mut part, [0.45, 0.1, 0.06]);
            roof(&mut part, DARK_WOOD);
        }
        PropKind::Windmill => {
            body(&mut part, STONE);
            part(
                [0.0, top + 1.0, 0.0],
                [size[0] * 0.8, 2.0, size[2] * 0.8],
                DARK_WOOD,
            );
            let hub = [0.0, top + 1.0, -half[2] - 0.4];
            part(hub, [0.5, 11.0, 0.2], PLASTER);
            part(hub, [11.0, 0.5, 0.2], PLASTER);
        }
        PropKind::Well => {
            body(&mut part, STONE);
            part([half[0] - 0.1, base + 1.2, 0.0], [0.15, 2.4, 0.15], WOOD);
            part([-half[0] + 0.1, base + 1.2, 0.0], [0.15, 2.4, 0.15], WOOD);
            part(
                [0.0, base + 2.5, 0.0],
                [size[0] + 0.4, 0.2, size[2] + 0.4],
                ROOF,
            );
        }
        PropKind::PalisadeSegment | PropKind::Fence => body(&mut part, WOOD),
        PropKind::GatePost => {
            body(&mut part, DARK_WOOD);
            part(
                [0.0, top + 0.15, 0.0],
                [size[0] + 0.2, 0.3, size[2] + 0.2],
                STONE,
            );
        }
        PropKind::Waystone => {
            body(&mut part, [0.3, 0.34, 0.4]);
            part(
                [0.0, top + 0.2, 0.0],
                [size[0] * 0.8, 0.4, size[2] * 0.8],
                [0.2, 0.9, 0.95],
            );
        }
        PropKind::Gravestone | PropKind::Cliff | PropKind::CaveRoof => body(&mut part, DARK_STONE),
        PropKind::Rock(size_class) => {
            body(
                &mut part,
                match size_class {
                    RockSize::Large => DARK_STONE,
                    RockSize::Medium | RockSize::Small => STONE,
                },
            );
        }
        PropKind::Tree(variant) => {
            // The trunk is the collider (or a scaled trunk); canopies sit above heads.
            let trunk_color = if variant == TreeVariant::Birch {
                [0.75, 0.74, 0.68]
            } else {
                WOOD
            };
            body(&mut part, trunk_color);
            let grow = if prop.collider.is_some() { 1.0 } else { scale };
            match variant {
                TreeVariant::Oak => {
                    part(
                        [0.0, base + 4.2 * grow, 0.0],
                        [4.6 * grow, 3.6 * grow, 4.6 * grow],
                        LEAVES,
                    );
                }
                TreeVariant::Pine => {
                    part(
                        [0.0, base + 3.6 * grow, 0.0],
                        [3.4 * grow, 2.8 * grow, 3.4 * grow],
                        NEEDLES,
                    );
                    part(
                        [0.0, base + 6.0 * grow, 0.0],
                        [2.0 * grow, 2.4 * grow, 2.0 * grow],
                        NEEDLES,
                    );
                }
                TreeVariant::Birch => {
                    part(
                        [0.0, base + 4.4 * grow, 0.0],
                        [3.0 * grow, 3.8 * grow, 3.0 * grow],
                        BIRCH_LEAVES,
                    );
                }
            }
        }
        PropKind::Bush => body(&mut part, [0.1, 0.26, 0.07]),
        PropKind::GrassTuft => body(&mut part, [0.16, 0.34, 0.07]),
        PropKind::Flowers => {
            let palette = [
                [0.9, 0.75, 0.1],
                [0.55, 0.25, 0.75],
                [0.92, 0.92, 0.88],
                [0.8, 0.15, 0.12],
            ];
            let pick = usize::from(prop.yaw % 4);
            body(&mut part, palette[pick]);
        }
        PropKind::Reeds => body(&mut part, [0.36, 0.42, 0.16]),
        PropKind::Tent => {
            body(&mut part, [0.62, 0.55, 0.42]);
            part(
                [0.0, top + 0.2, 0.0],
                [size[0] * 0.3, 0.4, size[2] + 0.2],
                DARK_WOOD,
            );
        }
        PropKind::Campfire => {
            body(&mut part, DARK_STONE);
            part(
                [0.0, top + 0.25, 0.0],
                [size[0] * 0.5, 0.5, size[2] * 0.5],
                [1.0, 0.45, 0.05],
            );
        }
        PropKind::Crate => body(&mut part, [0.5, 0.36, 0.18]),
        PropKind::Barrel => body(&mut part, DARK_WOOD),
        PropKind::Cart => {
            part(
                [0.0, base + 0.6, 0.0],
                [size[0], size[1] * 0.6, size[2]],
                WOOD,
            );
            part(
                [half[0] * 0.5, base + 0.35, half[2]],
                [0.7, 0.7, 0.1],
                DARK_WOOD,
            );
            part(
                [half[0] * 0.5, base + 0.35, -half[2]],
                [0.7, 0.7, 0.1],
                DARK_WOOD,
            );
        }
        PropKind::Signpost => {
            body(&mut part, WOOD);
            part([0.3, top - 0.25, 0.0], [0.8, 0.3, 0.06], PLASTER);
        }
        PropKind::Lamp => {
            body(&mut part, DARK_WOOD);
            part([0.0, top + 0.15, 0.0], [0.3, 0.3, 0.3], [1.0, 0.85, 0.4]);
        }
        PropKind::MineEntrance => {
            // A timber frame with a dark opening on its long face: the Redbrand quarry's adit
            // is deep along X in the sheer east wall and opens west onto the floor (#1195);
            // a frame wide along X opens on its +Z face.
            body(&mut part, WOOD);
            if half[0] < half[2] {
                part(
                    [-half[0] - 0.02, base + 1.6, 0.0],
                    [0.05, 3.2, size[2] * 0.6],
                    [0.02, 0.02, 0.02],
                );
            } else {
                part(
                    [0.0, base + 1.6, half[2] + 0.02],
                    [size[0] * 0.6, 3.2, 0.05],
                    [0.02, 0.02, 0.02],
                );
            }
        }
        PropKind::CropRow => body(&mut part, [0.62, 0.52, 0.16]),
        PropKind::Dock => part([0.0, base + 0.2, 0.0], size, WOOD),
        PropKind::LoadingDock => body(&mut part, STONE),
        PropKind::Ladder | PropKind::Rope => body(&mut part, WOOD),
        // A ramp's wedge (#59) is no box; the shared static scene draws it. The shrine kit
        // (#431) is drawn from its bundle. Graybox geometry (#552) is the shared static scene's.
        PropKind::Ramp
        | PropKind::ShrineKit
        | PropKind::GrayboxWall
        | PropKind::GrayboxTower
        | PropKind::GrayboxWalkway
        | PropKind::GrayboxRamp => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_sites_follow_authored_campfires_and_water_and_are_stable_across_frames() {
        mmorpg_greyhaven::install();
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let world = WorldScene::new(&scenery);
        let a = world.frame(0.0, true, [0.0, 4.0, 10.0], None);
        let b = world.frame(0.1, true, [20.0, 4.0, 10.0], None);
        let fires: Vec<_> = a
            .lighting
            .point_lights
            .iter()
            .filter(|light| light.range == 16.0 && light.lumens < 2_000.0)
            .map(|light| {
                [
                    light.position[0],
                    light.position[1] - 0.45,
                    light.position[2],
                ]
            })
            .collect();
        assert!(!fires.is_empty());
        assert_eq!(a.particle_sites.campfires, fires);
        assert_eq!(a.particle_sites.mist.len(), scenery.water.len());
        assert!(!a.particle_sites.mist.is_empty());
        assert!(a.impacts.is_empty());
        assert!(Arc::ptr_eq(&a.particle_sites, &b.particle_sites));
        assert_eq!(a.particle_seconds, 0.0);
        assert_eq!(b.particle_seconds, 0.1);
    }
}
