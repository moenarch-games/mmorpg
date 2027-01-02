//! Imported Quaternius glTF units: material colours baked into vertex colours and clips sampled
//! into joint palettes on the CPU. Each figure draws its model's shared bind-pose meshes with its
//! palette, which the renderer skins on the GPU (#595); picking poses a clicked body itself.
//! Presentation only; the authoritative body box still comes from content.
use crate::world::{
    AuthoredShadows, DrawKey, DrawMaterial, DrawSkin, DrawTexture, Influences, MaterialMap,
    ResourceKey, SceneDraw, keys::Part,
};
use mmorpg_presentation::units::{
    appearance::PlayerLook,
    chores::Chore,
    grip,
    hair::{self as hair_catalogue, HairKit},
    imported::{
        Attachment, BEND_CLIP, BOLT_GROOVE, BOLT_HAND_SOCKET, BOLT_SCALE, BOW_DRAW_AXIS,
        BOW_HAND_SOCKET, BOW_NOCK_JOINT, BOW_STOWED_SOCKET, Bolt, BowShot, CROSSBOW_LEFT_JOINT,
        CROSSBOW_SOCKET, Carry, CrossbowCarry, DAGGER_SHEATH_SOCKETS, DROP_ARMOR_OUTFIT, Figure,
        HAIR_SOCKET, HEADWEAR_SOCKET, Joint, Kind, Layer, Loadout, Mask, Outfit, STARTER_HAIR,
        THROWABLE_BELT_SOCKET, THROWABLE_SOCKET, Throwable, UPPER_BODY_ROOT, draw_meters, gripped,
        stow_socket,
    },
    kit::{self, Frame, model},
    player::Hat,
    surface, sway,
    traversal::{self, Motions, SecondaryPose},
};
use render_engine::material::NormalMapSpace;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex, OnceLock},
};
use strum::VariantArray;
use three_d_core::{Color3, Mesh, Tangent4, Vec2, Vec3, VertexAttributes};

#[cfg(test)]
mod blade_sweeps;
pub(super) mod fight;
pub(super) mod garments;
#[cfg(test)]
mod hurt_volumes;
mod packed;
mod residents;
pub(super) use residents::{resident_look, residents_drawable};

use super::keyframes::{M4, mul, trs};
// glTF base colours are linear; the native mesh path expects sRGB vertex colours.
use crate::nature::resolve;
use crate::srgb::encode as srgb;

const IDENTITY: M4 = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

/// The bind shape a skin's inverse bind matrices carry over the palette's (#1421): a quantized
/// mesh (gltfpack) dequantizes through its node, which its skin folds into every inverse bind
/// matrix, `B = C·Q` for the palette's `C` of the same joint and one uniform scale and offset
/// `Q`. Each such mesh of a figure would otherwise add a copy of the whole rig to the palette
/// (845 slots for the 65 joints of a dressed player): folded into the mesh's bind-pose vertices
/// instead, `B·Q⁻¹·(Q·v)` skins them exactly as `B·v` did, and every joint whose `B·Q⁻¹` the
/// palette already has shares that slot.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BindShape {
    /// `Q`'s uniform scale and offset; folded only when the skin has one.
    scale: f32,
    offset: [f32; 3],
    folded: bool,
}

/// Whether the inverse bind matrices `a` and `b` agree to within `1e-5` of `b`'s size: a vertex
/// a metre out moves by at most 10 µm.
fn same_bind(a: &M4, b: &M4) -> bool {
    let size = b.iter().fold(1f32, |size, v| size.max(v.abs()));
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-5 * size)
}

impl BindShape {
    /// Nothing folded: the skin's slots are matched exactly.
    const NONE: Self = Self {
        scale: 1.,
        offset: [0.; 3],
        folded: false,
    };

    /// The shape of `skin` (its joints' nodes and inverse bind matrices) over `slots`: of each
    /// `Q` a slot of the skin's first joint the palette has gives, when it is a uniform scale
    /// and offset, the one that lets the most of the skin's joints share a slot.
    fn of(slots: &[(usize, M4)], skin: &[(usize, M4)]) -> Self {
        let Some(&(joint, b)) = skin
            .iter()
            .find(|(joint, _)| slots.iter().any(|slot| slot.0 == *joint))
        else {
            return Self::NONE;
        };
        let shared = |shape: Self| {
            let unfold = shape.inverse();
            skin.iter()
                .filter(|(joint, b)| {
                    let b = mul(b, &unfold);
                    slots
                        .iter()
                        .any(|slot| slot.0 == *joint && same_bind(&slot.1, &b))
                })
                .count()
        };
        let mut best = (0, Self::NONE);
        for slot in slots.iter().filter(|slot| slot.0 == joint) {
            let Some(shape) = Self::between(&slot.1, &b) else {
                continue;
            };
            let count = shared(shape);
            if count > best.0 {
                best = (count, shape);
            }
        }
        best.1
    }

    /// `Q = C⁻¹·B` when it is a uniform scale and offset other than the identity.
    fn between(c: &M4, b: &M4) -> Option<Self> {
        let mut matrix = three_d_animation::Mat4::IDENTITY;
        matrix.elements = *c;
        let q = mul(&matrix.inverse()?.elements, b);
        let scale = q[0];
        let tolerance = 1e-5 * scale.abs().max(1.);
        let near = |value: f32, to: f32| (value - to).abs() <= tolerance;
        let uniform = scale > 0.
            && near(q[5], scale)
            && near(q[10], scale)
            && [1, 2, 3, 4, 6, 7, 8, 9, 11].iter().all(|&i| near(q[i], 0.))
            && near(q[15], 1.);
        (uniform && q != IDENTITY).then_some(Self {
            scale,
            offset: [q[12], q[13], q[14]],
            folded: true,
        })
    }

    /// `Q⁻¹`, which turns a folded skin's inverse bind matrix into the palette's frame.
    fn inverse(self) -> M4 {
        let s = 1. / self.scale;
        let [x, y, z] = self.offset.map(|v| -v * s);
        [s, 0., 0., 0., 0., s, 0., 0., 0., 0., s, 0., x, y, z, 1.]
    }

    /// A bind-pose vertex position in the palette's frame.
    fn point(self, p: [f32; 3]) -> [f32; 3] {
        if !self.folded {
            return p;
        }
        std::array::from_fn(|i| p[i] * self.scale + self.offset[i])
    }

    /// A morph target's position offset in the palette's frame.
    fn offset(self, d: [f32; 3]) -> [f32; 3] {
        if !self.folded {
            return d;
        }
        d.map(|v| v * self.scale)
    }

    /// The palette slot of each of `skin`'s joints, added to `slots` where missing: a folded
    /// skin's joint takes a slot of that joint agreeing with its `B·Q⁻¹`, anything else the slot
    /// of the same joint and inverse bind matrix.
    fn slots(self, slots: &mut Vec<(usize, M4)>, skin: &[(usize, M4)]) -> Vec<u16> {
        let unfold = self.inverse();
        skin.iter()
            .map(|&(joint, inverse)| {
                let (inverse, found) = if self.folded {
                    let inverse = mul(&inverse, &unfold);
                    let found = slots
                        .iter()
                        .position(|slot| slot.0 == joint && same_bind(&slot.1, &inverse));
                    (inverse, found)
                } else {
                    let found = slots
                        .iter()
                        .position(|slot| slot.0 == joint && slot.1 == inverse);
                    (inverse, found)
                };
                let index = found.unwrap_or_else(|| {
                    slots.push((joint, inverse));
                    slots.len() - 1
                });
                u16::try_from(index).expect("a palette fits u16 joint indices")
            })
            .collect()
    }
}

/// A figure posed once for a frame ([`Model::frame_pose`], #1421).
pub(super) struct Posed {
    /// Each node's model-space transform, chains at rest: where sockets, the head and the hands
    /// are read.
    globals: Vec<M4>,
    /// The joint palette of the figure's own draws, chains swung.
    palette: Arc<[M4]>,
}

/// Skeleton walks (a model's joint transforms computed from local transforms) so far, for the
/// crowd frame's work counts (#1421).
static SKELETON_WALKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The skeleton walks so far (cumulative; subtract two readings).
pub(super) fn skeleton_walks() -> u64 {
    SKELETON_WALKS.load(std::sync::atomic::Ordering::Relaxed)
}

fn walked() {
    SKELETON_WALKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The sRGB colour (0..=1) of `image`'s nearest texel at `uv`, wrapping like a repeat sampler.
fn sample(image: &gltf::image::Data, uv: [f32; 2]) -> [f32; 3] {
    sample_bytes(image, uv).map(|channel| f32::from(channel) / 255.)
}

/// [`sample`] as its 8-bit channels; white where the image has none.
fn sample_bytes(image: &gltf::image::Data, [u, v]: [f32; 2]) -> [u8; 3] {
    use gltf::image::Format as F;
    let (width, height) = (image.width as usize, image.height as usize);
    if width == 0 || height == 0 {
        return [u8::MAX; 3];
    }
    let x = ((u.rem_euclid(1.) * width as f32) as usize).min(width - 1);
    let y = ((v.rem_euclid(1.) * height as f32) as usize).min(height - 1);
    let stride = match image.format {
        F::R8 => 1,
        F::R8G8 => 2,
        F::R8G8B8 => 3,
        F::R8G8B8A8 => 4,
        _ => return [u8::MAX; 3],
    };
    let at = (y * width + x) * stride;
    let channel = |i: usize| image.pixels[at + i.min(stride - 1)];
    if stride < 3 {
        [channel(0); 3]
    } else {
        [channel(0), channel(1), channel(2)]
    }
}

/// `image` as an sRGB RGBA8 texture with its mip chain, for per-fragment sampling (#1001).
fn texture_data(image: &gltf::image::Data) -> Option<render_engine::material::TextureData> {
    rgba_texture(image, render_engine::wgpu::TextureFormat::Rgba8UnormSrgb)
}

/// `image` as a linear RGBA8 texture with its mip chain: a normal map (#1338).
fn linear_texture_data(image: &gltf::image::Data) -> Option<render_engine::material::TextureData> {
    rgba_texture(image, render_engine::wgpu::TextureFormat::Rgba8Unorm)
}

fn rgba_texture(
    image: &gltf::image::Data,
    format: render_engine::wgpu::TextureFormat,
) -> Option<render_engine::material::TextureData> {
    use gltf::image::Format as F;
    let rgba = match image.format {
        F::R8G8B8A8 => image.pixels.clone(),
        F::R8G8B8 => image
            .pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        F::R8 => image.pixels.iter().flat_map(|&c| [c, c, c, 255]).collect(),
        _ => return None,
    };
    Some(crate::nature::mipmapped(
        image.width,
        image.height,
        rgba,
        format,
    ))
}

/// Image `index` of an imported glTF as a texture (`linear`, or sRGB), with its upload id:
/// decoded and given an id once per encoded image, so the levels of an item and the items
/// sharing an atlas upload it once (#1699). `image` decodes it, asked only for the first.
fn shared_upload<'a>(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    image: impl Fn() -> Option<&'a gltf::image::Data>,
    index: usize,
    linear: bool,
) -> Option<(u32, Arc<render_engine::material::TextureData>)> {
    use std::hash::{Hash, Hasher};
    type Uploads = HashMap<(u64, bool), Option<(u32, Arc<render_engine::material::TextureData>)>>;
    static UPLOADS: OnceLock<Mutex<Uploads>> = OnceLock::new();
    let key = match document.images().nth(index).map(|image| image.source()) {
        Some(gltf::image::Source::View { view, .. }) => {
            let start = view.offset();
            let bytes = &buffers[view.buffer().index()].0[start..start + view.length()];
            crate::bundled::image_key(bytes)
        }
        _ => {
            let image = image()?;
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (image.width, image.height, &image.pixels).hash(&mut hasher);
            hasher.finish()
        }
    };
    UPLOADS
        .get_or_init(Mutex::default)
        .lock()
        .expect("the texture uploads are not poisoned")
        .entry((key, linear))
        .or_insert_with(|| {
            // A page's worker already made the levels (#1919).
            let filtered = crate::bundled::take_unit_mips(key)
                .and_then(|bytes| crate::ground::decoded_mips(&bytes));
            if let Some((width, height, levels)) = filtered {
                let data = render_engine::material::TextureData {
                    width,
                    height,
                    format: if linear {
                        render_engine::wgpu::TextureFormat::Rgba8Unorm
                    } else {
                        render_engine::wgpu::TextureFormat::Rgba8UnormSrgb
                    },
                    levels,
                    sampler: render_engine::material::Sampler::default(),
                };
                return Some((next_texture_id(), Arc::new(data)));
            }
            let image = image()?;
            let data = if linear {
                linear_texture_data(image)
            } else {
                texture_data(image)
            };
            Some((next_texture_id(), Arc::new(data?)))
        })
        .clone()
}

/// A fresh [`DrawTexture::id`]: every imported image is its own upload.
fn next_texture_id() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rest {
    t: [f32; 3],
    r: [f32; 4],
    s: [f32; 3],
}

#[derive(Clone, Copy)]
pub(super) enum Path {
    Translation,
    Rotation,
    Scale,
    Weight,
}

#[derive(Clone)]
pub(super) struct Channel {
    pub(super) node: usize,
    pub(super) path: Path,
    step: bool,
    times: Vec<f32>,
    values: Vec<[f32; 4]>,
}

#[derive(Clone)]
pub(super) struct Clip {
    pub(super) duration: f32,
    pub(super) channels: Vec<Channel>,
}

/// A family's clips with their lengths in seconds, as its download index declares them.
type FamilyClips = &'static [(&'static str, f32)];

/// A figure's clip family (`CLIP_FAMILIES`): its name, embedded file and clips.
pub(super) type ClipFamily = (&'static str, &'static str, FamilyClips);

/// A figure's shared clips (#898, asset-tooling #733): the base family, decoded with every model
/// that plays them, and each other family's embedded file, decoded on the first use of one of its
/// clips.
pub(super) struct ClipLibrary {
    base: Vec<u8>,
    families: Vec<(&'static [u8], FamilyClips)>,
}

impl ClipLibrary {
    /// From a figure's `CLIP_FAMILIES`, read through `file`.
    fn new(families: &'static [ClipFamily], file: impl Fn(&str) -> &'static [u8]) -> Self {
        let (_, base, _) = families
            .iter()
            .find(|(family, ..)| *family == "base")
            .expect("a figure publishes its base clip family");
        Self {
            base: packed_glb(file(base)),
            families: families
                .iter()
                .filter(|(family, ..)| *family != "base")
                .map(|&(_, path, clips)| (file(path), clips))
                .collect(),
        }
    }
}

/// A family of [`ClipLibrary`] not decoded until one of its clips is played.
#[derive(Clone)]
struct LazyFamily {
    file: &'static [u8],
    clips: FamilyClips,
    decoded: OnceLock<BTreeMap<String, Clip>>,
}

/// A model's clips by name: the decoded ones and the [`LazyFamily`]s bound to its joints.
#[derive(Clone, Default)]
struct Clips {
    loaded: BTreeMap<String, Clip>,
    lazy: Vec<LazyFamily>,
    /// The model's node by joint name, which a lazy family's channels bind to.
    nodes: BTreeMap<String, usize>,
    /// The cloth chain poses (#500) a lazy family's clips take on when decoded.
    secondary: Option<&'static BTreeMap<String, SecondaryPose>>,
}

impl Clips {
    /// Clip `name`, decoding its family on first use.
    fn get(&self, name: &str) -> Option<&Clip> {
        if let Some(clip) = self.loaded.get(name) {
            return Some(clip);
        }
        let family = self
            .lazy
            .iter()
            .find(|family| family.clips.iter().any(|(clip, _)| *clip == name))?;
        family
            .decoded
            .get_or_init(|| {
                let (document, buffers, _) =
                    import_glb(packed_glb(family.file)).expect("a clip family is valid glTF");
                let mut clips = read_clips(&document, &buffers, false, |node| {
                    let name = node.name().expect("shared animation targets a named joint");
                    *self
                        .nodes
                        .get(name)
                        .expect("shared animation joint exists in the character")
                });
                if let Some(poses) = self.secondary {
                    add_secondary(&mut clips, poses, |joint| self.nodes.get(joint).copied());
                }
                clips
            })
            .get(name)
    }

    #[cfg(test)]
    fn contains_key(&self, name: &str) -> bool {
        self.loaded.contains_key(name)
            || self
                .lazy
                .iter()
                .any(|family| family.clips.iter().any(|(clip, _)| *clip == name))
    }

    /// Every clip with its length in seconds: a lazy family's as its index declares them.
    fn durations(&self) -> impl Iterator<Item = (String, f32)> + '_ {
        let lazy = self.lazy.iter().flat_map(|family| family.clips.iter());
        self.loaded
            .iter()
            .map(|(name, clip)| (name.clone(), clip.duration))
            .chain(lazy.map(|&(name, duration)| (name.to_owned(), duration)))
    }
}

impl std::ops::Index<&str> for Clips {
    type Output = Clip;

    fn index(&self, name: &str) -> &Clip {
        self.get(name)
            .unwrap_or_else(|| panic!("the model has clip {name}"))
    }
}

/// Every animation of `document` as a clip, its channels bound to the model's nodes by `bind`;
/// morph weight channels are left out unless `weights`.
pub(super) fn read_clips(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    weights: bool,
    bind: impl Fn(gltf::Node) -> usize,
) -> BTreeMap<String, Clip> {
    let mut clips = BTreeMap::new();
    for animation in document.animations() {
        let mut channels = Vec::new();
        let mut duration = 0_f32;
        for channel in animation.channels() {
            let node = bind(channel.target().node());
            let reader = channel.reader(|b| Some(&buffers[b.index()]));
            let (Some(times), Some(outputs)) = (reader.read_inputs(), reader.read_outputs()) else {
                continue;
            };
            let times: Vec<f32> = times.collect();
            use gltf::animation::util::ReadOutputs as O;
            let (path, mut values): (Path, Vec<[f32; 4]>) = match outputs {
                O::Translations(v) => (
                    Path::Translation,
                    v.map(|[x, y, z]| [x, y, z, 0.]).collect(),
                ),
                O::Scales(v) => (Path::Scale, v.map(|[x, y, z]| [x, y, z, 0.]).collect()),
                O::Rotations(v) => (Path::Rotation, v.into_f32().collect()),
                O::MorphTargetWeights(_) if !weights => continue,
                // One weight per key: every mesh whose weights play has a single target.
                O::MorphTargetWeights(v) => {
                    let flat: Vec<f32> = v.into_f32().collect();
                    let per = (flat.len() / times.len().max(1)).max(1);
                    let first = flat.chunks(per).map(|w| [w[0], 0., 0., 0.]);
                    (Path::Weight, first.collect())
                }
            };
            let interpolation = channel.sampler().interpolation();
            if interpolation == gltf::animation::Interpolation::CubicSpline {
                // Keep each key's value; tangents are dropped for linear playback.
                values = values.as_chunks::<3>().0.iter().map(|k| k[1]).collect();
            }
            if times.is_empty() || values.len() < times.len() {
                continue;
            }
            duration = duration.max(*times.last().unwrap_or(&0.));
            channels.push(Channel {
                node,
                path,
                step: interpolation == gltf::animation::Interpolation::Step,
                times,
                values,
            });
        }
        let name = animation.name().unwrap_or_default();
        // Blender prefixes clips with their armature ("AnimalArmature|Walk").
        let name = name.rsplit('|').next().unwrap_or(name).to_owned();
        clips.insert(name, Clip { duration, channels });
    }
    clips
}

/// Plays each clip's cloth chain pose (`secondaryPose`, #500) as rotation channels of the chain
/// joints `node` finds.
fn add_secondary(
    clips: &mut BTreeMap<String, Clip>,
    poses: &BTreeMap<String, SecondaryPose>,
    node: impl Fn(&str) -> Option<usize>,
) {
    for (name, pose) in poses {
        let Some(clip) = clips.get_mut(name) else {
            continue;
        };
        if pose.sample_rate <= 0. {
            continue;
        }
        for (joint, rotations) in &pose.joints {
            let Some(node) = node(joint) else { continue };
            let times = (0..rotations.len())
                .map(|frame| frame as f32 / pose.sample_rate)
                .collect();
            clip.channels.push(Channel {
                node,
                path: Path::Rotation,
                step: false,
                times,
                values: rotations.clone(),
            });
        }
    }
}

impl Channel {
    pub(super) fn sample(&self, t: f32) -> [f32; 4] {
        let rotation = matches!(self.path, Path::Rotation);
        super::keyframes::sample(&self.times, &self.values, self.step, rotation, t)
    }
}

#[derive(Clone)]
struct Primitive {
    /// The glTF node drawing it, so a look can hide named parts (the Ranger's hood).
    node: Option<String>,
    /// Its material's name, so a hair tint can recolour it.
    material: Option<String>,
    /// Its material's authored linear base colour factor, which a recolour replaces.
    factor: [f32; 3],
    double_sided: bool,
    /// Its material's base alpha when blended (the venom flask's glass, #611), else 1.
    opacity: f32,
    /// Its material's emissive colour in sRGB (a staff's orb, the bomb's ember).
    emissive: [f32; 3],
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<Color3>,
    indices: Vec<u32>,
    /// Up to four (slot, weight) influences per vertex, slots into [`Model::slots`].
    influences: Vec<[(u16, f32); 4]>,
    /// Base-colour texture coordinates, so a head skin can be baked in place of the authored one.
    uvs: Arc<[[f32; 2]]>,
    /// Named morph targets (the face, age and build keys), shared between clones.
    targets: Arc<[Target]>,
    /// Its textured material when sampled per fragment (a creature, #1001, #1962); `colors` then
    /// hold only the colour factor and the file's vertex colour.
    texture: Option<DrawTexture>,
    /// Per-vertex tangents (xyz, w the bitangent sign) for the texture's normal map: a merged
    /// garment's (#1338), a creature's (#1962) or an item's (#1699); empty otherwise.
    tangents: Arc<[[f32; 4]]>,
    /// Its glTF primitive's index in its node's mesh, which a level of detail names it by.
    source: usize,
    /// Its index at each authored level of detail after lod0 (asset-tooling #995, #1735), finest
    /// first, over the same vertices: empty where a level leaves it out. None authored: it draws
    /// `indices` at every level.
    levels: Arc<[Vec<u32>]>,
}

/// One named morph target of a primitive: per-vertex position and normal offsets.
struct Target {
    name: String,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
}

/// Composed head textures (#1372) by their key, with the crop each covers in UV units.
type PaintedHeads = HashMap<String, Option<(DrawTexture, [f32; 4])>>;

fn painted_heads() -> &'static Mutex<PaintedHeads> {
    static PAINTED: OnceLock<Mutex<PaintedHeads>> = OnceLock::new();
    PAINTED.get_or_init(Mutex::default)
}

/// Drops the painted heads no model wears any more.
fn sweep_painted() {
    painted_heads()
        .lock()
        .expect("the painted head cache is not poisoned")
        .retain(|_, painted| {
            painted
                .as_ref()
                .is_none_or(|(texture, _)| Arc::strong_count(&texture.data) > 1)
        });
}

/// One imported model: rest hierarchy, skinned primitives and named clips.
#[derive(Clone)]
pub(super) struct Model {
    rest: Vec<Rest>,
    parents: Vec<Option<usize>>,
    /// Nodes ordered parents first.
    order: Vec<usize>,
    primitives: Vec<Primitive>,
    /// The joint palette's slots, shared by every primitive: driving node and its inverse
    /// bind matrix. An unskinned primitive's node is a slot with the identity.
    slots: Vec<(usize, M4)>,
    /// The sway chains (Atlas 6.6.39) this model's joints form, resolved on first use.
    chains: OnceLock<Arc<[ModelChain]>>,
    fight_rig: OnceLock<Option<Arc<fight::Rig>>>,
    /// Each primitive's bind-pose upload, built on first draw (#595).
    binds: OnceLock<Arc<[Option<Bind>]>>,
    /// Each primitive baked in the rest pose, for static draws, built on first draw.
    rests: OnceLock<Arc<[Option<Baked>]>>,
    clips: Arc<Clips>,
    /// Node names, for attaching items to joints.
    names: Vec<Option<String>>,
    /// Where each node sits for masked layers: in the upper body ([`UPPER_BODY_ROOT`]'s
    /// subtree) or not, and on which hand's fingers.
    joints: Vec<Joint>,
    /// Rest-clip bounds: lowest point and height along +Y, horizontal centre.
    pub floor: f32,
    pub height: f32,
    pub centre: [f32; 2],
    /// The `Head` joint, and the rest head centre's offset from it with the head's radius.
    head: Option<(usize, [f32; 3], f32)>,
    /// A humanoid figure on the one rig (parsed with the shared clips): drawn at the one figure
    /// scale, the collision height over the man's stature (#1332), not fitted by its own bounds.
    figure: bool,
    /// The extra root scale of a player body lifted to the one player stature (#1370, #1371):
    /// one over its `stature.ofMale` on the woman's body, 1 otherwise.
    pub(super) lift: f32,
    /// A dressed figure's levels of detail (#1735): the chain its primitives' `levels` switch by,
    /// as a whole. None draws every primitive at lod0.
    lods: Option<&'static FigureLods>,
    /// Per level after lod0, each primitive's bind-pose upload at that level, built on its first
    /// draw: None where the level leaves it out or it has no levels.
    level_binds: Arc<[LevelBinds]>,
}

/// A declared sway chain (`sway::Chain`) this model has: the nodes of its joints from the root
/// and how far its tip may swing, in radians.
#[derive(Clone, Debug)]
struct ModelChain {
    nodes: Vec<usize>,
    limit: f32,
}

/// `chain`'s longest prefix of joints this model has, as nodes; `None` when its root is missing.
fn bound_chain(names: &[Option<String>], chain: &sway::Chain) -> Option<ModelChain> {
    let nodes: Vec<usize> = chain
        .joints
        .iter()
        .map_while(|joint| names.iter().position(|n| n.as_deref() == Some(joint)))
        .collect();
    (!nodes.is_empty()).then_some(ModelChain {
        nodes,
        limit: chain.limit,
    })
}

const fn qconj(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

/// The rotation of a rigid transform (columns normalised) as a quaternion.
fn rotation_of(m: &M4) -> [f32; 4] {
    let len = |c: usize| {
        (m[c] * m[c] + m[c + 1] * m[c + 1] + m[c + 2] * m[c + 2])
            .sqrt()
            .max(1e-6)
    };
    let (sx, sy, sz) = (len(0), len(4), len(8));
    let (m00, m10, m20) = (m[0] / sx, m[1] / sx, m[2] / sx);
    let (m01, m11, m21) = (m[4] / sy, m[5] / sy, m[6] / sy);
    let (m02, m12, m22) = (m[8] / sz, m[9] / sz, m[10] / sz);
    kit::from_axes([m00, m10, m20], [m01, m11, m21], [m02, m12, m22])
}

/// The chains both figures' appearances declare (Atlas 6.6.39), once.
fn chain_table() -> &'static [sway::Chain] {
    static TABLE: OnceLock<Vec<sway::Chain>> = OnceLock::new();
    TABLE.get_or_init(|| {
        // The textured hair kit's braids (#1373) swing like the figures' own chains.
        let mut looks = vec![
            residents::look(Figure::Male),
            residents::look(Figure::Female),
        ];
        looks.extend(residents::textured_hair_looks());
        sway::chains_of(&looks)
    })
}

/// A primitive's bind pose as the renderer keeps it: its resource key, the mesh and its
/// per-vertex palette influences. Every figure of the model shares it (#595).
#[derive(Clone)]
struct Bind {
    key: ResourceKey,
    mesh: Arc<Mesh>,
    influences: Arc<Influences>,
}

/// A primitive baked in a fixed pose: its resource key and mesh.
type Baked = (ResourceKey, Arc<Mesh>);

/// One level of detail's per-primitive bind-pose uploads (#1735), built on first draw.
type LevelBinds = OnceLock<Arc<[Option<Baked>]>>;

/// The level of detail a dressed figure's nearest sun cascade casts at the least (#1735):
/// lod2, about a quarter of lod0's triangles, as the simplified proxy it replaces cast about
/// a third (#1335); the farther cascades cast its coarsest.
const SHADOW_NEAR_LEVEL: usize = 2;

/// `p`'s bind-pose mesh drawing `indices` over its vertices; None when its geometry is invalid.
fn bind_mesh(p: &Primitive, indices: Vec<u32>) -> Option<Mesh> {
    let to_vec3 = |v: &[f32; 3]| Vec3::new(v[0], v[1], v[2]);
    Mesh::with_attributes(
        p.positions.iter().map(to_vec3).collect(),
        indices,
        VertexAttributes {
            normals: Some(p.normals.iter().map(to_vec3).collect()),
            colors: Some(p.colors.clone()),
            uvs: p
                .texture
                .as_ref()
                .map(|_| p.uvs.iter().map(|uv| Vec2::new(uv[0], uv[1])).collect()),
            // A normal-mapped texture's frame (a merged garment's, #1338).
            tangents: (p.texture.as_ref().is_some_and(|t| t.normal.is_some())
                && p.tangents.len() == p.positions.len())
            .then(|| {
                p.tangents
                    .iter()
                    .map(|t| Tangent4::new(t[0], t[1], t[2], t[3]))
                    .collect()
            }),
        },
    )
    .ok()
}

/// Whether dressed figures draw their authored levels of detail (#1735): always, but for a review
/// timing the frame before them ([`review_figure_lods`]).
static AUTHORED_LEVELS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Review only: draws dressed figures at their authored levels of detail, or at lod0 with the
/// renderer's runtime levels as before them (#1735), for before/after timings in one process.
#[cfg(test)]
pub(crate) fn review_figure_lods(on: bool) {
    AUTHORED_LEVELS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// A generic body's chain of levels of detail (asset-tooling #995, #1735): the dressed figure
/// switches as a whole by the body's bounding sphere and the levels' `minScreenSize` and tiers,
/// all read from its descriptor, so a republished chain moves the switches without a change
/// here.
#[derive(Debug)]
pub(super) struct FigureLods {
    pub chain: mmorpg_presentation::lod::EntryLods,
}

/// A piece's authored levels of detail (asset-tooling #995, #1735) from its levels' glTF
/// (`<variant>.lods`): one scene per level after lod0, finest first, whose meshes draw lod0's
/// vertices with their own indices; a level's node is `<lod0 node>.<level>`, and its mesh's
/// `extras.lod0Primitives` names the lod0 primitive each of its primitives stands for.
#[derive(Debug, Default)]
pub(super) struct LevelIndices {
    /// The levels after lod0.
    pub levels: usize,
    /// Per lod0 node and glTF primitive, its index at each level; absent from a level: empty.
    by_primitive: HashMap<(String, usize), Vec<Vec<u32>>>,
}

impl LevelIndices {
    /// The levels in the GLB `bytes`; None when it is not one.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let gltf = gltf::Gltf::from_slice(bytes).ok()?;
        let buffers = gltf::import_buffers(&gltf.document, None, gltf.blob).ok()?;
        let scenes: Vec<String> = gltf
            .document
            .scenes()
            .map(|scene| scene.name().unwrap_or_default().to_owned())
            .collect();
        let mut by_primitive: HashMap<(String, usize), Vec<Vec<u32>>> = HashMap::new();
        for node in gltf.document.nodes() {
            let (Some(name), Some(mesh)) = (node.name(), node.mesh()) else {
                continue;
            };
            let Some((level, node)) = scenes.iter().enumerate().find_map(|(level, scene)| {
                Some((level, name.strip_suffix(scene)?.strip_suffix('.')?))
            }) else {
                continue;
            };
            let sources: Vec<usize> = mesh
                .extras()
                .as_ref()
                .and_then(|extras| serde_json::from_str::<serde_json::Value>(extras.get()).ok())
                .and_then(|extras| {
                    extras["lod0Primitives"].as_array().map(|list| {
                        list.iter()
                            .filter_map(|p| usize::try_from(p.as_u64()?).ok())
                            .collect()
                    })
                })
                .unwrap_or_default();
            for (primitive, &source) in mesh.primitives().zip(&sources) {
                let reader = primitive.reader(|b| Some(&buffers[b.index()]));
                let Some(indices) = reader.read_indices() else {
                    continue;
                };
                let levels = by_primitive
                    .entry((node.to_owned(), source))
                    .or_insert_with(|| vec![Vec::new(); scenes.len()]);
                levels[level].extend(indices.into_u32());
            }
        }
        Some(Self {
            levels: scenes.len(),
            by_primitive,
        })
    }

    /// The indices of glTF primitive `primitive` of lod0 node `node` at each level: empty at
    /// every level that leaves it out.
    pub fn of(&self, node: &str, primitive: usize) -> Vec<Vec<u32>> {
        self.by_primitive
            .get(&(node.to_owned(), primitive))
            .cloned()
            .unwrap_or_else(|| vec![Vec::new(); self.levels])
    }
}

/// Skips a test because `what` (with its verb) not fetched, which only `MMORPG_ALLOW_MISSING_BUNDLES=1` allows
/// (#1158): the skip is printed, never silent.
#[cfg(test)]
#[track_caller]
fn skip_unfetched(what: &str) {
    assert_eq!(
        std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
        Ok("1"),
        "{what} not fetched: run scripts/fetch-kits.sh"
    );
    eprintln!("SKIPPED: {what} not fetched");
}

/// A joint transform as its position and rotation.
fn frame_of(m: &M4) -> Frame {
    Frame {
        p: [m[12], m[13], m[14]].map(f64::from),
        q: rotation_of(m).map(f64::from),
    }
}

/// What a parse does with a glTF's texture maps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Maps {
    /// The base-colour texels go into the vertex colours.
    Baked,
    /// Each material keeps its maps for the renderer to sample.
    Sampled,
    /// None is decoded.
    Unread,
}

impl Model {
    pub fn parse(bytes: &[u8], rest_clip: &'static str) -> Result<Self, gltf::Error> {
        Self::parse_with_clips(bytes.into(), rest_clip, None, Maps::Baked)
    }

    /// [`Self::parse`] keeping each textured glTF material whole for per-fragment sampling at the
    /// mesh's UVs (#1001) instead of baking its base-colour texels into the vertex colours: its
    /// base colour, normal, metallic-roughness, occlusion and emissive maps, its factors and its
    /// alpha cutoff, the normal map in the file's tangents or, without them, in tangents
    /// generated over the UVs. The creatures, whose fur, hide and bone detail lies in their maps
    /// (#1962), and the held and worn equipment (#1699), whose painted atlases (asset-tooling
    /// #969) carry wood grain, worn steel and leather.
    pub fn parse_textured(bytes: &[u8], rest_clip: &'static str) -> Result<Self, gltf::Error> {
        Self::parse_with_clips(bytes.into(), rest_clip, None, Maps::Sampled)
    }

    /// [`Self::parse`] without decoding the images, for a model nobody sees: its textured
    /// materials keep their factors' colour.
    pub fn parse_shape(bytes: &[u8], rest_clip: &'static str) -> Result<Self, gltf::Error> {
        Self::parse_with_clips(bytes.into(), rest_clip, None, Maps::Unread)
    }

    /// The glTF `bytes` with its `maps` taken up that way and `library`'s clips.
    fn parse_with_clips(
        bytes: Cow<'_, [u8]>,
        rest_clip: &'static str,
        library: Option<&ClipLibrary>,
        maps: Maps,
    ) -> Result<Self, gltf::Error> {
        let (document, buffers) = open_glb(bytes)?;
        let textured = maps == Maps::Sampled;
        // Each image is decoded once it is read, and uploads once however many materials, levels
        // and models sample it: a part of a kit whose atlas another part brought decodes none.
        let decoded: Vec<std::cell::OnceCell<gltf::image::Data>> =
            document.images().map(|_| Default::default()).collect();
        let image = |index: usize| -> gltf::Result<&gltf::image::Data> {
            if let Some(image) = decoded[index].get() {
                return Ok(image);
            }
            let source = document.images().nth(index).expect("an image of the glTF");
            let image = decode_glb_image(source, &buffers)?;
            Ok(decoded[index].get_or_init(|| image))
        };
        let upload = |index: usize, linear: bool| {
            shared_upload(&document, &buffers, || image(index).ok(), index, linear)
        };
        let count = document.nodes().len();
        let mut rest = Vec::with_capacity(count);
        let mut parents = vec![None; count];
        for node in document.nodes() {
            let (t, r, s) = node.transform().decomposed();
            rest.push(Rest { t, r, s });
            for child in node.children() {
                parents[child.index()] = Some(node.index());
            }
        }
        let mut order = Vec::with_capacity(count);
        let mut stack: Vec<_> = (0..count).filter(|&n| parents[n].is_none()).collect();
        stack.reverse();
        while let Some(n) = stack.pop() {
            order.push(n);
            let node = document.nodes().nth(n).expect("node index in range");
            stack.extend(node.children().map(|c| c.index()));
        }
        let mut primitives = Vec::new();
        let mut model_slots: Vec<(usize, M4)> = Vec::new();
        for node in document.nodes() {
            let Some(mesh) = node.mesh() else { continue };
            let node_slots: Vec<(usize, M4)> = match node.skin() {
                Some(skin) => {
                    let reader = skin.reader(|b| Some(&buffers[b.index()]));
                    let inverse: Vec<M4> = reader.read_inverse_bind_matrices().map_or_else(
                        || vec![IDENTITY; skin.joints().count()],
                        |m| {
                            m.map(|c| std::array::from_fn(|i| c[i / 4][i % 4]))
                                .collect()
                        },
                    );
                    skin.joints().map(|j| j.index()).zip(inverse).collect()
                }
                None => vec![(node.index(), IDENTITY)],
            };
            // The node's slots in the model's one palette; a quantized mesh's skin shares the
            // slots of the joints the palette has, its dequantization folded into its vertices.
            let shape = BindShape::of(&model_slots, &node_slots);
            let remap = shape.slots(&mut model_slots, &node_slots);
            let skinned = node.skin().is_some();
            // Blender's exporter names the targets in the mesh's `extras.targetNames`.
            let target_names: Vec<String> = mesh
                .extras()
                .as_ref()
                .and_then(|extras| serde_json::from_str::<serde_json::Value>(extras.get()).ok())
                .map(|extras| strings(&extras["targetNames"]))
                .unwrap_or_default();
            for primitive in mesh.primitives() {
                let reader = primitive.reader(|b| Some(&buffers[b.index()]));
                let Some(positions) = reader.read_positions() else {
                    continue;
                };
                let positions: Vec<[f32; 3]> = positions.map(|p| shape.point(p)).collect();
                let normals: Vec<[f32; 3]> = reader
                    .read_normals()
                    .map_or_else(|| vec![[0., 1., 0.]; positions.len()], Iterator::collect);
                let pbr = primitive.material().pbr_metallic_roughness();
                let base = pbr.base_color_factor();
                let factor = [srgb(base[0]), srgb(base[1]), srgb(base[2])];
                // A textured material bakes its base-colour texel at each vertex's UV.
                let texture = pbr
                    .base_color_texture()
                    .filter(|_| maps != Maps::Unread)
                    .map(|info| info.texture().source().index());
                let uvs: Arc<[[f32; 2]]> = reader
                    .read_tex_coords(0)
                    .map_or_else(|| Arc::from([]), |uvs| uvs.into_f32().collect());
                let object_space = crate::nature::object_space_normals(&primitive.material());
                // Or keeps it for the renderer to sample per fragment.
                let sampled = texture
                    .filter(|_| textured && uvs.len() == positions.len())
                    .and_then(|index| {
                        let (id, data) = upload(index, false)?;
                        let map = |texture: Option<gltf::Texture<'_>>, linear: bool| {
                            let (id, data) = upload(texture?.source().index(), linear)?;
                            Some(MaterialMap { id, data })
                        };
                        let material = primitive.material();
                        Some(DrawTexture {
                            id,
                            data,
                            roughness: pbr.roughness_factor(),
                            metallic: pbr.metallic_factor(),
                            normal: map(material.normal_texture().map(|t| t.texture()), true),
                            normal_space: if object_space {
                                NormalMapSpace::Object
                            } else {
                                NormalMapSpace::Tangent
                            },
                            metallic_roughness: map(
                                pbr.metallic_roughness_texture().map(|t| t.texture()),
                                true,
                            ),
                            occlusion: map(material.occlusion_texture().map(|t| t.texture()), true),
                            emissive: map(material.emissive_texture().map(|t| t.texture()), false),
                            // The cutoff is on the texel times the factor's alpha.
                            alpha_cutoff: (material.alpha_mode()
                                == gltf::material::AlphaMode::Mask)
                                .then(|| material.alpha_cutoff().unwrap_or(0.5) / base[3]),
                        })
                    });
                let texture = texture
                    .filter(|_| sampled.is_none())
                    .map(image)
                    .transpose()?;
                let colors = match texture {
                    Some(image) if uvs.len() == positions.len() => uvs
                        .iter()
                        .map(|&uv| {
                            let texel = sample(image, uv);
                            Color3::new(
                                texel[0] * factor[0],
                                texel[1] * factor[1],
                                texel[2] * factor[2],
                            )
                        })
                        .collect(),
                    // A whole material's factor times the file's linear vertex colour (#1962).
                    _ => match reader.read_colors(0).filter(|_| textured) {
                        Some(colors) => colors
                            .into_rgb_f32()
                            .map(|c| {
                                let c: [f32; 3] = std::array::from_fn(|i| srgb(base[i] * c[i]));
                                Color3::new(c[0], c[1], c[2])
                            })
                            .collect(),
                        None => {
                            vec![Color3::new(factor[0], factor[1], factor[2]); positions.len()]
                        }
                    },
                };
                let targets: Arc<[Target]> = reader
                    .read_morph_targets()
                    .zip(&target_names)
                    .map(|((positions, normals, _), name)| Target {
                        name: name.clone(),
                        positions: positions.map_or_else(Vec::new, |deltas| {
                            deltas.map(|d| shape.offset(d)).collect()
                        }),
                        normals: normals.map_or_else(Vec::new, Iterator::collect),
                    })
                    .collect();
                let indices: Vec<u32> = reader.read_indices().map_or_else(
                    || (0..u32::try_from(positions.len()).unwrap_or(0)).collect(),
                    |i| i.into_u32().collect(),
                );
                // A normal map's frame: the file's, which the map was baked in (#1962), or one over
                // the UVs it is painted at (#1699); a map in object space needs none.
                let tangents: Arc<[[f32; 4]]> =
                    if !object_space && sampled.as_ref().is_some_and(|t| t.normal.is_some()) {
                        reader
                            .read_tangents()
                            .map(Iterator::collect::<Vec<_>>)
                            .filter(|tangents| tangents.len() == positions.len())
                            .unwrap_or_else(|| {
                                mmorpg_presentation::units::garments::tangents(
                                    &positions, &normals, &uvs, &indices,
                                )
                            })
                            .into()
                    } else {
                        Arc::from([])
                    };
                let slot = |j: u16| remap[usize::from(j).min(remap.len() - 1)];
                let influences = match (skinned, reader.read_joints(0), reader.read_weights(0)) {
                    (true, Some(joints), Some(weights)) => joints
                        .into_u16()
                        .zip(weights.into_f32())
                        .map(|(j, w)| std::array::from_fn(|i| (slot(j[i]), w[i])))
                        .collect(),
                    _ => vec![
                        [(slot(0), 1.), (slot(0), 0.), (slot(0), 0.), (slot(0), 0.)];
                        positions.len()
                    ],
                };
                primitives.push(Primitive {
                    node: node.name().map(str::to_owned),
                    material: primitive.material().name().map(str::to_owned),
                    factor: [base[0], base[1], base[2]],
                    double_sided: primitive.material().double_sided(),
                    opacity: match primitive.material().alpha_mode() {
                        gltf::material::AlphaMode::Blend => base[3],
                        _ => 1.,
                    },
                    emissive: primitive.material().emissive_factor().map(srgb),
                    positions,
                    normals,
                    colors,
                    indices,
                    influences,
                    uvs,
                    targets,
                    texture: sampled,
                    tangents,
                    source: primitive.index(),
                    levels: Arc::from([]),
                });
            }
        }
        let names: Vec<_> = document
            .nodes()
            .map(|node| node.name().map(str::to_owned))
            .collect();
        let clips = match library {
            Some(library) => {
                let mut nodes = BTreeMap::new();
                for (index, name) in names.iter().enumerate() {
                    if let Some(name) = name {
                        nodes.entry(name.clone()).or_insert(index);
                    }
                }
                let (base, buffers, _) = import_glb(&library.base)?;
                let loaded = read_clips(&base, &buffers, false, |node| {
                    let name = node.name().expect("shared animation targets a named joint");
                    *nodes
                        .get(name)
                        .expect("shared animation joint exists in the character")
                });
                let lazy = library
                    .families
                    .iter()
                    .map(|&(file, clips)| LazyFamily {
                        file,
                        clips,
                        decoded: OnceLock::new(),
                    })
                    .collect();
                Clips {
                    loaded,
                    lazy,
                    nodes,
                    secondary: None,
                }
            }
            None => Clips {
                loaded: read_clips(&document, &buffers, false, |node| node.index()),
                ..Clips::default()
            },
        };
        // Parents come first in `order`, so a child inherits its parent's region.
        let mut joints = vec![Joint::default(); count];
        for &node in &order {
            let name = names[node].as_deref().unwrap_or_default();
            let upper =
                name == UPPER_BODY_ROOT || parents[node].is_some_and(|parent| joints[parent].upper);
            joints[node] = Joint::new(name, upper);
        }
        let mut model = Self {
            rest,
            parents,
            order,
            primitives,
            slots: model_slots,
            chains: OnceLock::new(),
            fight_rig: OnceLock::new(),
            binds: OnceLock::new(),
            rests: OnceLock::new(),
            clips: Arc::new(clips),
            names,
            joints,
            floor: 0.,
            height: 1.,
            centre: [0.; 2],
            head: None,
            figure: library.is_some(),
            lift: 1.,
            lods: None,
            level_binds: Arc::from([]),
        };
        let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
        let rest_pose = model.globals(&[Layer::single(rest_clip, 0.)]);
        for p in model
            .posed(&rest_pose)
            .iter()
            .flatten()
            .flat_map(Mesh::vertices)
        {
            for (i, v) in [p.x, p.y, p.z].into_iter().enumerate() {
                min[i] = min[i].min(v);
                max[i] = max[i].max(v);
            }
        }
        if min[1] < max[1] {
            model.floor = min[1];
            model.height = max[1] - min[1];
            model.centre = [(min[0] + max[0]) * 0.5, (min[2] + max[2]) * 0.5];
        }
        model.head = model.rest_head(&document, rest_clip);
        Ok(model)
    }

    /// The model with each clip's cloth chain pose (`secondaryPose`, #500) played as rotation
    /// channels of the chain joints it has, like the browser's mixer tracks; the spring
    /// (`globals_swung`, #498) swings the chain around whatever the sampled pose then is.
    fn with_secondary(mut self, poses: &'static BTreeMap<String, SecondaryPose>) -> Self {
        let names = self.names.clone();
        let node = |joint: &str| names.iter().position(|n| n.as_deref() == Some(joint));
        let clips = Arc::make_mut(&mut self.clips);
        add_secondary(&mut clips.loaded, poses, node);
        // A family decoded later takes its poses then.
        clips.secondary = Some(poses);
        self
    }

    /// Vertices mostly bound to the `Head` joint, measured in the rest pose.
    fn rest_head(
        &self,
        document: &gltf::Document,
        clip: &'static str,
    ) -> Option<(usize, [f32; 3], f32)> {
        let joint = document.nodes().find(|n| n.name() == Some("Head"))?.index();
        let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
        let globals = self.globals(&[Layer::single(clip, 0.)]);
        for (posed, p) in self.posed(&globals).iter().zip(&self.primitives) {
            let Some(posed) = posed else { continue };
            for (q, weights) in posed.vertices().iter().zip(&p.influences) {
                let main = weights.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
                if self.slots.get(usize::from(main.0)).map(|s| s.0) != Some(joint) {
                    continue;
                }
                for (i, v) in [q.x, q.y, q.z].into_iter().enumerate() {
                    min[i] = min[i].min(v);
                    max[i] = max[i].max(v);
                }
            }
        }
        if min[0] > max[0] {
            return None;
        }
        let at = globals[joint];
        let centre: [f32; 3] = std::array::from_fn(|i| (min[i] + max[i]) * 0.5);
        let radius = (0..3).map(|i| (max[i] - min[i]) * 0.5).fold(0., f32::max);
        Some((
            joint,
            std::array::from_fn(|i| centre[i] - at[12 + i]),
            radius,
        ))
    }

    /// Model-to-world placement: scaled to `height` metres, lowest rest point on `root`. A
    /// humanoid figure takes the one figure scale (#1332), so an NPC woman keeps her stature; a
    /// player body is lifted by its `lift` to the one player stature (#1370, #1371).
    pub fn placement(&self, root: Frame, height: f64) -> three_d_animation::Mat4 {
        let scale = if self.figure {
            mmorpg_presentation::units::garments::figure_scale(height) * f64::from(self.lift)
        } else {
            height / f64::from(self.height)
        };
        let mut placement = three_d_animation::Mat4 {
            elements: model(root, [scale; 3]),
        };
        let offset = [-self.centre[0], -self.floor, -self.centre[1]].map(f64::from);
        let m = &mut placement.elements;
        for r in 0..3 {
            let shift: f64 = (0..3).map(|k| f64::from(m[k * 4 + r]) * offset[k]).sum();
            m[12 + r] += shift as f32;
        }
        placement
    }

    /// Every clip with its length in seconds.
    pub fn clip_durations(&self) -> impl Iterator<Item = (String, f32)> + '_ {
        self.clips.durations()
    }

    /// Joint transforms for a layered pose (Atlas 6.6.45), the same weighting as three.js's
    /// mixer: each joint property takes the weighted average of the layers that drive and
    /// animate it, and a total weight below 1 leaves the remainder at rest. An empty pose rests.
    fn globals(&self, pose: &[Layer]) -> Vec<M4> {
        self.globals_of(&self.locals(pose))
    }

    /// [`Self::globals`] with the off hand on a two-handed `hold`'s haft (#1718).
    #[cfg(test)]
    fn globals_holding(&self, pose: &[Layer], hold: Option<&Hold>) -> Vec<M4> {
        let mut local = self.locals(pose);
        if let Some(hold) = hold {
            self.fit_offhand(&mut local, pose, hold);
        }
        self.globals_of(&local)
    }

    /// The left arm's nodes: what it hangs from, the upper arm, the lower arm and the hand.
    fn left_arm(&self) -> Option<[usize; 4]> {
        let upper = self.node("upperarm_l")?;
        Some([
            self.parents[upper]?,
            upper,
            self.node("lowerarm_l")?,
            self.node("hand_l")?,
        ])
    }

    /// Fits the left arm of the local transforms `local` to a two-handed `hold` (#1718,
    /// [`grip::offhand_fit`]) by as much as the pose's grips hold the shaft
    /// ([`grip::offhand_weight`]); a pose without both grips keeps the clip's arm.
    fn fit_offhand(&self, local: &mut [Rest], pose: &[Layer], hold: &Hold) {
        let (joint, socket, point, offhand) = match *hold {
            Hold::TwoHanded {
                joint,
                socket,
                point,
                offhand,
            } => (joint, socket, point, offhand),
            Hold::Clear { socket, points } => {
                self.fit_clear(local, pose, &socket, points);
                return;
            }
        };
        let hold = (joint, socket, point, offhand);
        let weight = grip::offhand_weight(pose);
        if weight <= 0. {
            return;
        }
        let (Some(main), Some(arm)) = (self.node(hold.0), self.left_arm()) else {
            return;
        };
        let globals = self.globals_of(local);
        let held = frame_of(&mul(&globals[main], &hold.1));
        let frames = arm.map(|i| frame_of(&globals[i]));
        let at = |name: &str| self.node(name).map(|node| frame_of(&globals[node]).p);
        let trunk = match (at("pelvis"), at("spine_03"), at("neck_01")) {
            (Some(pelvis), Some(chest), Some(neck)) => grip::trunk([pelvis, chest, neck]).to_vec(),
            _ => Vec::new(),
        };
        if let Some(rotations) = grip::offhand_fit(
            frames,
            held,
            hold.2.map(f64::from),
            frame_of(&hold.3),
            &trunk,
            weight,
        ) {
            for (&node, q) in arm[1..].iter().zip(rotations) {
                local[node].r = q.map(|v| v as f32);
            }
        }
    }

    /// The body's surface (#1718 slice 2b, `surface::body`) in the pose `globals`, model space;
    /// `None` for a figure without the skeleton's joints.
    fn surface_of(&self, globals: &[M4]) -> Option<surface::Body> {
        let joints = self.body_joints(globals)?;
        Some(surface::body(joints).dressed(&self.shell()?))
    }

    /// The skeleton's [`surface::BODY_JOINTS`] in the pose `globals`, model space.
    fn body_joints(&self, globals: &[M4]) -> Option<[[f64; 3]; 7]> {
        let mut joints = [[0.; 3]; 7];
        for (at, name) in joints.iter_mut().zip(surface::BODY_JOINTS) {
            let g = &globals[self.node(name)?];
            *at = [g[12], g[13], g[14]].map(f64::from);
        }
        Some(joints)
    }

    /// How far this figure's clothes reach over its body (#1718 slice 2b, `surface::shell`).
    fn shell(&self) -> Option<[[f64; surface::SHELL_BINS]; 4]> {
        self.rest_body().map(|rest| rest.shell)
    }

    /// This figure's trunk and thigh vertices in its rest pose (#1718 slice 2b), the clothes and
    /// plates its trunk and thighs carry, and how far they reach over its body
    /// (`surface::shell`): measured once.
    fn rest_body(&self) -> Option<&'static RestBody> {
        type Bodies = HashMap<usize, Option<&'static RestBody>>;
        static BODIES: OnceLock<Mutex<Bodies>> = OnceLock::new();
        let key = std::ptr::from_ref(self) as usize;
        let bodies = BODIES.get_or_init(Mutex::default);
        if let Some(&known) = bodies
            .lock()
            .expect("the rest bodies are not poisoned")
            .get(&key)
        {
            return known;
        }
        let rest = self.globals(&[]);
        let measured = self.body_joints(&rest).map(|joints| {
            let bare = surface::body(joints);
            let slots: Vec<usize> = surface::SHELL_JOINTS
                .iter()
                .filter_map(|name| {
                    let node = self.node(name)?;
                    self.slots.iter().position(|&(of, _)| of == node)
                })
                .collect();
            let palette = self.palette(&rest);
            let all: Vec<[f64; 3]> = self
                .primitives
                .iter()
                .flat_map(|primitive| primitive.positions.iter().zip(&primitive.influences))
                .filter_map(|(position, influences)| {
                    let &(slot, _) = influences
                        .iter()
                        .filter(|(_, weight)| *weight > 0.)
                        .max_by(|a, b| a.1.total_cmp(&b.1))?;
                    slots.contains(&usize::from(slot)).then(|| {
                        let m = &palette[usize::from(slot)];
                        std::array::from_fn(|r| {
                            f64::from(
                                m[r] * position[0]
                                    + m[4 + r] * position[1]
                                    + m[8 + r] * position[2]
                                    + m[12 + r],
                            )
                        })
                    })
                })
                .collect();
            let step = all.len().div_ceil(CONTACT_POINTS).max(1);
            let points: Vec<[f64; 3]> = all.iter().copied().step_by(step).collect();
            &*Box::leak(Box::new(RestBody {
                shell: surface::shell(&bare, &all),
                points,
            }))
        });
        bodies
            .lock()
            .expect("the rest bodies are not poisoned")
            .insert(key, measured);
        measured
    }
    /// Keeps a book resting on the left hand out of the body (#1718 slice 2b,
    /// `surface::clear_fit`), by as much as the hand holds it.
    fn fit_clear(&self, local: &mut [Rest], pose: &[Layer], socket: &M4, points: &[[f32; 3]]) {
        let weight = surface::book_weight(pose);
        if weight <= 0. {
            return;
        }
        let Some(arm) = self.left_arm() else {
            return;
        };
        let globals = self.globals_of(local);
        let Some(body) = self.surface_of(&globals) else {
            return;
        };
        let held = mul(&globals[arm[3]], socket);
        let world: Vec<[f64; 3]> = points
            .iter()
            .map(|p| {
                std::array::from_fn(|r| {
                    f64::from(
                        held[r] * p[0] + held[4 + r] * p[1] + held[8 + r] * p[2] + held[12 + r],
                    )
                })
            })
            .collect();
        let frames = arm.map(|i| frame_of(&globals[i]));
        if let Some(rotations) = surface::clear_fit(frames, &world, &body, weight) {
            for (&node, q) in arm[1..].iter().zip(rotations) {
                local[node].r = q.map(|v| v as f32);
            }
        }
    }

    /// `socket`, an item's place on `joint`, seated on this figure's body in its rest pose
    /// (#1718 slice 2b, `surface::seat_place`): touching the body where it lies, and, `across` the
    /// back, a long haft or blade first laid from the right hip to the left shoulder. `points`
    /// are the item's vertices in its own frame; the socket as it is for a figure without the
    /// skeleton's joints.
    fn seat(&self, joint: &str, socket: &M4, points: &[[f32; 3]], across: bool) -> M4 {
        let rest = self.globals(&[]);
        let (Some(node), Some(body), Some(rest_body)) =
            (self.node(joint), self.surface_of(&rest), self.rest_body())
        else {
            return *socket;
        };
        let at = |name: &str| {
            self.node(name)
                .map(|node| [rest[node][12], rest[node][13], rest[node][14]].map(f64::from))
        };
        let diagonal = across
            .then(|| Some((at("thigh_r")?, at("upperarm_l")?)))
            .flatten();
        let seating = surface::Seating {
            body: &body,
            contact: &rest_body.points,
            diagonal,
        };
        let points: Vec<[f64; 3]> = points.iter().map(|p| p.map(f64::from)).collect();
        surface::seat_place(
            &socket.map(f64::from),
            &rest[node].map(f64::from),
            &points,
            &seating,
        )
        .map(|value| value as f32)
    }

    /// Up to `most` of this model's vertices in its rest pose, sampled evenly: an item's shape
    /// in its own frame (its origin its grip).
    fn rest_points(&self, most: usize) -> Vec<[f32; 3]> {
        let all: Vec<[f32; 3]> = self
            .rests()
            .iter()
            .flatten()
            .flat_map(|(_, mesh)| mesh.vertices())
            .map(|p| [p.x, p.y, p.z])
            .collect();
        let step = all.len().div_ceil(most.max(1)).max(1);
        all.into_iter().step_by(step).collect()
    }

    /// The chains the model's joints form (Atlas 6.6.39), as declared: resolved once per model,
    /// empty for a model with none.
    fn chains(&self) -> &[ModelChain] {
        self.chains.get_or_init(|| {
            chain_table()
                .iter()
                .filter_map(|chain| bound_chain(&self.names, chain))
                .collect()
        })
    }

    /// Joint transforms for a layered pose with each chain joint also turned by `swing` about
    /// its sampled rotation (Atlas 6.6.39, #498). `frame` is this model's rotation in the
    /// character's model frame, which `swing` is expressed in: the identity for the character,
    /// an item's socket for a hairstyle or beard. A chain's parent and nothing above it moves,
    /// so the body and the items on it are unaffected.
    fn globals_swung(&self, pose: &[Layer], swing: sway::Swing, frame: [f32; 4]) -> Vec<M4> {
        self.swung(pose, swing, frame).1
    }

    /// The local transforms and joint transforms of [`Self::globals_swung`].
    fn swung(&self, pose: &[Layer], swing: sway::Swing, frame: [f32; 4]) -> (Vec<Rest>, Vec<M4>) {
        let mut local = self.locals(pose);
        let globals = self
            .swing_locals(&mut local, swing, frame)
            .unwrap_or_else(|| self.globals_of(&local));
        (local, globals)
    }

    /// Turns the chain joints of the local transforms `local` by `swing` (see
    /// [`Self::globals_swung`]) and returns the joint transforms; `None`, leaving `local` as it
    /// is, when the model has no chains or `swing` is at rest.
    fn swing_locals(
        &self,
        local: &mut [Rest],
        swing: sway::Swing,
        frame: [f32; 4],
    ) -> Option<Vec<M4>> {
        if self.chains().is_empty() || swing.chain == [[0.; 2]; sway::CHAIN_DEPTH] {
            return None;
        }
        let chains = self.chains();
        let mut swung: Vec<Option<(usize, usize)>> = vec![None; self.rest.len()];
        for (index, chain) in chains.iter().enumerate() {
            for (depth, &node) in chain.nodes.iter().enumerate().take(sway::CHAIN_DEPTH) {
                swung[node] = Some((index, depth));
            }
        }
        walked();
        let mut globals = vec![IDENTITY; self.rest.len()];
        for &n in &self.order {
            if let Some((chain, depth)) = swung[n] {
                let chain = &chains[chain];
                let turn = sway::chain_turn(swing.chain[depth], chain.limit, chain.nodes.len());
                let parent =
                    self.parents[n].map_or(frame, |p| kit::qm(frame, rotation_of(&globals[p])));
                let delta = kit::qm(kit::qm(qconj(parent), turn), parent);
                let turned = kit::qm(delta, local[n].r);
                let len = turned.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
                local[n].r = turned.map(|v| v / len);
            }
            let l = trs(local[n].t, local[n].r, local[n].s);
            globals[n] = self.parents[n].map_or(l, |p| mul(&globals[p], &l));
        }
        Some(globals)
    }

    /// The figure posed once for a frame (#1421): the joint transforms its sockets, head and
    /// hands are read from (chains at rest, as [`Self::joint`] reads them) and the palette its
    /// own draws share (chains swung by `swing`). Every item, plate and label of the figure reads
    /// this one pose instead of posing the figure again.
    pub fn frame_pose(&self, pose: &[Layer], swing: sway::Swing) -> Posed {
        self.frame_pose_holding(pose, swing, None)
    }

    /// [`Self::frame_pose`] with the off hand on a two-handed `hold`'s haft (#1718).
    pub fn frame_pose_holding(
        &self,
        pose: &[Layer],
        swing: sway::Swing,
        hold: Option<&Hold>,
    ) -> Posed {
        let mut local = self.locals(pose);
        if let Some(hold) = hold {
            self.fit_offhand(&mut local, pose, hold);
        }
        let globals = self.globals_of(&local);
        let palette = match self.swing_locals(&mut local, swing, [0., 0., 0., 1.]) {
            Some(swung) => self.palette(&swung),
            None => self.palette(&globals),
        };
        Posed { globals, palette }
    }

    /// The model-space transform of the named joint in a pose made by [`Self::frame_pose`].
    pub fn joint_posed(&self, name: &str, posed: &Posed) -> Option<three_d_animation::Mat4> {
        let index = self.node(name)?;
        let mut joint = three_d_animation::Mat4::IDENTITY;
        joint.elements = *posed.globals.get(index)?;
        Some(joint)
    }

    /// The posed head centre and radius in model space, following the head joint, in a pose made by
    /// [`Self::frame_pose`].
    pub fn head_posed(&self, posed: &Posed) -> Option<([f32; 3], f32)> {
        let (joint, offset, radius) = self.head?;
        let at = posed.globals.get(joint)?;
        Some((std::array::from_fn(|i| at[12 + i] + offset[i]), radius))
    }

    /// Draws of the figure `id` in a pose made by [`Self::frame_pose`] under `placement`, without
    /// the primitives of the `hidden` glTF nodes.
    pub fn draws_posed(
        &self,
        id: &DrawKey,
        placement: three_d_animation::Mat4,
        posed: &Posed,
        tint: Option<[f32; 3]>,
        hidden: &[String],
    ) -> Vec<SceneDraw> {
        self.skinned_draws(id, placement, Arc::clone(&posed.palette), tint, hidden)
    }

    /// Turns [`UPPER_BODY_ROOT`] `radians` up about the model's +X axis (its facing is +Z),
    /// as the browser's `bendUpperBody` does (#1315).
    fn bend(&self, local: &mut [Rest], radians: f32) {
        let Some(spine) = self.node(UPPER_BODY_ROOT) else {
            return;
        };
        let Some(parent) = self.parents[spine] else {
            return;
        };
        let parent = rotation_of(&self.globals_of(local)[parent]);
        let half = -radians / 2.;
        let turn = [half.sin(), 0., 0., half.cos()];
        let delta = kit::qm(kit::qm(qconj(parent), turn), parent);
        let turned = kit::qm(delta, local[spine].r);
        let len = turned.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
        local[spine].r = turned.map(|v| v / len);
    }

    /// Joint transforms for each node's local transform.
    fn globals_of(&self, local: &[Rest]) -> Vec<M4> {
        walked();
        let mut globals = vec![IDENTITY; self.rest.len()];
        for &n in &self.order {
            let l = trs(local[n].t, local[n].r, local[n].s);
            globals[n] = self.parents[n].map_or(l, |p| mul(&globals[p], &l));
        }
        globals
    }

    /// Each node's local transform in a layered pose.
    fn locals(&self, pose: &[Layer]) -> Vec<Rest> {
        // A strike's bend (#1315) turns the upper body about the model's +X once posed.
        if let Some(bend) = pose.iter().find(|layer| layer.clip == BEND_CLIP) {
            let rest: Vec<Layer> = pose
                .iter()
                .filter(|layer| layer.clip != BEND_CLIP)
                .copied()
                .collect();
            let mut local = self.locals(&rest);
            self.bend(&mut local, bend.time);
            return local;
        }
        let mut local = self.rest.clone();
        if let [layer] = pose
            && layer.weight >= 1.
            && layer.mask == Mask::All
        {
            if let Some(clip) = self.clips.get(layer.clip) {
                for channel in &clip.channels {
                    let v = channel.sample(layer.time);
                    let r = &mut local[channel.node];
                    match channel.path {
                        Path::Translation => r.t = [v[0], v[1], v[2]],
                        Path::Rotation => r.r = v,
                        Path::Scale => r.s = [v[0], v[1], v[2]],
                        Path::Weight => {}
                    }
                }
            }
        } else if !pose.is_empty() {
            // Per node and path: the weighted sum and the total weight.
            let mut sums = vec![[([0f32; 4], 0f32); 3]; self.rest.len()];
            let gripped = gripped(pose);
            for layer in pose {
                let Some(clip) = self.clips.get(layer.clip) else {
                    continue;
                };
                for channel in &clip.channels {
                    if !layer.mask.drives(self.joints[channel.node], gripped) {
                        continue;
                    }
                    let mut v = channel.sample(layer.time);
                    let index = match channel.path {
                        Path::Translation => 0,
                        Path::Rotation => {
                            // Quaternions average on the rest rotation's hemisphere.
                            let rest = self.rest[channel.node].r;
                            if v.iter().zip(&rest).map(|(a, b)| a * b).sum::<f32>() < 0. {
                                v = v.map(|x| -x);
                            }
                            1
                        }
                        Path::Scale => 2,
                        Path::Weight => continue,
                    };
                    let (sum, weight) = &mut sums[channel.node][index];
                    for (s, x) in sum.iter_mut().zip(v) {
                        *s += x * layer.weight;
                    }
                    *weight += layer.weight;
                }
            }
            for (r, sums) in local.iter_mut().zip(&sums) {
                let mix = |(sum, weight): ([f32; 4], f32), rest: [f32; 4]| -> [f32; 4] {
                    let fill = (1. - weight).max(0.);
                    let total = weight.max(1.);
                    std::array::from_fn(|i| (sum[i] + rest[i] * fill) / total)
                };
                let extend = |v: [f32; 3]| [v[0], v[1], v[2], 0.];
                if sums[0].1 > 0. {
                    let t = mix(sums[0], extend(r.t));
                    r.t = [t[0], t[1], t[2]];
                }
                if sums[1].1 > 0. {
                    let q = mix(sums[1], r.r);
                    let len = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
                    r.r = q.map(|v| v / len);
                }
                if sums[2].1 > 0. {
                    let s = mix(sums[2], extend(r.s));
                    r.s = [s[0], s[1], s[2]];
                }
            }
        }
        local
    }

    /// The joint palette for joint transforms `globals`: each slot's node transform times its
    /// inverse bind matrix, which the renderer blends per vertex.
    fn palette(&self, globals: &[M4]) -> Arc<[M4]> {
        self.slots
            .iter()
            .map(|(node, inverse)| mul(&globals[*node], inverse))
            .collect()
    }

    /// Each primitive's bind-pose upload (None when its geometry is invalid), built once.
    fn binds(&self) -> &[Option<Bind>] {
        self.binds.get_or_init(|| {
            self.primitives
                .iter()
                .map(|p| {
                    let mesh = Arc::new(bind_mesh(p, p.indices.clone())?);
                    Some(Bind {
                        key: ResourceKey::baked(),
                        mesh,
                        influences: Arc::new(Influences {
                            joints: p.influences.iter().map(|i| i.map(|(j, _)| j)).collect(),
                            weights: p.influences.iter().map(|i| i.map(|(_, w)| w)).collect(),
                        }),
                    })
                })
                .collect()
        })
    }

    /// Each primitive's bind-pose upload at level of detail `level` past lod0 (#1735), built on
    /// its first draw: None where the level leaves the primitive out or it has no levels.
    fn level_binds(&self, level: usize) -> Option<&[Option<Baked>]> {
        let slot = self.level_binds.get(level.checked_sub(1)?)?;
        Some(slot.get_or_init(|| {
            self.primitives
                .iter()
                .map(|p| {
                    // A piece that authored fewer levels draws its coarsest past them.
                    let indices = p
                        .levels
                        .get(level - 1)
                        .or(p.levels.last())
                        .filter(|i| !i.is_empty())?;
                    Some((
                        ResourceKey::baked(),
                        Arc::new(bind_mesh(p, indices.clone())?),
                    ))
                })
                .collect()
        }))
    }

    /// The level of detail the figure placed at `placement` is drawn at (#1735): its chain's
    /// level at the detail this thread draws at ([`with_item_detail`]), at most `coarsest`;
    /// 0 (lod0) without a chain or a detail.
    fn drawn_level(&self, placement: &three_d_animation::Mat4, coarsest: usize) -> usize {
        let (Some(lods), Some(detail)) = (self.lods, ITEM_DETAIL.get()) else {
            return 0;
        };
        let m = &placement.elements;
        let scale = f64::from(m[0].hypot(m[1]).hypot(m[2]));
        lods.chain
            .level(lods.chain.radius * scale * detail.per_metre, detail.bias)
            .min(coarsest)
    }

    /// Gives the figure the levels of detail `lods` (#1735), its primitives' authored indices
    /// read from `levels` by their node and glTF primitive.
    pub(super) fn with_levels(mut self, lods: &'static FigureLods, levels: &LevelIndices) -> Self {
        for p in &mut self.primitives {
            if let Some(node) = &p.node {
                p.levels = levels.of(node, p.source).into();
            }
        }
        self.set_lods(lods, levels.levels);
        self
    }

    /// Makes `count` levels after lod0 drawable by the chain `lods`.
    pub(super) fn set_lods(&mut self, lods: &'static FigureLods, count: usize) {
        self.lods = Some(lods);
        self.level_binds = (0..count).map(|_| OnceLock::new()).collect();
    }

    /// Each primitive posed on the CPU for joint transforms `globals`: load-time measurements
    /// and static rest geometry only; drawn figures pose on the GPU.
    fn posed(&self, globals: &[M4]) -> Vec<Option<Mesh>> {
        let palette = self.palette(globals);
        self.binds()
            .iter()
            .map(|bind| {
                let bind = bind.as_ref()?;
                Some(
                    DrawSkin {
                        figure: "".into(),
                        influences: Arc::clone(&bind.influences),
                        palette: Arc::clone(&palette),
                        authored: None,
                    }
                    .pose(&bind.mesh),
                )
            })
            .collect()
    }

    /// Each primitive baked once in the rest pose, for draws that never animate.
    fn rests(&self) -> &[Option<Baked>] {
        self.rests.get_or_init(|| {
            self.posed(&self.globals_of(&self.rest))
                .into_iter()
                .map(|mesh| {
                    let mesh = Arc::new(mesh?);
                    Some((ResourceKey::baked(), mesh))
                })
                .collect()
        })
    }

    /// Drops the uploads built from the old geometry, colours or rest pose.
    fn changed(&mut self) {
        self.binds = OnceLock::new();
        self.rests = OnceLock::new();
        self.level_binds = (0..self.level_binds.len())
            .map(|_| OnceLock::new())
            .collect();
    }

    /// The model-space transform of the named joint in the posed clip.
    pub fn joint(&self, name: &str, pose: &[Layer]) -> Option<three_d_animation::Mat4> {
        let index = self.names.iter().position(|n| n.as_deref() == Some(name))?;
        let mut joint = three_d_animation::Mat4::IDENTITY;
        joint.elements = self.globals(pose)[index];
        Some(joint)
    }

    /// Gives the `names` materials the linear base colour `to` in place of their authored `from`,
    /// like the browser's tint of a material's colour.
    fn retint(&mut self, names: &[String], from: [f32; 3], to: [f32; 3]) {
        self.changed();
        let factor: [f32; 3] = std::array::from_fn(|i| srgb(to[i]) / srgb(from[i]).max(1e-4));
        for p in &mut self.primitives {
            if p.material.as_ref().is_some_and(|name| names.contains(name)) {
                for c in &mut p.colors {
                    *c = Color3::new(c.r * factor[0], c.g * factor[1], c.b * factor[2]);
                }
            }
        }
    }

    /// Gives the `materials` the linear base colour `to` in place of their own factor, on the
    /// primitives of the `nodes` glTF nodes (all with None), like the browser's
    /// `tintMaterials`.
    fn recolor(&mut self, nodes: Option<&[String]>, materials: &[String], to: [f32; 3]) {
        self.changed();
        for p in &mut self.primitives {
            let node = nodes.is_none_or(|nodes| p.node.as_ref().is_some_and(|n| nodes.contains(n)));
            if !node
                || !p
                    .material
                    .as_ref()
                    .is_some_and(|name| materials.contains(name))
            {
                continue;
            }
            let factor: [f32; 3] =
                std::array::from_fn(|i| srgb(to[i]) / srgb(p.factor[i]).max(1e-4));
            for c in &mut p.colors {
                *c = Color3::new(c.r * factor[0], c.g * factor[1], c.b * factor[2]);
            }
            p.factor = to;
        }
    }

    /// Bakes morph target `weights` into the rest shape of the primitives of the `nodes` glTF
    /// nodes (all with None), like the browser's `morphTargetInfluences`; each primitive takes the
    /// targets it has. Looks are built once, so the weights never change afterwards.
    fn morph(&mut self, nodes: Option<&[String]>, weights: &BTreeMap<String, f32>) {
        self.changed();
        for p in &mut self.primitives {
            if !nodes.is_none_or(|nodes| p.node.as_ref().is_some_and(|n| nodes.contains(n))) {
                continue;
            }
            let mut moved = false;
            for target in p.targets.iter() {
                let Some(&weight) = weights.get(&target.name).filter(|w| **w != 0.) else {
                    continue;
                };
                moved = true;
                for (position, delta) in p.positions.iter_mut().zip(&target.positions) {
                    for i in 0..3 {
                        position[i] += delta[i] * weight;
                    }
                }
                for (normal, delta) in p.normals.iter_mut().zip(&target.normals) {
                    for i in 0..3 {
                        normal[i] += delta[i] * weight;
                    }
                }
            }
            if moved {
                for normal in &mut p.normals {
                    let len = normal.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
                    *normal = normal.map(|v| v / len);
                }
            }
        }
    }

    /// Bakes `image` as the base-colour texture of the `material` primitives in place of the
    /// authored one, under their own base colour factor: a painted head skin (asset-tooling #380).
    fn reskin(&mut self, material: &str, image: &gltf::image::Data) {
        self.changed();
        for p in &mut self.primitives {
            if p.material.as_deref() != Some(material) || p.uvs.len() != p.positions.len() {
                continue;
            }
            p.texture = None;
            let factor = p.factor.map(srgb);
            p.colors = p
                .uvs
                .iter()
                .map(|&uv| {
                    let texel = sample(image, uv);
                    Color3::new(
                        texel[0] * factor[0],
                        texel[1] * factor[1],
                        texel[2] * factor[2],
                    )
                })
                .collect();
        }
    }

    /// Draws the `material` primitives of the glTF `nodes` (the head, #1372) with a texture
    /// sampled per fragment instead of colours baked at their vertices: `base` cropped to the
    /// texels their UVs reach, with complexion `overlays` multiplied in (the base colour times
    /// `mix(1, overlay / neutral, weight)` per overlay, in linear light), so freckles and scars
    /// keep their texel detail. The composed texture is cached by `key`, so heads of equal looks
    /// share one upload; the primitives' colours become their material factor, which a later
    /// recolour (the skin tone) still multiplies.
    fn paint(
        &mut self,
        material: &str,
        nodes: &[String],
        base: &gltf::image::Data,
        overlays: &[(&gltf::image::Data, f32)],
        neutral: f32,
        key: &str,
    ) {
        let chosen = |p: &Primitive| {
            p.material.as_deref() == Some(material)
                && p.node.as_ref().is_some_and(|node| nodes.contains(node))
                && p.uvs.len() == p.positions.len()
                && !p.uvs.is_empty()
        };
        // The UV rectangle every chosen primitive reaches, padded by two texels.
        let (width, height) = (base.width as f32, base.height as f32);
        let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for p in self.primitives.iter().filter(|p| chosen(p)) {
            for &[u, v] in p.uvs.iter() {
                bounds = [
                    bounds[0].min(u),
                    bounds[1].min(v),
                    bounds[2].max(u),
                    bounds[3].max(v),
                ];
            }
        }
        if bounds[0] > bounds[2] || width < 1. || height < 1. {
            return;
        }
        let painted = painted_heads()
            .lock()
            .expect("the painted head cache is not poisoned")
            .entry(key.to_owned())
            .or_insert_with(|| {
                // In range by the clamps.
                let pixel = |value: f32, size: f32| (value * size).clamp(0., size) as u32;
                let x0 = pixel(bounds[0], width).saturating_sub(2);
                let y0 = pixel(bounds[1], height).saturating_sub(2);
                let x1 = (pixel(bounds[2], width) + 2).min(base.width);
                let y1 = (pixel(bounds[3], height) + 2).min(base.height);
                let (w, h) = (x1.checked_sub(x0)?.max(1), y1.checked_sub(y0)?.max(1));
                let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                for y in y0..y0 + h {
                    for x in x0..x0 + w {
                        let uv = [(x as f32 + 0.5) / width, (y as f32 + 0.5) / height];
                        // The sRGB conversions by table, not `powf` per texel (#1803).
                        let texel = sample_bytes(base, uv);
                        let mut factor = [1_f32; 3];
                        for (overlay, weight) in overlays {
                            let mark = sample_bytes(overlay, uv);
                            for i in 0..3 {
                                factor[i] *= 1.
                                    + (crate::srgb::decode_byte(mark[i]) / neutral - 1.) * weight;
                            }
                        }
                        for i in 0..3 {
                            let lit = crate::srgb::decode_byte(texel[i]) * factor[i];
                            rgba.push(crate::srgb::encode_byte(lit.max(0.)));
                        }
                        rgba.push(255);
                    }
                }
                let data = crate::nature::mipmapped(
                    w,
                    h,
                    rgba,
                    render_engine::wgpu::TextureFormat::Rgba8UnormSrgb,
                );
                let texture = DrawTexture {
                    id: next_texture_id(),
                    data: Arc::new(data),
                    roughness: 0.8,
                    metallic: 0.,
                    normal: None,
                    normal_space: NormalMapSpace::Tangent,
                    metallic_roughness: None,
                    occlusion: None,
                    emissive: None,
                    alpha_cutoff: None,
                };
                // The crop in UV units: offset and size.
                let crop = [
                    x0 as f32 / width,
                    y0 as f32 / height,
                    w as f32 / width,
                    h as f32 / height,
                ];
                Some((texture, crop))
            })
            .clone();
        let Some((texture, crop)) = painted else {
            return;
        };
        self.changed();
        for p in self.primitives.iter_mut().filter(|p| chosen(p)) {
            p.uvs = p
                .uvs
                .iter()
                .map(|&[u, v]| [(u - crop[0]) / crop[2], (v - crop[1]) / crop[3]])
                .collect();
            let factor = p.factor.map(srgb);
            p.colors = vec![Color3::new(factor[0], factor[1], factor[2]); p.positions.len()];
            p.texture = Some(texture.clone());
        }
    }

    /// Raises glTF node `node` by `dy` metres in its parent's frame.
    fn lift(&mut self, node: &str, dy: f32) {
        self.changed();
        if let Some(index) = self.names.iter().position(|n| n.as_deref() == Some(node)) {
            self.rest[index].t[1] += dy;
        }
    }

    /// A model of nothing: what stands for an entry whose files are not at hand (#1470) while
    /// a look is tried, so the try runs to its end; it is never kept or drawn
    /// (`crate::bundled::attempt`).
    fn empty() -> Self {
        Self {
            rest: Vec::new(),
            parents: Vec::new(),
            order: Vec::new(),
            primitives: Vec::new(),
            slots: Vec::new(),
            chains: OnceLock::new(),
            fight_rig: OnceLock::new(),
            binds: OnceLock::new(),
            rests: OnceLock::new(),
            clips: Arc::default(),
            names: Vec::new(),
            joints: Vec::new(),
            floor: 0.,
            height: 1.,
            centre: [0.; 2],
            head: None,
            figure: false,
            lift: 1.,
            lods: None,
            level_binds: Arc::from([]),
        }
    }

    /// The model of glTF node `node` alone: one armour plate of a multi-plate entry.
    fn piece(&self, node: &str) -> Self {
        Self {
            rest: self.rest.clone(),
            parents: self.parents.clone(),
            order: self.order.clone(),
            primitives: self
                .primitives
                .iter()
                .filter(|p| p.node.as_deref() == Some(node))
                .cloned()
                .collect(),
            slots: self.slots.clone(),
            chains: OnceLock::new(),
            fight_rig: OnceLock::new(),
            binds: OnceLock::new(),
            rests: OnceLock::new(),
            clips: Arc::default(),
            names: self.names.clone(),
            joints: self.joints.clone(),
            floor: self.floor,
            height: self.height,
            centre: self.centre,
            head: None,
            figure: false,
            lift: 1.,
            lods: None,
            level_binds: Arc::from([]),
        }
    }

    /// Recolours the `names` materials by a linear base colour factor, like the browser's tint.
    fn tint(&mut self, names: &[String], factor: [f32; 3]) {
        self.tint_nodes(None, names, factor);
    }

    /// [`Self::tint`] on the primitives of the glTF `nodes` only (all with None): the body's
    /// eyebrows, which follow the hair tint (#1338).
    fn tint_nodes(&mut self, nodes: Option<&[String]>, names: &[String], factor: [f32; 3]) {
        self.changed();
        let factor = factor.map(srgb);
        for p in &mut self.primitives {
            let in_node =
                nodes.is_none_or(|nodes| p.node.as_ref().is_some_and(|n| nodes.contains(n)));
            if in_node && p.material.as_ref().is_some_and(|name| names.contains(name)) {
                for c in &mut p.colors {
                    *c = Color3::new(c.r * factor[0], c.g * factor[1], c.b * factor[2]);
                }
            }
        }
    }

    /// Draws for one posed instance standing at `root`, scaled to `height` metres, without
    /// the primitives of the `hidden` glTF nodes, its chains swung by `swing` (Atlas 6.6.39).
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn draws(
        &self,
        id: &DrawKey,
        root: Frame,
        height: f64,
        pose: &[Layer],
        tint: Option<[f32; 3]>,
        hidden: &[String],
        swing: sway::Swing,
    ) -> Vec<SceneDraw> {
        let palette = self.palette(&self.globals_swung(pose, swing, [0., 0., 0., 1.]));
        self.skinned_draws(id, self.placement(root, height), palette, tint, hidden)
    }

    /// Draws for a worn item at rest under `placement`, its own chains swung by `swing`: the
    /// item's rest geometry when it has no chains or `swing` is at rest. `frame` is its rotation
    /// in the character's model frame.
    fn draws_swung_placed(
        &self,
        id: &DrawKey,
        placement: three_d_animation::Mat4,
        tint: Option<[f32; 3]>,
        swing: sway::Swing,
        frame: [f32; 4],
    ) -> Vec<SceneDraw> {
        if swing.chain == [[0.; 2]; sway::CHAIN_DEPTH] || self.chains().is_empty() {
            return self.rest_draws(id, placement, tint);
        }
        let palette = self.palette(&self.globals_swung(&[], swing, frame));
        self.skinned_draws(id, placement, palette, tint, &[])
    }

    /// Draws for one instance under an explicit model-to-world `placement`: posed on the GPU,
    /// or with an empty pose the rest geometry, baked once.
    pub fn draws_placed(
        &self,
        id: &DrawKey,
        placement: three_d_animation::Mat4,
        pose: &[Layer],
        tint: Option<[f32; 3]>,
    ) -> Vec<SceneDraw> {
        if pose.is_empty() {
            return self.rest_draws(id, placement, tint);
        }
        let palette = self.palette(&self.globals(pose));
        self.skinned_draws(id, placement, palette, tint, &[])
    }

    /// The node index of glTF node `name`.
    fn node(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n.as_deref() == Some(name))
    }

    /// Draws for one instance at rest under `placement`, with node `moved.0` translated by
    /// `moved.1` from its rest in its parent's frame: a bow's drawn nock (#556).
    fn draws_moved(
        &self,
        id: &DrawKey,
        placement: three_d_animation::Mat4,
        moved: Option<(usize, [f32; 3])>,
        tint: Option<[f32; 3]>,
    ) -> Vec<SceneDraw> {
        let mut local = self.rest.clone();
        if let Some((node, by)) = moved {
            for (t, by) in local[node].t.iter_mut().zip(by) {
                *t += by;
            }
        }
        let palette = self.palette(&self.globals_of(&local));
        self.skinned_draws(id, placement, palette, tint, &[])
    }

    /// A primitive's material: its colours are in its vertices, a tint multiplies them; its
    /// glTF material's emissive colour and blended alpha carry over.
    fn material(p: &Primitive, tint: Option<[f32; 3]>) -> DrawMaterial {
        DrawMaterial {
            color: tint.unwrap_or([1.; 3]),
            emissive: p.emissive,
            opacity: p.opacity,
            unlit: false,
            double_sided: p.double_sided,
            ground: None,
            water: None,
            texture: p.texture.clone(),
        }
    }

    /// Draws of the figure `id` posed by `palette` on the GPU (#595): every primitive's shared
    /// bind pose, without the primitives of the `hidden` glTF nodes. A dressed figure draws
    /// every primitive at the one level of detail it is seen at (#1735), and its sun cascades
    /// cast coarser levels ([`SHADOW_NEAR_LEVEL`], then its coarsest); a primitive without
    /// authored levels draws its full mesh.
    fn skinned_draws(
        &self,
        id: &DrawKey,
        placement: three_d_animation::Mat4,
        palette: Arc<[M4]>,
        tint: Option<[f32; 3]>,
        hidden: &[String],
    ) -> Vec<SceneDraw> {
        let coarsest = if AUTHORED_LEVELS.load(std::sync::atomic::Ordering::Relaxed) {
            self.level_binds.len()
        } else {
            0
        };
        let level = self.drawn_level(&placement, coarsest);
        let near_level = SHADOW_NEAR_LEVEL.min(coarsest).max(level);
        let [drawn, near, far] =
            [level, near_level, coarsest].map(|level| self.level_binds(level).unwrap_or(&[]));
        self.binds()
            .iter()
            .zip(&self.primitives)
            .enumerate()
            .filter(|(_, (_, p))| p.node.as_ref().is_none_or(|node| !hidden.contains(node)))
            .filter_map(|(index, (bind, p))| {
                let bind = bind.as_ref()?;
                let authored = !p.levels.is_empty() && coarsest > 0;
                let (key, mesh) = if authored && level > 0 {
                    drawn.get(index)?.as_ref()?.clone()
                } else {
                    (bind.key.clone(), Arc::clone(&bind.mesh))
                };
                let cast = |levels: &[Option<Baked>], at: usize| {
                    (at != level)
                        .then(|| levels.get(index).cloned().flatten())
                        .flatten()
                };
                Some(SceneDraw {
                    id: id.part(Part::Mesh(index)),
                    resource_key: key,
                    mesh,
                    model: placement,
                    material: Self::material(p, tint),
                    skin: Some(DrawSkin {
                        figure: id.clone(),
                        influences: Arc::clone(&bind.influences),
                        palette: Arc::clone(&palette),
                        authored: authored.then(|| AuthoredShadows {
                            near: cast(near, near_level),
                            far: cast(far, coarsest),
                        }),
                    }),
                })
            })
            .collect()
    }

    /// Draws of the rest geometry under `placement`: static meshes, baked once.
    fn rest_draws(
        &self,
        id: &DrawKey,
        placement: three_d_animation::Mat4,
        tint: Option<[f32; 3]>,
    ) -> Vec<SceneDraw> {
        self.rests()
            .iter()
            .zip(&self.primitives)
            .enumerate()
            .filter_map(|(index, (rest, p))| {
                let (key, mesh) = rest.as_ref()?;
                Some(SceneDraw {
                    id: id.part(Part::Mesh(index)),
                    resource_key: key.clone(),
                    mesh: Arc::clone(mesh),
                    model: placement,
                    material: Self::material(p, tint),
                    skin: None,
                })
            })
            .collect()
    }
}

pub(super) struct Asset {
    pub model: Model,
}

/// The Ranger bundle's glTF and declared resources, embedded by `build.rs`.
mod ranger_bundle {
    include!(concat!(env!("OUT_DIR"), "/ranger_bundle.rs"));
}

/// The female figure's bundle (#493): her sockets, clips, appearance and entries.
mod ranger_female_bundle {
    include!(concat!(env!("OUT_DIR"), "/ranger_female_bundle.rs"));
}

/// The Greyhaven inn bundle's drawn entries and their resources, embedded by `build.rs` (#158).
mod inn_bundle {
    include!(concat!(env!("OUT_DIR"), "/inn_bundle.rs"));
}

/// Marshal Elden Greywatch's house bundle's drawn entries and resources (#158).
mod marshal_house_bundle {
    include!(concat!(env!("OUT_DIR"), "/marshal_house_bundle.rs"));
}

mod monuments_bundle {
    include!(concat!(env!("OUT_DIR"), "/monuments_bundle.rs"));
}

/// Imported walk-in parts have independent slots. A page asks only for visible parts and
/// decodes at most its frame's allowance. A withheld part never fills its slot.
pub(super) fn building_part(
    bundle: &str,
    key: &str,
    remaining: &mut usize,
) -> &'static [SceneDraw] {
    type Slots = OnceLock<Vec<OnceLock<Vec<SceneDraw>>>>;
    static INN: Slots = OnceLock::new();
    static HOUSE: Slots = OnceLock::new();
    static MONUMENTS: Slots = OnceLock::new();
    static OUTPOST: Slots = OnceLock::new();
    static FORT: Slots = OnceLock::new();
    let (slots, entries, files) = match bundle {
        "fort" => (&FORT, fort_bundle::ENTRIES, fort_bundle::files()),
        "outpost" => (&OUTPOST, outpost_bundle::ENTRIES, outpost_bundle::files()),
        "monuments.kit" => (
            &MONUMENTS,
            monuments_bundle::ENTRIES,
            monuments_bundle::files(),
        ),
        "greyhaven.inn" => (&INN, inn_bundle::ENTRIES, inn_bundle::files()),
        "greyhaven.marshal-house" => (
            &HOUSE,
            marshal_house_bundle::ENTRIES,
            marshal_house_bundle::files(),
        ),
        _ => return &[],
    };
    let Some((index, &(key, path))) = entries
        .iter()
        .enumerate()
        .find(|(_, (name, _))| *name == key)
    else {
        return &[];
    };
    let slot = &slots.get_or_init(|| entries.iter().map(|_| OnceLock::new()).collect())[index];
    // A picking mesh follows its rendered kit. Occluders must never pull in a distant
    // building's files just to prepare for a possible click.
    let ready = if matches!(bundle, "fort" | "outpost") {
        files.available(path)
    } else {
        files.ready(path)
    };
    if !ready {
        return &[];
    }
    if let Some(draws) = slot.get() {
        return draws;
    }
    if *remaining == 0 {
        return &[];
    }
    *remaining -= 1;
    let Some(draws) = crate::bundled::whole(|| {
        let bytes = bundle_glb(path, files);
        // What picking tests needs no maps; the walk-in buildings are drawn from these.
        let model = if matches!(bundle, "fort" | "outpost") {
            Model::parse_shape(&bytes, "")
        } else {
            Model::parse_textured(&bytes, "")
        }
        .expect("a walk-in building entry is valid glTF");
        model.draws_placed(&key.into(), three_d_animation::Mat4::IDENTITY, &[], None)
    }) else {
        return &[];
    };
    slot.get_or_init(|| draws)
}

use crate::nature::{fort_bundle, outpost_bundle};

/// The Outpost kit's draws (in the module frame) of `entry` (`<key>` or `<key>/<variant>`),
/// every entry imported once, without their textures: what picking tests clicks against. The
/// frame draws the modules textured through `crate::nature`.
pub(super) fn outpost_draws(entry: &str, remaining: &mut usize) -> &'static [SceneDraw] {
    building_part(
        if entry.starts_with("greyhaven.fort.") {
            "fort"
        } else {
            "outpost"
        },
        entry,
        remaining,
    )
}

/// Embedded dog and rodent. The cat is a separately installed or received asset (#733).
mod ambient_bundle {
    include!(concat!(env!("OUT_DIR"), "/ambient_bundle.rs"));
}

/// Embedded farm animals (#849).
mod farm_bundle {
    include!(concat!(env!("OUT_DIR"), "/farm_bundle.rs"));
}

/// Embedded wildlife (#857).
mod wild_bundle {
    include!(concat!(env!("OUT_DIR"), "/wild_bundle.rs"));
}

mod wild_descriptor {
    include!(concat!(env!("OUT_DIR"), "/wild_descriptor.rs"));
}

/// Embedded monsters (#1704), each with its levels of detail (`<key>/lod1` …).
mod monster_bundle {
    include!(concat!(env!("OUT_DIR"), "/monster_bundle.rs"));
}

/// The monsters' descriptor: their clips' contact times and strike positions (#1704), which
/// the hurt measurements read.
#[cfg(test)]
pub(super) mod monster_descriptor {
    include!(concat!(env!("OUT_DIR"), "/monster_descriptor.rs"));
}

/// The bundle path of `kind`'s entry at `level` ([`Kind::lods`], #1704) and the bundle's files,
/// for a beast or monster.
fn entry_path(kind: Kind, level: u8) -> Option<(&'static str, crate::bundled::Files)> {
    let key = kind.entry_key()?;
    if kind.bundle() == Some(mmorpg_presentation::units::imported::MONSTERS_BUNDLE) {
        let variant = mmorpg_presentation::units::imported::LOD_VARIANTS
            .get(usize::from(level))
            .copied()
            .unwrap_or("default");
        let wanted = if variant == "default" {
            key.to_owned()
        } else {
            format!("{key}/{variant}")
        };
        let (_, path) = monster_bundle::ENTRIES
            .iter()
            .find(|(entry, _)| *entry == wanted)?;
        return Some((path, monster_bundle::files()));
    }
    let (_, path) = wild_bundle::ENTRIES
        .iter()
        .find(|(entry, _)| *entry == key)?;
    Some((path, wild_bundle::files()))
}

/// The rest clip the wildlife descriptor names for entry `key` (#989): `Idle` for most animals,
/// the marsh adder's coil for it; `None` for an entry it does not list.
fn wild_rest_clip(key: &str) -> Option<&'static str> {
    static RESTS: OnceLock<BTreeMap<String, &'static str>> = OnceLock::new();
    RESTS
        .get_or_init(|| {
            let descriptor: serde_json::Value = serde_json::from_str(wild_descriptor::DESCRIPTOR)
                .expect("the wildlife descriptor is JSON");
            descriptor["assets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let key = entry["key"].as_str()?;
                    let rest = entry["restClip"].as_str()?;
                    Some((key.to_owned(), &*rest.to_owned().leak()))
                })
                .collect()
        })
        .get(key)
        .copied()
}

/// A skinned ambient model and its clip lengths by clip name.
pub(super) type AmbientModel = (Model, BTreeMap<String, f32>);

/// The skinned ambient animal of entry `key` with its clip lengths, imported once on its first
/// use; None for an unknown entry, and while its files are not at hand (#1470), when the animal
/// is not drawn.
pub(super) fn ambient_model(key: &str) -> Option<&'static AmbientModel> {
    static MODELS: OnceLock<Mutex<HashMap<&'static str, &'static AmbientModel>>> = OnceLock::new();
    let models = MODELS.get_or_init(Mutex::default);
    if let Some(model) = models
        .lock()
        .expect("the animal cache is not poisoned")
        .get(key)
    {
        return Some(model);
    }
    let ambient = ambient_bundle::ENTRIES
        .iter()
        .map(|entry| (entry, ambient_bundle::files()));
    let farm = farm_bundle::ENTRIES
        .iter()
        .map(|entry| (entry, farm_bundle::files()));
    let wild = wild_bundle::ENTRIES
        .iter()
        .map(|entry| (entry, wild_bundle::files()));
    let (&(key, path), files) = ambient
        .chain(farm)
        .chain(wild)
        .find(|((entry, _), _)| *entry == key)?;
    if !files.ready(path) {
        return None;
    }
    let rest = wild_rest_clip(key).unwrap_or("Idle");
    let model = Model::parse_textured(&bundle_glb(path, files), rest)
        .expect("an ambient animal is valid glTF");
    let clips = model.clip_durations().collect();
    Some(
        models
            .lock()
            .expect("the animal cache is not poisoned")
            .entry(key)
            .or_insert_with(|| Box::leak(Box::new((model, clips)))),
    )
}

/// Uses the same converter, glTF importer, clip sampler and draw path as embedded animals.
/// VerifiedBundle admits only bytes matching the hashes of the manifest the host serves.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn shared_cat(
    bundle: &crate::shared_assets::VerifiedBundle,
) -> Result<AmbientModel, String> {
    let files: Vec<_> = bundle
        .files
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    let entry = &bundle
        .manifest
        .files
        .first()
        .ok_or("Missing cat entry")?
        .path;
    let model = Model::parse_textured(&bundle_glb(entry, files.as_slice()), "Idle")
        .map_err(|e| format!("World detail import failed: {e}"))?;
    let clips = model.clip_durations().collect();
    Ok((model, clips))
}

type ImportedGltf = (
    gltf::Document,
    Vec<gltf::buffer::Data>,
    Vec<gltf::image::Data>,
);

/// Imports regular glTF images through gltf and passes Basis textures to the
/// same material readers as decoded RGBA8. WebGPU can decode the base level
/// on its texture worker and supply it in the ground adapter's RGBA format.
fn decode_glb_image(
    image: gltf::Image<'_>,
    buffers: &[gltf::buffer::Data],
) -> gltf::Result<gltf::image::Data> {
    let source = image.source();
    let gltf::image::Source::View {
        view,
        mime_type: "image/ktx2",
    } = source
    else {
        return gltf::image::Data::from_source(source, None, buffers);
    };

    let start = view.offset();
    let bytes = &buffers[view.buffer().index()].0[start..start + view.length()];
    let (width, height, levels) = if crate::ground::is_ktx2(bytes) {
        crate::ground::transcode_ktx2(bytes, Some(1))
    } else {
        crate::ground::decoded_mips(bytes)
    }
    .ok_or(gltf::Error::UnsupportedImageEncoding)?;
    Ok(gltf::image::Data {
        pixels: levels
            .into_iter()
            .next()
            .ok_or(gltf::Error::UnsupportedImageEncoding)?,
        format: gltf::image::Format::R8G8B8A8,
        width,
        height,
    })
}

/// A GLB's document and buffers, its images not decoded. Owned `bytes` become the binary buffer
/// where they are, which spares a figure's megabytes a copy into fresh memory (#1919).
fn open_glb(bytes: Cow<'_, [u8]>) -> gltf::Result<(gltf::Document, Vec<gltf::buffer::Data>)> {
    let glb = gltf::binary::Glb::from_slice(&bytes)?;
    let document = gltf::Document::from_json(gltf::json::deserialize::from_slice(&glb.json)?)?;
    // The binary chunk follows the file's header, the JSON chunk and the two chunks' headers.
    let binary = glb.bin.as_ref().map(|bin| {
        let start = 12 + 8 + glb.json.len() + 8;
        start..start + bin.len()
    });
    let blob = binary.map(|binary| {
        let mut blob = bytes.into_owned();
        blob.truncate(binary.end);
        blob.drain(..binary.start);
        blob
    });
    let buffers = gltf::import_buffers(&document, None, blob)?;
    Ok((document, buffers))
}

pub(super) fn import_glb<'a>(bytes: impl Into<Cow<'a, [u8]>>) -> gltf::Result<ImportedGltf> {
    let bytes = bytes.into();
    let (document, buffers) = open_glb(bytes)?;
    let images = document
        .images()
        .map(|image| decode_glb_image(image, &buffers))
        .collect::<gltf::Result<_>>()?;
    Ok((document, buffers, images))
}

/// Gives every accessor without a buffer view or sparse storage (all zeros, such as the Redbrand
/// kit's unused morph targets, #675) a view of one shared block of zeros: glTF allows them, the
/// `gltf` crate does not.
fn zero_accessors(json: &mut serde_json::Value, append: &mut impl FnMut(Vec<u8>) -> usize) {
    let size = |accessor: &serde_json::Value| {
        let component = match accessor["componentType"].as_u64() {
            Some(5120 | 5121) => 1,
            Some(5122 | 5123) => 2,
            _ => 4,
        };
        let components = match accessor["type"].as_str() {
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4" | "MAT2") => 4,
            Some("MAT3") => 9,
            Some("MAT4") => 16,
            _ => 1,
        };
        accessor["count"].as_u64().unwrap_or(0) as usize * component * components
    };
    let empty = |accessor: &serde_json::Value| {
        accessor.get("bufferView").is_none() && accessor.get("sparse").is_none()
    };
    let longest = json["accessors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|accessor| empty(accessor))
        .map(size)
        .max();
    let Some(longest) = longest.filter(|&longest| longest > 0) else {
        return;
    };
    let offset = append(vec![0; longest]);
    let views = json["bufferViews"].as_array().map_or(0, Vec::len);
    if let Some(list) = json
        .get_mut("bufferViews")
        .and_then(serde_json::Value::as_array_mut)
    {
        list.push(serde_json::json!({"buffer": 0, "byteOffset": offset, "byteLength": longest}));
    }
    for accessor in json
        .get_mut("accessors")
        .and_then(serde_json::Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if empty(accessor) {
            accessor["bufferView"] = views.into();
        }
    }
}

/// One GLB of an asset-tooling `gltf-resources-v1` entry or published download (#866): every
/// external buffer and image becomes a view of a single binary chunk, so the ordinary GLB import
/// reads it.
pub(super) fn bundle_glb<'a>(entry: &str, files: impl crate::bundled::Lookup<'a>) -> Vec<u8> {
    let file = |path: &str| {
        files
            .file(path)
            .unwrap_or_else(|| panic!("the bundle embeds {path}"))
    };
    let json: serde_json::Value =
        serde_json::from_slice(file(entry)).expect("the bundle glTF is JSON");
    let buffers = list_of(&json["buffers"])
        .iter()
        .map(|buffer| {
            buffer["uri"]
                .as_str()
                // A meshopt fallback buffer holds nothing: its views are decoded.
                .map_or_else(Vec::new, |uri| file(&resolve(entry, uri)).to_vec())
        })
        .collect();
    glb(json, buffers, |uri| file(&resolve(entry, uri)))
}

/// The base-colour image of material `name` in the bundle's glTF `entry`, without unpacking its
/// meshes (#1919); None when it has no such material, or one without an image file.
fn bundle_image<'a>(
    entry: &str,
    files: impl crate::bundled::Lookup<'a>,
    name: &str,
) -> Option<gltf::image::Data> {
    let json: serde_json::Value = serde_json::from_slice(files.file(entry)?).ok()?;
    let at = |list: &str, index: &serde_json::Value| {
        &json[list][index.as_u64().unwrap_or(u64::MAX) as usize]
    };
    let material = list_of(&json["materials"])
        .iter()
        .find(|material| material["name"] == name)?;
    let texture = at(
        "textures",
        &material["pbrMetallicRoughness"]["baseColorTexture"]["index"],
    );
    let basisu = &texture["extensions"]["KHR_texture_basisu"]["source"];
    let source = if basisu.is_null() {
        &texture["source"]
    } else {
        basisu
    };
    let image = &at("images", source);
    image["uri"].as_str()?;
    let alone = serde_json::json!({
        "asset": {"version": "2.0"},
        "images": [image],
        "bufferViews": [],
    });
    let glb = glb(alone, Vec::new(), |uri| {
        files
            .file(&resolve(entry, uri))
            .unwrap_or_else(|| panic!("the bundle embeds {uri}"))
    });
    import_glb(glb).ok()?.2.pop()
}

/// A published GLB, such as a figure's shared clip library (#866), with its packed views decoded.
fn packed_glb(bytes: &[u8]) -> Vec<u8> {
    let packed = gltf::binary::Glb::from_slice(bytes).expect("a GLB");
    let json: serde_json::Value =
        serde_json::from_slice(&packed.json).expect("the GLB's JSON chunk");
    let bin = packed.bin;
    // The binary chunk is buffer 0; a meshopt fallback buffer holds nothing.
    let buffers = list_of(&json["buffers"])
        .iter()
        .enumerate()
        .map(|(index, buffer)| match &bin {
            Some(bin) if index == 0 && buffer.get("uri").is_none() => bin.to_vec(),
            _ => Vec::new(),
        })
        .collect();
    glb(json, buffers, |uri| {
        panic!("a GLB names no external image ({uri})")
    })
}

fn list_of(value: &serde_json::Value) -> &[serde_json::Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The GLB of glTF `json` with its `buffers` and its external images read through `read_image`.
fn glb<'a>(
    mut json: serde_json::Value,
    mut buffers: Vec<Vec<u8>>,
    read_image: impl Fn(&str) -> &'a [u8],
) -> Vec<u8> {
    packed::decode_views(&mut json, &mut buffers).expect("a packed bundle view decodes");
    packed::dequantize(&mut json, &mut buffers).expect("a quantized bundle accessor decodes");
    for list in ["extensionsUsed", "extensionsRequired"] {
        if let Some(names) = json.get_mut(list).and_then(serde_json::Value::as_array_mut) {
            names.retain(|name| !packed::EXTENSIONS.iter().any(|resolved| name == resolved));
        }
    }
    // The binary chunk's segments with their offsets, each aligned to four bytes. They are written
    // once, behind the JSON that names their offsets: a figure's decoded images make them large.
    let mut segments: Vec<(usize, Cow<'_, [u8]>)> = Vec::new();
    let mut length = 0_usize;
    let mut append = |bytes: Cow<'a, [u8]>| {
        let offset = length.next_multiple_of(4);
        length = offset + bytes.len();
        segments.push((offset, bytes));
        offset
    };
    // A buffer whose views were all decoded into others is left out.
    let named: BTreeSet<u64> = list_of(&json["bufferViews"])
        .iter()
        .filter_map(|view| view["buffer"].as_u64())
        .collect();
    let offsets: Vec<usize> = buffers
        .into_iter()
        .enumerate()
        .map(|(index, buffer)| {
            if named.contains(&(index as u64)) {
                append(Cow::Owned(buffer))
            } else {
                0
            }
        })
        .collect();
    for view in json
        .get_mut("bufferViews")
        .and_then(serde_json::Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let buffer = view["buffer"].as_u64().expect("a view names its buffer") as usize;
        let start = view["byteOffset"].as_u64().unwrap_or(0) as usize + offsets[buffer];
        view["buffer"] = 0.into();
        view["byteOffset"] = start.into();
    }
    let mut views = Vec::new();
    let mut external = Vec::new();
    for (index, image) in json
        .get_mut("images")
        .and_then(serde_json::Value::as_array_mut)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let Some(uri) = image["uri"].as_str().map(str::to_owned) else {
            continue;
        };
        external.push(index);
        let bytes = read_image(&uri);
        let offset = append(Cow::Borrowed(bytes));
        views.push(
            serde_json::json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len()}),
        );
        if let Some(image) = image.as_object_mut() {
            image.remove("uri");
            if uri.ends_with(".ktx2") {
                let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                    "image/png"
                } else {
                    "image/ktx2"
                };
                image.insert("mimeType".into(), mime.into());
            }
        }
    }
    zero_accessors(&mut json, &mut |bytes| append(Cow::Owned(bytes)));
    // Read the Basis image through the texture's core source.
    crate::ground::basisu_as_core(&mut json);
    let first = json["bufferViews"].as_array().map_or(0, Vec::len);
    for (view, index) in external.into_iter().enumerate() {
        json["images"][index]["bufferView"] = (first + view).into();
    }
    if let Some(list) = json
        .get_mut("bufferViews")
        .and_then(serde_json::Value::as_array_mut)
    {
        list.extend(views);
    }
    let length = length.next_multiple_of(4);
    json["buffers"] = serde_json::json!([{"byteLength": length}]);
    write_glb(
        &serde_json::to_vec(&json).expect("JSON serializes"),
        length,
        &segments,
    )
}

/// A GLB of the JSON chunk `json` and a binary chunk of `length` bytes, a multiple of four, with
/// the `segments` at their ascending offsets.
fn write_glb(json: &[u8], length: usize, segments: &[(usize, Cow<'_, [u8]>)]) -> Vec<u8> {
    let json_length = json.len().next_multiple_of(4);
    let total = 12 + 8 + json_length + 8 + length;
    let word = |value: usize| {
        u32::try_from(value)
            .expect("the bundle fits a GLB")
            .to_le_bytes()
    };
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend(word(2));
    glb.extend(word(total));
    glb.extend(word(json_length));
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(json);
    glb.resize(12 + 8 + json_length, b' ');
    glb.extend(word(length));
    glb.extend_from_slice(b"BIN\0");
    let start = glb.len();
    for (offset, bytes) in segments {
        glb.resize(start + offset, 0);
        glb.extend_from_slice(bytes);
    }
    glb.resize(total, 0);
    glb
}

/// The Warden's carried items: a model each and the joint and socket it is held at.
pub(super) struct Equipment {
    pub items: Vec<(Model, &'static str, three_d_animation::Mat4)>,
    /// Per-item back/hip socket for explicit sheathing, if the authored figure has one.
    pub stowed: Vec<Option<(&'static str, three_d_animation::Mat4)>>,
    /// Per item, whether it hangs loose on its socket and swings (Atlas 6.6.39, `sway::hangs`).
    pub hanging: Vec<bool>,
    /// The item stowed on [`BOW_STOWED_SOCKET`] that a bow shot takes in hand (#556).
    pub bow: Option<Bow>,
    /// Per item, the hand (0 left, 1 right) whose dagger it is and the hip sheath a throw or
    /// bandage puts it on (#603, [`DAGGER_SHEATH_SOCKETS`]); `None` for anything else or a
    /// bundle without the sheath.
    pub sheaths: Vec<Option<(usize, (&'static str, three_d_animation::Mat4))>>,
    /// A right-hand dagger holder's throwables (#603, #611).
    pub throwables: Option<Throwables>,
    /// A crossbowman's crossbow and bolt (#607).
    pub crossbow: Option<CarriedCrossbow>,
    /// Per item, its finest glTF, by whose level-of-detail chain ([`ItemLods::of`], #1699) it is
    /// drawn; the finest level alone past the list's end.
    pub chains: Vec<&'static str>,
    /// The item the main hand holds in both hands (#1718): its index, its `grip.offhand` point
    /// in its frame and the off hand's socket ([`grip::offhand_socket`]).
    pub offhand: Option<(usize, [f32; 3], three_d_animation::Mat4)>,
    /// Per item, whether its own socket rides the body's surface (#1718 slice 2b,
    /// `surface::on_surface`): across the back, at the hips or on the belt.
    pub surface: Vec<bool>,
    /// The book resting on the left hand (#1718 slice 2b): its index and a sample of its
    /// vertices in its own frame, which the hand keeps out of the body.
    pub book: Option<(usize, Vec<[f32; 3]>)>,
    /// Each item's socket seated on a figure's body surface ([`Self::seated`]), by the figure's
    /// model, the item and whether it rides stowed.
    seats: Mutex<HashMap<(usize, usize, bool), M4>>,
}

/// The vertices of a book a hand keeps out of the body, sampled evenly.
const BOOK_POINTS: usize = 48;
/// The vertices of an item seated on the body, sampled evenly.
const SEAT_POINTS: usize = 256;
/// The trunk and thigh vertices of a figure an item is seated against, sampled evenly.
const CONTACT_POINTS: usize = 12_000;

/// A figure's trunk and thigh vertices in its rest pose and how far its clothes reach over its
/// body (#1718 slice 2b).
struct RestBody {
    shell: [[f64; surface::SHELL_BINS]; 4],
    points: Vec<[f64; 3]>,
}

/// What a hand does with an item (#1718): holds a two-handed item with the off hand too, or
/// keeps a book on the relaxed left hand out of the body.
#[derive(Clone, Copy, Debug)]
pub enum Hold {
    /// The main hand's joint and the item's grip frame in that joint's frame, the point where
    /// the off hand holds it (in the item's frame, at its held size) and the off hand's socket
    /// in the left hand's frame.
    TwoHanded {
        joint: &'static str,
        socket: M4,
        point: [f32; 3],
        offhand: M4,
    },
    /// The book's place in the left hand's frame and its vertices in its own frame.
    Clear {
        socket: M4,
        points: &'static [[f32; 3]],
    },
}

impl Equipment {
    /// How the hands hold this equipment's items, if they do anything past the clip (#1718):
    /// the two-handed hold of the item its main hand holds in both hands, or the book resting on
    /// the left hand.
    pub fn hold(&'static self) -> Option<Hold> {
        if let Some((index, point, offhand)) = self.offhand.as_ref() {
            let (_, joint, matrix) = self.items.get(*index)?;
            let m = &matrix.elements;
            // The item is held at its size (#1371): its point scales with it.
            let scale = (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt();
            return Some(Hold::TwoHanded {
                joint,
                socket: matrix.elements,
                point: point.map(|axis| axis * scale),
                offhand: offhand.elements,
            });
        }
        let (index, points) = self.book.as_ref()?;
        let (_, _, matrix) = self.items.get(*index)?;
        Some(Hold::Clear {
            socket: matrix.elements,
            points,
        })
    }

    /// `matrix`, item `index`'s socket on `joint` (stowed or its own), seated on the body surface
    /// of `character` (#1718 slice 2b): measured once per figure from its rest pose, as the
    /// socket's joint carries the trunk next to it. A socket off the body (a hand's) is as it is.
    fn seated(
        &self,
        character: &Model,
        index: usize,
        stowed: bool,
        joint: &str,
        matrix: &three_d_animation::Mat4,
    ) -> three_d_animation::Mat4 {
        if !stowed && !self.surface.get(index).copied().unwrap_or(false) {
            return *matrix;
        }
        let key = (std::ptr::from_ref(character) as usize, index, stowed);
        let mut seats = self.seats.lock().expect("the seats are not poisoned");
        let seated = *seats.entry(key).or_insert_with(|| {
            let Some(item) = self.items.get(index).map(|(model, ..)| model) else {
                return matrix.elements;
            };
            let across = stowed && joint == "spine_03";
            character.seat(
                joint,
                &matrix.elements,
                &item.rest_points(SEAT_POINTS),
                across,
            )
        });
        three_d_animation::Mat4 { elements: seated }
    }
}

/// The `grip.offhand` frame (#1718) of the bundle item drawn from glTF `entry`, in its frame;
/// `None` for an item held in one hand, or while its descriptor is not at hand.
fn offhand_point(entry: &str) -> Option<[f32; 3]> {
    item_frame(entry, grip::OFFHAND_FRAME)
}

fn item_frame(entry: &str, name: &str) -> Option<[f32; 3]> {
    let stem = entry.strip_suffix(".gltf")?;
    let path = format!("{stem}.humanoid-item.json");
    let files = ranger_bundle::files();
    crate::bundled::aside(|| files.ready(&path))?;
    let item: serde_json::Value = serde_json::from_slice(files.get(&path)?).ok()?;
    let frame = item["frames"]
        .as_array()?
        .iter()
        .find(|frame| frame["name"] == name)?;
    let at = frame["translation"].as_array()?;
    Some(std::array::from_fn(|axis| {
        at.get(axis)
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.) as f32
    }))
}

/// A held item's level-of-detail chain (`humanoid-item` `lods`, asset-tooling #960 tiers): its
/// levels finest first, the finest being the item's own model, and each coarser level's model,
/// imported on its first use.
pub(super) struct ItemLods {
    chain: mmorpg_presentation::lod::EntryLods,
    /// Per level after the finest, its glTF and model.
    coarser: Vec<(&'static str, OnceLock<Model>)>,
}

impl ItemLods {
    /// The chain of the item whose finest glTF is `path`, read once; `None` for an item without
    /// one, or while its descriptors are not at hand.
    fn of(path: &'static str) -> Option<&'static Self> {
        static CHAINS: OnceLock<Mutex<HashMap<&'static str, Option<&'static ItemLods>>>> =
            OnceLock::new();
        let chains = CHAINS.get_or_init(Mutex::default);
        if let Some(&known) = chains
            .lock()
            .expect("the item chains are not poisoned")
            .get(path)
        {
            return known;
        }
        let stem = path.strip_suffix(".gltf")?;
        let files = ranger_bundle::files();
        let chain_path = format!("{stem}.kit-lod-chain.json");
        // Descriptors still to come are asked again on a later sample.
        let read = |path: &str| -> Option<serde_json::Value> {
            crate::bundled::aside(|| files.ready(path))?;
            serde_json::from_slice(files.get(path)?).ok()
        };
        let lods = if files.contains(&chain_path) {
            let (Some(chain), Some(item)) = (
                read(&chain_path),
                read(&format!("{stem}.humanoid-item.json")),
            ) else {
                return None;
            };
            Self::parse(&chain, &item)
        } else {
            // Without a published chain the item has its one level.
            None
        };
        chains
            .lock()
            .expect("the item chains are not poisoned")
            .insert(path, lods);
        lods
    }

    /// The chain of an item's `kit-lod-chain` and `humanoid-item` descriptors: the item's
    /// selection rule over the tiered chain (`kit-lod-chain-v1`), its levels found among the
    /// bundle's entries.
    fn parse(chain: &serde_json::Value, item: &serde_json::Value) -> Option<&'static Self> {
        let descriptor = serde_json::json!({
            "lodSelection": item["lodSelection"],
            "lodPolicy": chain["lodPolicy"],
            "assets": chain["assets"],
        });
        let chain = mmorpg_presentation::lod::descriptor_lods(&descriptor)
            .ok()?
            .into_iter()
            .next()?;
        let key = item["item"].as_str()?;
        let coarser = chain
            .levels
            .get(1..)?
            .iter()
            .map(|(variant, _)| {
                let entry = format!("{key}/{variant}");
                let (_, path) = ranger_bundle::ENTRIES.iter().find(|(e, _)| *e == entry)?;
                Some((*path, OnceLock::new()))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Box::leak(Box::new(Self { chain, coarser })))
    }

    /// The level of detail drawn at `detail`: 0 for the finest.
    fn level(&self, detail: ItemDetail) -> usize {
        self.chain
            .level(self.chain.radius * detail.per_metre, detail.bias)
    }

    /// The model of level `level` past the finest, imported on its first use; `None` while
    /// its files are still to come, when the finer level stands in.
    fn coarser(&self, level: usize) -> Option<&Model> {
        let (path, model) = self.coarser.get(level.checked_sub(1)?)?;
        if let Some(model) = model.get() {
            return Some(model);
        }
        let files = ranger_bundle::files();
        let parsed = crate::bundled::aside(|| {
            files
                .ready(path)
                .then(|| Model::parse_textured(&ranger_model(path), "").ok())
                .flatten()
        })??;
        Some(model.get_or_init(|| parsed))
    }
}

/// How large the held items of a figure appear (#1699): a sphere of one metre's projected size
/// at the figure's distance ([`mmorpg_presentation::lod`]'s metric), in eighth-octave steps so a
/// held pose is sampled again only as the camera moves about a tenth nearer or farther, and the
/// graphics preset's level-of-detail bias.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct ItemDetail {
    per_metre: f64,
    bias: f64,
}

impl ItemDetail {
    /// Seen from `eye` with a vertical field of view of `fov_y_degrees`, a figure at `at`.
    pub fn seen(eye: [f32; 3], at: [f64; 3], fov_y_degrees: f32, bias: f64) -> Self {
        let distance = std::array::from_fn::<f64, 3, _>(|axis| at[axis] - f64::from(eye[axis]))
            .iter()
            .map(|d| d * d)
            .sum::<f64>()
            .sqrt()
            .max(1e-3);
        let tan = (f64::from(fov_y_degrees).to_radians() / 2.).tan().max(1e-6);
        let step = ((1. / (distance * tan)).log2() * 8.).round();
        Self {
            per_metre: (step / 8.).exp2(),
            bias,
        }
    }
}

thread_local! {
    /// The detail the items drawn on this thread are drawn at ([`with_item_detail`]); `None`
    /// draws every item at its finest level.
    static ITEM_DETAIL: std::cell::Cell<Option<ItemDetail>> = const { std::cell::Cell::new(None) };
}

/// Runs `draw` with the held items it draws at `detail`'s levels (#1699).
pub(super) fn with_item_detail<T>(detail: Option<ItemDetail>, draw: impl FnOnce() -> T) -> T {
    let outer = ITEM_DETAIL.replace(detail);
    let value = draw();
    ITEM_DETAIL.set(outer);
    value
}

/// The throwing knife, venom flask and blasting bomb (asset-tooling #467) in
/// [`Throwable::ALL`]'s order, each with its origin at its grip frame, and the sockets a throw
/// moves its item between: [`THROWABLE_BELT_SOCKET`] until the draw, [`THROWABLE_SOCKET`] from
/// the draw to the release.
pub(super) struct Throwables {
    hand: (&'static str, three_d_animation::Mat4),
    belt: Option<(&'static str, three_d_animation::Mat4)>,
}

/// The bundle glTF of a throwable's item.
fn throwable_file(throwable: Throwable) -> &'static str {
    match throwable {
        Throwable::Knife => ranger_bundle::THROWING_KNIFE,
        Throwable::Flask => ranger_bundle::VENOM_FLASK,
        Throwable::Bomb => ranger_bundle::BLASTING_BOMB,
    }
}

/// A carried crossbow (#607): its item, the arrow standing in for its bolt, and where the
/// crossbow sits on [`CROSSBOW_LEFT_JOINT`] through the reload's hand-off.
pub(super) struct CarriedCrossbow {
    index: usize,
    bolt: Option<usize>,
    /// The crossbow's grip frame in the left hand's frame where the reload's `leftHandSeconds`
    /// begin, measured once from the reload's pose: the hand-off keeps it where it was.
    left: OnceLock<Option<M4>>,
}

/// A carried bow (#556): its item, the [`BOW_HAND_SOCKET`] it is held at through the bow cycle,
/// and its [`BOW_NOCK_JOINT`] node.
pub(super) struct Bow {
    index: usize,
    hand: (&'static str, three_d_animation::Mat4),
    nock: Option<usize>,
    /// Carried beside another hand weapon (#1378, `Loadout::bow_beside_weapon`): in hand only
    /// through a shot, the other weapon stowed meanwhile.
    beside: bool,
}

/// The male Ranger's `humanoid-clips` traversal data for the shared presenter (#500).
pub(super) fn ranger_motions() -> Arc<Motions> {
    static MOTIONS: OnceLock<Arc<Motions>> = OnceLock::new();
    Arc::clone(MOTIONS.get_or_init(|| {
        let descriptor = std::str::from_utf8(ranger_file(ranger_bundle::MOTIONS))
            .expect("the humanoid-clips descriptor is UTF-8");
        let motions =
            Motions::parse(descriptor).expect("the humanoid-clips descriptor is humanoid-clips-v1");
        Arc::new(motions)
    }))
}

/// Reads the Ranger's motions ahead of the first figure, once a page holds their file.
#[cfg(target_arch = "wasm32")]
pub(crate) fn warm_motions() {
    if figure_ready(Figure::Male) {
        let _ = ranger_motions();
    }
}

/// Each clip's cloth chain pose (#500) in a figure's `humanoid-clips` descriptor `bytes`.
fn secondary_of(bytes: &[u8]) -> BTreeMap<String, SecondaryPose> {
    let descriptor: serde_json::Value =
        serde_json::from_slice(bytes).expect("the humanoid-clips descriptor is JSON");
    traversal::secondary_poses(&descriptor)
}

/// The male Ranger's cloth chain poses (#500).
fn ranger_secondary() -> &'static BTreeMap<String, SecondaryPose> {
    static POSES: OnceLock<BTreeMap<String, SecondaryPose>> = OnceLock::new();
    POSES.get_or_init(|| secondary_of(ranger_file(ranger_bundle::MOTIONS)))
}

/// Each clip's `humanoid-clips` `bow` draw (#556): its sample rate and `drawMeters`.
fn bow_draws() -> &'static BTreeMap<String, (f32, Vec<f32>)> {
    static DRAWS: OnceLock<BTreeMap<String, (f32, Vec<f32>)>> = OnceLock::new();
    DRAWS.get_or_init(|| {
        let motions: serde_json::Value =
            serde_json::from_slice(ranger_file(ranger_bundle::MOTIONS))
                .expect("the humanoid-clips descriptor is JSON");
        motions["clips"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|clip| {
                let bow = &clip["bow"];
                let rate = bow["sampleRate"].as_f64()? as f32;
                let meters = bow["drawMeters"]
                    .as_array()?
                    .iter()
                    .map(|v| v.as_f64().map(|v| v as f32))
                    .collect::<Option<Vec<_>>>()?;
                Some((clip["name"].as_str()?.to_owned(), (rate, meters)))
            })
            .collect()
    })
}

/// The `humanoid-sockets` socket `id` as its joint and column-major transform.
fn socket(descriptor: &serde_json::Value, id: &str) -> (&'static str, three_d_animation::Mat4) {
    socket_of(descriptor, id).unwrap_or_else(|| panic!("the bundle declares socket {id}"))
}

/// [`socket`], or `None` when the bundle does not declare it.
fn socket_of(
    descriptor: &serde_json::Value,
    id: &str,
) -> Option<(&'static str, three_d_animation::Mat4)> {
    let (joint, matrix) = socket_transform(descriptor, id)?;
    Some((Box::leak(joint.to_owned().into_boxed_str()), matrix))
}

fn socket_transform<'a>(
    descriptor: &'a serde_json::Value,
    id: &str,
) -> Option<(&'a str, three_d_animation::Mat4)> {
    let entry = descriptor["sockets"]
        .as_array()
        .and_then(|sockets| sockets.iter().find(|socket| socket["id"] == id))?;
    let numbers = |key: &str| -> Vec<f32> {
        entry[key]
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .filter_map(|v| v.as_f64())
                    .map(|v| v as f32)
                    .collect()
            })
            .unwrap_or_default()
    };
    let (t, q) = (numbers("translation"), numbers("rotation"));
    let mut matrix = three_d_animation::Mat4::IDENTITY;
    matrix.elements = trs([t[0], t[1], t[2]], [q[0], q[1], q[2], q[3]], [1.; 3]);
    Some((entry["joint"].as_str()?, matrix))
}

impl Equipment {
    /// A resident's chore item (#904) on its socket of `figure`, imported once; `None` when the
    /// build has no such item or the figure no such socket, and the hands stay empty.
    pub fn chore(figure: Figure, chore: Chore) -> Option<&'static Self> {
        Self::carried(residents::sockets(figure), 1., chore)
    }

    /// A chore item on its socket of `descriptor`, scaled about its grip.
    fn carried(
        descriptor: &'static serde_json::Value,
        scale: f32,
        chore: Chore,
    ) -> Option<&'static Self> {
        type Chores = HashMap<(usize, &'static str, &'static str), Option<&'static Equipment>>;
        static CHORES: OnceLock<Mutex<Chores>> = OnceLock::new();
        let sockets = std::ptr::from_ref(descriptor) as usize;
        *CHORES
            .get_or_init(Mutex::default)
            .lock()
            .expect("the chore item cache is not poisoned")
            .entry((sockets, chore.item, chore.socket))
            .or_insert_with(|| {
                let entry = format!("{}/default", chore.item);
                ranger_bundle::ENTRIES
                    .iter()
                    .find(|(key, _)| *key == entry)?;
                socket_of(descriptor, chore.socket)?;
                let at = Attachment {
                    item: chore.item,
                    socket: chore.socket,
                };
                let mut item = Self::on(descriptor, &[at]);
                item.hold_at(scale);
                Some(&*Box::leak(Box::new(item)))
            })
    }

    /// Bundle items, each held at its socket of the `humanoid-sockets` `descriptor`.
    fn on(descriptor: &serde_json::Value, attachments: &[Attachment]) -> Self {
        let items: Vec<_> = attachments
            .iter()
            .map(|at| (equipment_path(at.item), at.socket))
            .collect();
        let bolt = |entry: &str, socket_id: &str| {
            entry == ranger_bundle::ARROW && socket_id == BOLT_HAND_SOCKET
        };
        let items_of: Vec<_> = items
            .iter()
            .map(|&(entry, socket_id)| {
                let model = Model::parse_textured(&ranger_model(entry), "")
                    .expect("a bundle item is valid glTF");
                let (joint, mut matrix) = socket(descriptor, socket_id);
                if bolt(entry, socket_id) {
                    // The arrow stands in for the crossbow's bolt at its length (#607).
                    matrix.elements = mul(
                        &matrix.elements,
                        &trs([0.; 3], [0., 0., 0., 1.], [BOLT_SCALE; 3]),
                    );
                }
                (model, joint, matrix)
            })
            .collect();
        let crossbow = items
            .iter()
            .position(|&(entry, socket_id)| {
                entry == ranger_bundle::CROSSBOW && socket_id == CROSSBOW_SOCKET
            })
            .map(|index| CarriedCrossbow {
                index,
                bolt: items
                    .iter()
                    .position(|&(entry, socket_id)| bolt(entry, socket_id)),
                left: OnceLock::new(),
            });
        let bow = items
            .iter()
            .position(|&(entry, socket_id)| {
                entry == ranger_bundle::BOW && socket_id == BOW_STOWED_SOCKET
            })
            .map(|index| Bow {
                index,
                hand: socket(descriptor, BOW_HAND_SOCKET),
                nock: items_of[index].0.node(BOW_NOCK_JOINT),
                beside: items
                    .iter()
                    .any(|&(_, socket_id)| socket_id.starts_with("hand_")),
            });
        // A dagger in either hand sheathes at that hip for a throw or a bandage (#603).
        let sheaths: Vec<_> = items
            .iter()
            .map(|&(entry, socket_id)| {
                let hand = ["hand_l.weapon", "hand_r.weapon"]
                    .iter()
                    .position(|&hand| hand == socket_id)
                    .filter(|_| entry == ranger_bundle::DAGGER)?;
                Some((hand, socket_of(descriptor, DAGGER_SHEATH_SOCKETS[hand])?))
            })
            .collect();
        let throwables = sheaths
            .iter()
            .any(|sheath| matches!(sheath, Some((1, _))))
            .then(|| Throwables {
                hand: socket(descriptor, THROWABLE_SOCKET),
                belt: socket_of(descriptor, THROWABLE_BELT_SOCKET),
            });
        // A two-handed item: the main hand's, whose descriptor says where the off hand holds it
        // (#1718).
        let offhand = items
            .iter()
            .enumerate()
            .find_map(|(index, &(entry, socket_id))| {
                let left = grip::offhand_socket(socket_id)?;
                let point = offhand_point(entry)?;
                Some((index, point, socket_of(descriptor, left)?.1))
            });
        Self {
            offhand,
            surface: items
                .iter()
                .map(|&(_, socket_id)| surface::on_surface(socket_id))
                .collect(),
            book: items
                .iter()
                .zip(&items_of)
                .enumerate()
                .find(|&(_, (&(entry, socket_id), _))| {
                    socket_id == "hand_l.shield" && entry.contains("equipment.book.")
                })
                .map(|(index, (_, (model, ..)))| (index, model.rest_points(BOOK_POINTS))),
            seats: Mutex::default(),
            items: items_of,
            // Each item stows where the shared presentation says (#802): a great weapon across
            // the back (#1073).
            stowed: attachments
                .iter()
                .map(|at| socket_of(descriptor, stow_socket(at.item, at.socket)?))
                .collect(),
            hanging: items
                .iter()
                .map(|&(_, socket_id)| sway::hangs(socket_id))
                .collect(),
            bow,
            sheaths,
            throwables,
            crossbow,
            chains: items.iter().map(|&(entry, _)| entry).collect(),
        }
    }

    /// Where the crossbow's grip frame sits in the left hand's frame through the reload's
    /// hand-off (#607): where `character`'s right hand held it at the start of the reload's
    /// `leftHandSeconds`. The reload keys only the upper body, so the hands' relative pose is
    /// the clip's alone.
    fn hand_off(&self, crossbow: &CarriedCrossbow, character: &Model) -> Option<M4> {
        *crossbow.left.get_or_init(|| {
            let reload = Kind::Ranger.clips().crossbow?.reload;
            let [start, _] = ranger_motions().get(reload)?.crossbow?.left_hand?;
            let pose = [Layer::single(reload, start as f32)];
            let left = character.joint(CROSSBOW_LEFT_JOINT, &pose)?.inverse()?;
            let (_, joint, socket) = &self.items[crossbow.index];
            let right = character.joint(joint, &pose)?;
            Some(mul(&left.elements, &mul(&right.elements, &socket.elements)))
        })
    }

    /// A right-hand dagger holder's throwable this frame (#603, #611): its item on the belt
    /// before the draw or in the right hand until the release, by `carry`, posed by `pose` and
    /// placed by `placement`.
    pub fn throwable_draws(
        &self,
        id: &DrawKey,
        character: &Model,
        placement: three_d_animation::Mat4,
        posed: &Posed,
        carry: Carry,
        tint: Option<[f32; 3]>,
    ) -> Vec<SceneDraw> {
        let Some(throwables) = &self.throwables else {
            return Vec::new();
        };
        let shown = match (carry.throwable, carry.belted) {
            (Some(item), _) => Some((item, &throwables.hand)),
            (None, Some(item)) => throwables.belt.as_ref().map(|belt| (item, belt)),
            (None, None) => None,
        };
        let Some((item, (joint, socket))) = shown else {
            return Vec::new();
        };
        let Some(at) = character.joint_posed(joint, posed) else {
            return Vec::new();
        };
        let mut held = three_d_animation::Mat4::IDENTITY;
        held.elements = mul(&placement.elements, &mul(&at.elements, &socket.elements));
        let index = Throwable::ALL
            .iter()
            .position(|&t| t == item)
            .expect("every throwable is listed");
        static MODELS: [OnceLock<Model>; Throwable::ALL.len()] =
            [const { OnceLock::new() }; Throwable::ALL.len()];
        let path = throwable_file(item);
        if MODELS[index].get().is_none() && !ranger_bundle::files().ready(path) {
            return Vec::new();
        }
        MODELS[index]
            .get_or_init(|| {
                Model::parse_textured(&ranger_model(path), "").expect("a throwable is valid glTF")
            })
            .draws_placed(&id.part(item.into()), held, &[], tint)
    }

    /// The socket items of a loadout (asset-tooling #375, #379), as the shared presentation
    /// attaches them ([`Loadout::attachments`], #1012), imported once per loadout. The bow rests
    /// in its bind pose on the back.
    pub fn loadout(loadout: Loadout) -> &'static Self {
        Self::loadout_on(Figure::Male, loadout)
    }

    /// The authored headwear item worn on the head (#374), as the shared presentation dresses it
    /// ([`Hat::attachments`], #1059); the hood is the character's own part and the class
    /// headwear the outfit's (#379).
    pub fn headwear(hat: Hat) -> Option<&'static Self> {
        Self::headwear_on(Figure::Male, hat)
    }

    /// The sockets a player's items sit on, and the body they are of: the woman's own, else the
    /// Ranger's.
    fn body_sockets(figure: Figure) -> (Figure, &'static serde_json::Value) {
        garments::sockets(figure)
            .filter(|_| figure == Figure::Female)
            .map_or_else(
                || (Figure::Male, residents::sockets(Figure::Male)),
                |own| (figure, own),
            )
    }
}

/// The embedded glTF of the `humanoid-equipment` entry `item` (its default variant).
fn equipment_path(item: &str) -> &'static str {
    ranger_bundle::ENTRIES
        .iter()
        .find(|(entry, _)| entry.strip_suffix("/default") == Some(item))
        .map(|&(_, path)| path)
        .unwrap_or_else(|| panic!("the equipment bundle has no {item}"))
}

/// The Ranger's `humanoid-appearance` descriptor.
fn appearance() -> &'static serde_json::Value {
    static APPEARANCE: OnceLock<serde_json::Value> = OnceLock::new();
    APPEARANCE.get_or_init(|| {
        serde_json::from_slice(ranger_file(ranger_bundle::APPEARANCE))
            .expect("the appearance descriptor is JSON")
    })
}

/// The tint materials `appearance`'s hair `entry` declares; none when it lists no such hair.
fn tint_materials(appearance: &serde_json::Value, entry: &str) -> Vec<String> {
    appearance["hair"]
        .as_array()
        .and_then(|styles| styles.iter().find(|style| style["entry"] == entry))
        .map(|style| strings(&style["tintMaterials"]))
        .unwrap_or_default()
}

fn strings(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// Whether the viewer's headwear hides the hair (#376): the hood, or an item whose
/// `humanoid-appearance` headwear entry lists `hair`. The class headwear hides it only under
/// the outfit's own hood ([`ClassOutfit::hood`]).
pub fn hides_hair(hat: Option<Hat>) -> bool {
    match hat {
        None | Some(Hat::Class) => return false,
        Some(Hat::Hood) => return true,
        Some(_) => {}
    }
    let worn = hat.map_or(&[][..], Hat::attachments);
    appearance()["headwear"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| worn.iter().any(|at| item["entry"] == at.item))
        .any(|item| {
            strings(&item["hides"])
                .iter()
                .any(|hidden| hidden == "hair")
        })
}

impl Equipment {
    /// `model` alone, on the `head.hair` socket: a hair kit piece (#677).
    fn on_head_hair(model: Model) -> Self {
        let (joint, matrix) = socket(residents::sockets(Figure::Male), HAIR_SOCKET);
        Self {
            offhand: None,
            surface: Vec::new(),
            book: None,
            seats: Mutex::default(),
            items: vec![(model, joint, matrix)],
            stowed: vec![None],
            hanging: vec![false],
            bow: None,
            sheaths: vec![None],
            throwables: None,
            crossbow: None,
            chains: Vec::new(),
        }
    }

    /// The starter hair (#376: [`STARTER_HAIR`], Brown) on [`HAIR_SOCKET`]; native has no hair
    /// picker. None while its piece's files are not at hand (#1470).
    pub fn hair() -> Option<&'static Self> {
        static HAIR: OnceLock<Equipment> = OnceLock::new();
        if let Some(hair) = HAIR.get() {
            return Some(hair);
        }
        let built = crate::bundled::whole(|| {
            let key = STARTER_HAIR.entry();
            let mut hair = residents::kit_hair(key).map_or_else(
                || Self::on(residents::sockets(Figure::Male), &[]),
                Self::on_head_hair,
            );
            if hair.items.is_empty() {
                return hair;
            }
            let look = residents::look(Figure::Male);
            let materials = tint_materials(look, key);
            let tint = look["tints"]
                .as_array()
                .and_then(|tints| tints.iter().find(|tint| tint["id"] == "tint.brown"))
                .and_then(|tint| tint["baseColorFactor"].as_array())
                .map(|c| std::array::from_fn(|i| c[i].as_f64().unwrap_or(1.) as f32))
                .expect("the appearance declares tint.brown");
            for (model, _, _) in &mut hair.items {
                model.tint(&materials, tint);
            }
            hair
        })?;
        Some(HAIR.get_or_init(|| built))
    }

    /// A player's chosen hair (#1371, #1373) on its body's [`HAIR_SOCKET`], in its colour, from
    /// the fit catalogue (`units::hair`): a hair kit piece on the man (as [`Self::hair`]), the
    /// woman's own long hair or buns on her, a textured hair kit piece in either head's fit, placed
    /// by the kit's own fit socket; `None` when bald or when the build lacks the piece. Imported
    /// once per figure, style and colour, never per frame.
    pub fn player_hair(look: &PlayerLook) -> Option<&'static Self> {
        type Hairs = HashMap<(Figure, &'static str, &'static str), Option<&'static Equipment>>;
        static HAIRS: OnceLock<Mutex<Hairs>> = OnceLock::new();
        let (entry, fit) = look.hair_piece()?;
        let figure = look.figure;
        let key = (figure, entry, look.tint());
        let hairs = HAIRS.get_or_init(Mutex::default);
        if let Some(hair) = hairs
            .lock()
            .expect("the hair cache is not poisoned")
            .get(&key)
        {
            return *hair;
        }
        // Kept only when every file it needed was at hand (#1470): a piece still to come is
        // tried again, not remembered as missing.
        let hair = crate::bundled::whole(|| {
            (|| {
                let (mut model, sockets, materials) = match fit.kit {
                    HairKit::HairKit => (
                        residents::kit_hair(entry)?,
                        garments::sockets(figure)
                            .unwrap_or_else(|| residents::sockets(Figure::Male))
                            .clone(),
                        tint_materials(residents::look(Figure::Male), entry),
                    ),
                    HairKit::Body => {
                        let path = garments::body_hair(figure, entry)?;
                        if !garments::body_files(figure).ready(path) {
                            return None;
                        }
                        let model =
                            Model::parse(&bundle_glb(path, garments::body_files(figure)), "")
                                .ok()?;
                        (
                            model,
                            garments::sockets(figure)?.clone(),
                            tint_materials(garments::descriptor(figure), entry),
                        )
                    }
                    HairKit::Textured => {
                        let kit = residents::textured_hair_kit()?;
                        let (translation, rotation) =
                            hair_catalogue::kit_fit_socket(kit, fit.variant)?;
                        let model = residents::textured_hair(entry, fit.variant)?;
                        let materials = tint_materials(kit, entry);
                        // The kit's fit socket on the body's head joint: the piece's Head lands
                        // on the figure's whatever height the kit fitted it at.
                        let joint = socket_of(garments::sockets(figure)?, HAIR_SOCKET)?.0;
                        let sockets = serde_json::json!({ "sockets": [{
                            "id": HAIR_SOCKET, "joint": joint,
                            "translation": translation, "rotation": rotation,
                        }] });
                        (model, sockets, materials)
                    }
                };
                if let Some(colour) = garments::tint_colour(figure, look.tint()) {
                    model.tint(&materials, colour);
                }
                let (joint, matrix) = socket_of(&sockets, HAIR_SOCKET)?;
                Some(Self::single(model, joint, matrix))
            })()
        })?;
        *hairs
            .lock()
            .expect("the hair cache is not poisoned")
            .entry(key)
            .or_insert_with(|| hair.map(|hair| &*Box::leak(Box::new(hair))))
    }

    /// A player's beard (#1373): the hair kit piece of its facial hair on the body's
    /// `head.armor` socket, in the facial hair colour; `None` for none, stubble (painted in the
    /// head skin) or without the kit. Imported once per entry, colour and age (#1372).
    pub fn player_beard(look: &PlayerLook) -> Option<&'static Self> {
        type Beards =
            HashMap<(&'static str, &'static str, mmorpg_core::Age), Option<&'static Equipment>>;
        static BEARDS: OnceLock<Mutex<Beards>> = OnceLock::new();
        let entry = look.beard_entry()?;
        let figure = look.figure;
        let key = (entry, look.facial_tint(), look.detail.age);
        let beards = BEARDS.get_or_init(Mutex::default);
        if let Some(beard) = beards
            .lock()
            .expect("the beard cache is not poisoned")
            .get(&key)
        {
            return *beard;
        }
        // Kept only when its files were at hand (#1470), as the hair is.
        let beard = crate::bundled::whole(|| {
            (|| {
                let mut model = residents::kit_beard(entry)?;
                // The beard follows the face's age (#1372: `ages.followers`).
                model.morph(
                    None,
                    &mmorpg_presentation::units::face::age_weights(
                        garments::descriptor(figure),
                        look.detail.age,
                    ),
                );
                let facial = &residents::look(Figure::Male)["facialHair"];
                let option = facial["options"]
                    .as_array()
                    .and_then(|options| options.iter().find(|option| option["entry"] == entry))?;
                if let Some(colour) = garments::tint_colour(figure, look.facial_tint()) {
                    model.tint(&strings(&option["tintMaterials"]), colour);
                }
                let at = option["socket"].as_str().unwrap_or(HEADWEAR_SOCKET);
                let (joint, matrix) = socket_of(garments::sockets(figure)?, at)?;
                Some(Self::single(model, joint, matrix))
            })()
        })?;
        *beards
            .lock()
            .expect("the beard cache is not poisoned")
            .entry(key)
            .or_insert_with(|| beard.map(|beard| &*Box::leak(Box::new(beard))))
    }

    /// `model` alone on `joint` at `matrix`.
    fn single(model: Model, joint: &'static str, matrix: three_d_animation::Mat4) -> Self {
        Self {
            offhand: None,
            surface: Vec::new(),
            book: None,
            seats: Mutex::default(),
            items: vec![(model, joint, matrix)],
            stowed: vec![None],
            hanging: vec![false],
            bow: None,
            sheaths: vec![None],
            throwables: None,
            crossbow: None,
            chains: Vec::new(),
        }
    }

    /// Scales every item about its grip (the socket's origin) by `scale`, on every socket it can
    /// ride (#1371): held, stowed, the bow's hand, the dagger sheaths and the throwables'.
    fn hold_at(&mut self, scale: f32) {
        if scale == 1. {
            return;
        }
        let scaled = |matrix: &mut three_d_animation::Mat4| {
            matrix.elements = mul(
                &matrix.elements,
                &trs([0.; 3], [0., 0., 0., 1.], [scale; 3]),
            );
        };
        for (_, _, matrix) in &mut self.items {
            scaled(matrix);
        }
        for (_, matrix) in self.stowed.iter_mut().flatten() {
            scaled(matrix);
        }
        if let Some(bow) = &mut self.bow {
            scaled(&mut bow.hand.1);
        }
        for (_, (_, matrix)) in self.sheaths.iter_mut().flatten() {
            scaled(matrix);
        }
        if let Some(throwables) = &mut self.throwables {
            scaled(&mut throwables.hand.1);
            if let Some((_, matrix)) = &mut throwables.belt {
                scaled(matrix);
            }
        }
    }

    /// A player's carried load or chore item (#1077, #1371) on its body: the man's as
    /// [`Self::chore`] has it, the woman's on her own socket at the man's world size
    /// (`appearance::held_item_scale`); `None` when the build has no such item or socket.
    pub fn player_chore(figure: Figure, chore: Chore) -> Option<&'static Self> {
        let (figure, descriptor) = Self::body_sockets(figure);
        Self::carried(descriptor, garments::held_scale(figure), chore)
    }

    /// [`Self::headwear`] on `figure`'s generic body (#1371): on the woman's own head socket. It
    /// follows her body, so it takes no held-item scale.
    pub fn headwear_on(figure: Figure, hat: Hat) -> Option<&'static Self> {
        static HEADWEAR: [[OnceLock<Equipment>; Hat::ALL.len()]; 2] =
            [const { [const { OnceLock::new() }; Hat::ALL.len()] }; 2];
        let attachments = hat.attachments();
        if attachments.is_empty() {
            return None;
        }
        let index = Hat::ALL
            .iter()
            .position(|&each| each == hat)
            .expect("every headwear is listed");
        let (figure, descriptor) = Self::body_sockets(figure);
        Some(HEADWEAR[figure as usize][index].get_or_init(|| Self::on(descriptor, attachments)))
    }

    /// [`Self::loadout`] on `figure`'s generic body (#1371): the woman's weapons and props on her
    /// own sockets, so they sit in her hands, scaled about their grips to the man's world size
    /// (`appearance::held_item_scale`); the man's are the Ranger's.
    pub fn loadout_on(figure: Figure, loadout: Loadout) -> &'static Self {
        static LOADOUTS: [[OnceLock<Equipment>; Loadout::VARIANTS.len()]; 2] =
            [const { [const { OnceLock::new() }; Loadout::VARIANTS.len()] }; 2];
        let index = Loadout::VARIANTS
            .iter()
            .position(|&each| each == loadout)
            .expect("every loadout is listed");
        let (figure, descriptor) = Self::body_sockets(figure);
        LOADOUTS[figure as usize][index].get_or_init(|| {
            let mut equipment = Self::on(descriptor, loadout.attachments());
            equipment.hold_at(garments::held_scale(figure));
            equipment
        })
    }
}

/// The glTF nodes of the Ranger's toggleable hood (`humanoid-appearance` part `outfit.hood`).
pub fn hood_nodes() -> &'static [String] {
    static NODES: OnceLock<Vec<String>> = OnceLock::new();
    NODES.get_or_init(|| {
        appearance()["parts"]
            .as_array()
            .and_then(|parts| parts.iter().find(|part| part["id"] == "outfit.hood"))
            .and_then(|hood| hood["nodes"].as_array())
            .expect("the appearance declares the outfit.hood part")
            .iter()
            .map(|node| node.as_str().expect("a hood node name").to_owned())
            .collect()
    })
}

/// Armour plates on their `humanoid-sockets` sockets, authored in rest model space with the
/// socket as origin: the socket id, the plate and its joint and socket transform.
pub(super) struct Plates {
    items: Vec<(String, Model, &'static str, three_d_animation::Mat4)>,
}

impl Plates {
    /// The `pieces` (`{node, socket}`) of the armour entry embedded at `path`.
    fn of(path: &str, pieces: &serde_json::Value) -> Self {
        let descriptor: serde_json::Value =
            serde_json::from_slice(ranger_file(ranger_bundle::SOCKETS))
                .expect("the sockets descriptor is JSON");
        let armor = Model::parse(&ranger_model(path), "").expect("a bundle armour is valid glTF");
        Self {
            items: pieces
                .as_array()
                .into_iter()
                .flatten()
                .map(|piece| {
                    let node = piece["node"].as_str().expect("an armour piece node");
                    let id = piece["socket"].as_str().expect("an armour piece socket");
                    let (joint, matrix) = socket(&descriptor, id);
                    (id.to_owned(), armor.piece(node), joint, matrix)
                })
                .collect(),
        }
    }

    /// Draws of the plates whose socket `keep` accepts, on a character posed at `placement`.
    pub fn draws(
        &self,
        id: &DrawKey,
        character: &Model,
        placement: three_d_animation::Mat4,
        posed: &Posed,
        tint: Option<[f32; 3]>,
        keep: impl Fn(&str) -> bool,
    ) -> Vec<SceneDraw> {
        let mut draws = Vec::new();
        for (index, (socket, model, joint, matrix)) in self.items.iter().enumerate() {
            if !keep(socket) {
                continue;
            }
            let Some(at) = character.joint_posed(joint, posed) else {
                continue;
            };
            let mut held = three_d_animation::Mat4::IDENTITY;
            held.elements = mul(&mul(&placement.elements, &at.elements), &matrix.elements);
            draws.extend(model.draws_placed(&id.part(Part::Plate(index)), held, &[], tint));
        }
        draws
    }
}

/// The `humanoid-appearance` outfit `id`.
fn outfit_entry(id: &str) -> &'static serde_json::Value {
    appearance()["outfits"]
        .as_array()
        .and_then(|outfits| outfits.iter().find(|outfit| outfit["id"] == id))
        .unwrap_or_else(|| panic!("the appearance declares {id}"))
}

/// A class starter outfit (asset-tooling #379): the character in its outfit variant with the
/// `classTrim` in the class colour, its armour plates and its own hood garment.
pub(super) struct ClassOutfit {
    pub model: Model,
    pub plates: Plates,
    /// The glTF nodes of the outfit's hood garment; empty when it has none.
    pub hood: Vec<String>,
    /// Whether the preset wears hair (the native client draws the starter hair).
    pub hair: bool,
    /// Whether the outfit variant keeps the bundle's own hood for `wayfarer-hood`.
    pub base_hood: bool,
}

/// The starter outfit of `outfit`'s class, imported once per process on first use; None while
/// its outfit variant's files are not at hand (#1470).
pub(super) fn class_outfit(outfit: Outfit) -> Option<&'static ClassOutfit> {
    static OUTFITS: OnceLock<Vec<OnceLock<ClassOutfit>>> = OnceLock::new();
    let slots = OUTFITS.get_or_init(|| {
        ranger_bundle::OUTFITS
            .iter()
            .map(|_| OnceLock::new())
            .collect()
    });
    let index = ranger_bundle::OUTFITS
        .iter()
        .position(|(preset, _, _)| *preset == outfit.preset())
        .expect("every class preset is embedded");
    if let Some(worn) = slots[index].get() {
        return Some(worn);
    }
    if !(ranger_bundle::files().ready(ranger_bundle::OUTFITS[index].1)
        & ranger_bundle::files().ready(ranger_bundle::OUTFITS[index].2))
    {
        return None;
    }
    Some(slots[index].get_or_init(|| {
        let (preset_id, path, armor) = ranger_bundle::OUTFITS[index];
        let preset = appearance()["presets"]
            .as_array()
            .and_then(|presets| presets.iter().find(|preset| preset["id"] == preset_id))
            .expect("the appearance declares the class preset");
        let entry = outfit_entry(preset["outfit"].as_str().expect("a preset outfit"));
        let mut model = Model::parse_with_clips(
            ranger_model(path).into(),
            Kind::Ranger.clips().idle,
            Some(ranger_clips()),
            Maps::Baked,
        )
        .expect("a class outfit is valid glTF")
        .with_secondary(ranger_secondary());
        let trim = &entry["classTrim"];
        let from = trim["defaultBaseColorFactor"]
            .as_array()
            .map(|c| std::array::from_fn(|i| c[i].as_f64().unwrap_or(1.) as f32))
            .expect("the outfit declares its classTrim colour");
        model.retint(&strings(&trim["materials"]), from, outfit.trim());
        // The preset's face, as the browser draws every class outfit but the viewer's own.
        let variant = entry["skins"]
            .as_array()
            .and_then(|skins| skins.iter().find(|skin| skin["id"] == preset["skin"]))
            .and_then(|skin| skin["variant"].as_str())
            .unwrap_or_default();
        model.morph(
            Some(&strings(&appearance()["face"]["nodes"])),
            &residents::face_morphs(Figure::Male, preset, variant),
        );
        let hood = entry["garments"]
            .as_array()
            .and_then(|garments| {
                garments
                    .iter()
                    .find(|garment| garment["id"] == entry["hood"])
            })
            .map(|garment| strings(&garment["nodes"]))
            .unwrap_or_default();
        let base_hood = model.primitives.iter().any(|p| {
            p.node
                .as_ref()
                .is_some_and(|node| hood_nodes().contains(node) && !hood.contains(node))
        });
        ClassOutfit {
            base_hood,
            model,
            plates: Plates::of(armor, &entry["armor"]["pieces"]),
            hood,
            hair: preset["hair"].is_string(),
        }
    }))
}

/// [`class_outfit`] in a build that holds its files, as a test's does.
#[cfg(test)]
fn held_outfit(outfit: Outfit) -> &'static ClassOutfit {
    class_outfit(outfit).expect("the build holds its files")
}

/// The plates equipped drops wear (`imported::DROP_ARMOR_OUTFIT`), imported once.
pub(super) fn drop_plates() -> Option<&'static Plates> {
    static PLATES: OnceLock<Plates> = OnceLock::new();
    if let Some(plates) = PLATES.get() {
        return Some(plates);
    }
    ranger_bundle::files()
        .ready(ranger_bundle::DROP_ARMOR)
        .then(|| {
            PLATES.get_or_init(|| {
                Plates::of(
                    ranger_bundle::DROP_ARMOR,
                    &outfit_entry(DROP_ARMOR_OUTFIT)["armor"]["pieces"],
                )
            })
        })
}

impl Equipment {
    /// Item `index`'s coarser level at the detail this thread draws at ([`with_item_detail`]);
    /// `None` for its finest, an item without a chain and a level whose files are to come.
    fn coarser(&self, index: usize) -> Option<&Model> {
        let detail = ITEM_DETAIL.get()?;
        let lods = ItemLods::of(self.chains.get(index)?)?;
        lods.coarser(lods.level(detail))
    }

    /// Draws of the items held by a character posed at `placement` in `posed`.
    pub fn draws(
        &self,
        id: &DrawKey,
        character: &Model,
        placement: three_d_animation::Mat4,
        posed: &Posed,
        tint: Option<[f32; 3]>,
    ) -> Vec<SceneDraw> {
        self.draws_swung(
            id,
            character,
            placement,
            posed,
            tint,
            sway::Swing::default(),
            None,
            Carry::default(),
        )
    }

    /// [`Self::draws`] with the hanging items turned by `swing` about their grip, in the
    /// model's frame (Atlas 6.6.39), the bow in hand with its nock drawn through a bow `shot`
    /// (#556), and the daggers the `carry` sheathes at the hips (#603).
    #[allow(clippy::too_many_arguments)]
    pub fn draws_swung(
        &self,
        id: &DrawKey,
        character: &Model,
        placement: three_d_animation::Mat4,
        posed: &Posed,
        tint: Option<[f32; 3]>,
        swing: sway::Swing,
        shot: Option<BowShot>,
        carry: Carry,
    ) -> Vec<SceneDraw> {
        let turn = (!swing.is_rest()).then(|| trs([0.; 3], swing.quaternion(), [1.; 3]));
        let mut draws = Vec::new();
        // A crossbowman's crossbow (#607): loaded in the right hand unless the carry says else.
        let loaded = carry.crossbow.unwrap_or(CrossbowCarry {
            bolt: Some(Bolt::Groove),
            ..CrossbowCarry::default()
        });
        let (groove_at, groove_turn) = BOLT_GROOVE;
        let groove = mul(
            &trs(groove_at, groove_turn, [1.; 3]),
            &trs([0.; 3], [0., 0., 0., 1.], [BOLT_SCALE; 3]),
        );
        let mut crossbow_at = None;
        for (index, (model, joint, matrix)) in self.items.iter().enumerate() {
            // The item's level of detail at the figure's distance (#1699).
            let model = self.coarser(index).unwrap_or(model);
            let placed = |socket: &M4| {
                let mut held = three_d_animation::Mat4::IDENTITY;
                held.elements = mul(&placement.elements, socket);
                model.draws_placed(&id.part(Part::Item(index)), held, &[], tint)
            };
            if let Some(crossbow) = self.crossbow.as_ref().filter(|c| c.index == index) {
                // Through the reload's hand-off it rides the left hand where it was (#607).
                let left = self
                    .hand_off(crossbow, character)
                    .filter(|_| loaded.left_hand)
                    .zip(character.joint_posed(CROSSBOW_LEFT_JOINT, posed));
                let socket = match left {
                    Some((offset, hand)) => mul(&hand.elements, &offset),
                    None => {
                        // Stowed, it sits on the back's surface (#1718 slice 2b).
                        let (joint, matrix) = match self.stowed[index].as_ref() {
                            Some((stowed, at)) if carry.weapon_drawn == Some(false) => {
                                (*stowed, self.seated(character, index, true, stowed, at))
                            }
                            _ => (*joint, *matrix),
                        };
                        let Some(at) = character.joint_posed(joint, posed) else {
                            continue;
                        };
                        mul(&at.elements, &matrix.elements)
                    }
                };
                crossbow_at = Some(socket);
                draws.extend(placed(&socket));
                continue;
            }
            if self
                .crossbow
                .as_ref()
                .is_some_and(|c| c.bolt == Some(index))
            {
                // The bolt in the right hand once drawn, in the groove once laid there, and
                // gone between the shot and the draw (#607).
                let socket = match (loaded.bolt, crossbow_at) {
                    (Some(Bolt::Hand), _) => {
                        let Some(at) = character.joint_posed(joint, posed) else {
                            continue;
                        };
                        mul(&at.elements, &matrix.elements)
                    }
                    (Some(Bolt::Groove), Some(crossbow)) => mul(&crossbow, &groove),
                    _ => continue,
                };
                draws.extend(placed(&socket));
                continue;
            }
            let bow = self.bow.as_ref().filter(|bow| bow.index == index);
            let in_hand = bow
                .filter(|bow| shot.is_some() || (!bow.beside && carry.weapon_drawn == Some(true)))
                .map(|bow| (bow, shot));
            // Beside the bow, another hand weapon stows through a shot (#1378).
            let shooting_beside = shot.is_some() && self.bow.as_ref().is_some_and(|bow| bow.beside);
            let sheath = self
                .sheaths
                .get(index)
                .copied()
                .flatten()
                .filter(|&(hand, _)| carry.sheathed[hand])
                .map(|(_, sheath)| sheath);
            let stowed = (carry.weapon_drawn == Some(false) || shooting_beside)
                .then(|| self.stowed.get(index).and_then(Option::as_ref))
                .flatten();
            let (joint, matrix, stowed_on) = match (in_hand, &sheath, stowed) {
                (Some((bow, _)), _, _) => (bow.hand.0, bow.hand.1, None),
                (None, Some((joint, matrix)), _) => (*joint, *matrix, Some(true)),
                (None, None, Some((joint, matrix))) => (*joint, *matrix, Some(true)),
                (None, None, None) => (*joint, *matrix, Some(false)),
            };
            // A back, hip or belt item sits on the body's surface (#1718 slice 2b).
            let matrix = &stowed_on.map_or(matrix, |stowed| {
                self.seated(character, index, stowed, joint, &matrix)
            });
            let Some(at) = character.joint_posed(joint, posed) else {
                continue;
            };
            // The item's grip frame is its origin: holder = placement × joint × socket.
            let mut socket = mul(&at.elements, &matrix.elements);
            if let Some((bow, Some(shot))) = in_hand {
                // The nock follows the clip's draw along the bow's draw axis.
                let draw = bow_draws()
                    .get(shot.clip)
                    .map_or(0., |(rate, table)| draw_meters(table, *rate, shot.time));
                let mut held = three_d_animation::Mat4::IDENTITY;
                held.elements = mul(&placement.elements, &socket);
                let moved = bow.nock.map(|nock| (nock, BOW_DRAW_AXIS.map(|a| a * draw)));
                draws.extend(model.draws_moved(&id.part(Part::Item(index)), held, moved, tint));
                continue;
            }
            if let Some(turn) = turn.filter(|_| self.hanging.get(index) == Some(&true)) {
                // Turn the item about its grip in the model's axes: the grip stays put.
                let grip = [socket[12], socket[13], socket[14]];
                socket = mul(&turn, &socket);
                socket[12..15].copy_from_slice(&grip);
            }
            let mut held = three_d_animation::Mat4::IDENTITY;
            held.elements = mul(&placement.elements, &socket);
            // A chain's hair or beard swings on its own skin; anything else rests as baked.
            draws.extend(model.draws_swung_placed(
                &id.part(Part::Item(index)),
                held,
                tint,
                swing,
                rotation_of(&socket),
            ));
        }
        draws
    }
}

fn ranger_file(path: &str) -> &'static [u8] {
    ranger_bundle::files()
        .get(path)
        .expect("the Ranger file is embedded")
}

/// The male figure's (or an item's) published entry at glTF `path`, as one GLB (#866).
fn ranger_model(path: &str) -> Vec<u8> {
    bundle_glb(path, ranger_bundle::files())
}

/// The male figure's shared clip library (#898), its base family decoded once.
fn ranger_clips() -> &'static ClipLibrary {
    static CLIPS: OnceLock<ClipLibrary> = OnceLock::new();
    CLIPS.get_or_init(|| ClipLibrary::new(ranger_bundle::CLIP_FAMILIES, ranger_file))
}

/// The model file of an imported unit kind at `level`: asset-tooling's Ranger humanoid for
/// players (Atlas 6.3.7), the embedded `greyhaven-wildlife` entries for the beasts (#889) and
/// the `greyhaven-monsters` entries with their levels of detail for the monsters (#1704).
fn source(kind: Kind, level: u8) -> std::borrow::Cow<'static, [u8]> {
    if kind.entry_key().is_none() {
        return ranger_model(ranger_bundle::CHARACTER).into();
    }
    let (path, files) = entry_path(kind, level).expect("the bundles carry every beast and monster");
    bundle_glb(path, files).into()
}

/// The animation library and descriptors used by a figure's body and outfits.
pub(super) fn figure_ready(figure: Figure) -> bool {
    #[cfg(mmorpg_provided_bundles)]
    thread_local! { static READY: std::cell::Cell<[bool; 2]> = const { std::cell::Cell::new([false; 2]) }; }
    #[cfg(mmorpg_provided_bundles)]
    if READY.get()[figure as usize] {
        return true;
    }
    let ready = match figure {
        Figure::Male => ranger_bundle::files().base_ready(),
        Figure::Female => ranger_female_bundle::files().base_ready(),
    };
    #[cfg(mmorpg_provided_bundles)]
    if ready {
        let mut known = READY.get();
        known[figure as usize] = true;
        READY.set(known);
    }
    ready
}

/// Request the worn attachments before decoding or caching their loadout.
pub(super) fn attachments_ready(
    loadout: Option<Loadout>,
    hat: Option<Hat>,
    chore: Option<Chore>,
) -> bool {
    // Most frames revisit the same small set of worn combinations. A page keeps every
    // handed-over file, so a ready combination never needs another bundle search.
    #[cfg(mmorpg_provided_bundles)]
    thread_local! {
        static READY: std::cell::RefCell<std::collections::HashSet<(Option<u8>, Option<u8>, Option<&'static str>)>> =
            std::cell::RefCell::default();
    }
    #[cfg(mmorpg_provided_bundles)]
    let key = (
        loadout.map(|loadout| loadout as u8),
        hat.map(|hat| hat as u8),
        chore.map(|chore| chore.item),
    );
    #[cfg(mmorpg_provided_bundles)]
    if READY.with_borrow(|known| known.contains(&key)) {
        return true;
    }
    let files = ranger_bundle::files();
    let mut ready = true;
    for at in loadout
        .into_iter()
        .flat_map(Loadout::attachments)
        .chain(hat.into_iter().flat_map(Hat::attachments))
    {
        ready &= files.ready(equipment_path(at.item));
    }
    if let Some(chore) = chore
        && let Some((_, path)) = ranger_bundle::ENTRIES
            .iter()
            .find(|(key, _)| key.strip_suffix("/default") == Some(chore.item))
    {
        ready &= files.ready(path);
    }
    #[cfg(mmorpg_provided_bundles)]
    if ready {
        READY.with_borrow_mut(|known| known.insert(key));
    }
    ready
}

/// The published durations drive the presenter's humanoid playback before a particular body is decoded.
pub(super) fn ranger_durations() -> impl Iterator<Item = (String, f32)> {
    ranger_bundle::CLIP_FAMILIES
        .iter()
        .flat_map(|(_, _, clips)| {
            clips
                .iter()
                .map(|(name, duration)| ((*name).to_owned(), *duration))
        })
}

pub(super) fn ranger_model_ready() -> bool {
    #[cfg(mmorpg_provided_bundles)]
    thread_local! { static READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    #[cfg(mmorpg_provided_bundles)]
    if READY.get() {
        return true;
    }
    let ready = figure_ready(Figure::Male) & ranger_bundle::files().ready(ranger_bundle::CHARACTER);
    #[cfg(mmorpg_provided_bundles)]
    READY.set(ready);
    ready
}

/// Whether [`asset`] can decode `kind` now (#1470): the figures' base for the Ranger, the
/// beast's own entry otherwise. Its units stay hidden while the files load.
pub(super) fn asset_ready(kind: Kind) -> bool {
    asset_ready_at(kind, 0)
}

/// Whether [`asset_at`] can decode `kind` at `level` now (#1704).
pub(super) fn asset_ready_at(kind: Kind, level: u8) -> bool {
    match kind.entry_key() {
        None => {
            let files = ranger_bundle::files();
            files.ready(ranger_bundle::MOTIONS)
                & files.ready(ranger_bundle::SOCKETS)
                & files.ready(ranger_bundle::APPEARANCE)
                & ranger_female_bundle::files().ready(ranger_female_bundle::APPEARANCE)
        }
        Some(_) => entry_path(kind, level).is_some_and(|(path, files)| files.ready(path)),
    }
}

/// The parsed model of `kind`, imported once per process on first use, which is after
/// [`asset_ready`] said it can be.
pub(super) fn asset(kind: Kind) -> &'static Asset {
    asset_at(kind, 0)
}

/// The parsed model of `kind` at `level` ([`Kind::lods`], #1704), imported once per process on
/// first use, which is after [`asset_ready_at`] said it can be. A model without levels of
/// detail has only level 0.
pub(super) fn asset_at(kind: Kind, level: u8) -> &'static Asset {
    use mmorpg_presentation::units::imported::LOD_VARIANTS;
    static ASSETS: OnceLock<Vec<OnceLock<Asset>>> = OnceLock::new();
    let slots = ASSETS.get_or_init(|| {
        (0..Kind::VARIANTS.len() * LOD_VARIANTS.len())
            .map(|_| OnceLock::new())
            .collect()
    });
    let index = Kind::VARIANTS
        .iter()
        .position(|candidate| *candidate == kind)
        .expect("every kind is listed");
    let level = if kind.lods().is_some() {
        usize::from(level).min(LOD_VARIANTS.len() - 1)
    } else {
        0
    };
    slots[index * LOD_VARIANTS.len() + level].get_or_init(|| Asset {
        model: Model::parse_with_clips(
            source(kind, u8::try_from(level).unwrap_or(0)),
            kind.entry_key()
                .and_then(wild_rest_clip)
                .unwrap_or(kind.clips().idle),
            matches!(kind, Kind::Ranger).then(ranger_clips),
            // The beasts and monsters sample their whole material per fragment like the ambient
            // animals (#1001, #1962).
            if kind.entry_key().is_some() {
                Maps::Sampled
            } else {
                Maps::Baked
            },
        )
        .expect("an imported unit model is valid glTF")
        .with_secondary(if matches!(kind, Kind::Ranger) {
            ranger_secondary()
        } else {
            const { &BTreeMap::new() }
        })
        .standing_on_origin(kind.fit_height()),
    })
}

impl Model {
    /// A monster stands on its glTF origin, its body `height` metres tall (#1704): fitted by
    /// its body, not by rest bounds its club or sword reaches past. `None` keeps the bounds.
    fn standing_on_origin(mut self, height: Option<f64>) -> Self {
        if let Some(height) = height {
            self.floor = 0.;
            self.height = height as f32;
            self.centre = [0.; 2];
        }
        self
    }
}

#[cfg(test)]
mod rolling_ranger_tests {
    use super::*;

    /// Every loadout imports each shared attachment (#1012) on its socket, in the shared order.
    #[test]
    fn loadouts_wear_the_shared_attachments() {
        let descriptor: serde_json::Value =
            serde_json::from_slice(ranger_file(ranger_bundle::SOCKETS)).expect("sockets JSON");
        for &loadout in Loadout::VARIANTS {
            let attachments = loadout.attachments();
            let equipment = Equipment::loadout(loadout);
            assert_eq!(equipment.items.len(), attachments.len(), "{loadout:?}");
            for ((_, joint, _), at) in equipment.items.iter().zip(attachments) {
                let (socket_joint, _) = socket(&descriptor, at.socket);
                assert_eq!(*joint, socket_joint, "{loadout:?} {}", at.item);
            }
        }
    }

    /// The great axe and the tome draw their painted atlases (asset-tooling #969): base colour,
    /// normal and metallic-roughness maps, the normal map over generated tangents; and their
    /// chains' coarser levels far away (#1699), sharing the finest level's uploads.
    #[test]
    fn held_items_draw_their_materials_and_levels_of_detail() {
        for (loadout, index) in [(Loadout::GreatAxe, 0), (Loadout::CrystalStaffAndTome, 1)] {
            let equipment = Equipment::loadout(loadout);
            let (model, ..) = &equipment.items[index];
            for p in &model.primitives {
                let texture = p.texture.as_ref().expect("a held item samples its atlas");
                assert!(texture.normal.is_some() && texture.metallic_roughness.is_some());
                assert_eq!(p.tangents.len(), p.positions.len(), "{loadout:?}");
            }
            let id = DrawKey::from("held");
            let draws = |detail| {
                with_item_detail(detail, || {
                    let mut placed = three_d_animation::Mat4::IDENTITY;
                    placed.elements = IDENTITY;
                    let model = equipment.coarser(index).unwrap_or(model);
                    model.draws_placed(&id, placed, &[], None)
                })
            };
            let near = draws(None);
            assert!(near[0].mesh.attributes().tangents.is_some(), "{loadout:?}");
            let lods = ItemLods::of(equipment.chains[index]).expect("the item has its chain");
            assert!(lods.coarser.len() >= 2, "{loadout:?}");
            // A tenth of the viewport's height at the reference field of view and 60 m.
            let far = ItemDetail::seen([0.; 3], [0., 0., 60.], 60., 1.);
            assert_eq!(lods.level(far), lods.coarser.len(), "{loadout:?}");
            let triangles = |draws: &[SceneDraw]| -> usize {
                draws.iter().map(|d| d.mesh.indices().len() / 3).sum()
            };
            let far_draws = draws(Some(far));
            assert!(triangles(&far_draws) * 4 < triangles(&near), "{loadout:?}");
            assert_eq!(
                far_draws[0].material.texture.as_ref().map(|t| t.id),
                near[0].material.texture.as_ref().map(|t| t.id),
                "{loadout:?}: one upload for every level"
            );
            // Near, and on the low tier's bias, which never draws the finest level.
            let close = ItemDetail::seen([0.; 3], [0., 0., 1.], 60., 1.);
            assert_eq!(lods.level(close), 0);
            assert_eq!(lods.level(ItemDetail { bias: 2., ..close }), 1);
        }
    }

    /// The run and side-runs the player's 6.3 m/s run plays at their authored pace (#804,
    /// asset-tooling #746) ship in the clips both clients load.
    #[test]
    fn the_ranger_carries_its_runs_at_the_players_speed() {
        let clips = &asset(Kind::Ranger).model.clips;
        let gaits = Kind::Ranger.clips().gaits.expect("the Ranger's gaits");
        for clip in [gaits.run, gaits.run_left, gaits.run_right] {
            assert!(clips.contains_key(clip), "{clip} is in the bundle");
        }
    }

    #[test]
    fn class_outfits_wear_their_plates_trim_and_drops_cover_every_armour_socket() {
        use mmorpg_presentation::units::imported::ARMOR_SOCKETS;
        for &class in mmorpg_core::PlayerClass::VARIANTS {
            let outfit = Outfit::new(class, None);
            let worn = held_outfit(outfit);
            assert!(!worn.plates.items.is_empty(), "{class:?} wears its armour");
            assert!(worn.model.clips.contains_key(Kind::Ranger.clips().idle));
            assert!(
                worn.model
                    .primitives
                    .iter()
                    .any(|p| p.material.as_deref() == Some("class")),
                "{class:?} has classTrim garments"
            );
        }
        // The Ranger, Rogue and Necromancer outfits carry their own hood.
        let hooded: Vec<_> = mmorpg_core::PlayerClass::VARIANTS
            .iter()
            .copied()
            .filter(|&class| !held_outfit(Outfit::new(class, None)).hood.is_empty())
            .collect();
        assert_eq!(
            hooded,
            [
                mmorpg_core::PlayerClass::Ranger,
                mmorpg_core::PlayerClass::Necromancer,
                mmorpg_core::PlayerClass::Rogue,
            ]
        );
        let drops = drop_plates().expect("the build holds its files");
        for (_, sockets) in ARMOR_SOCKETS {
            for socket in sockets {
                assert!(
                    drops.items.iter().any(|(id, ..)| id == socket),
                    "a drop covers {socket}"
                );
            }
        }
    }

    #[test]
    fn layered_poses_drive_each_region_from_its_own_clip() {
        let model = &asset(Kind::Ranger).model;
        let node = |name: &str| model.node(name).expect(name);
        let (hand, calf, pelvis) = (node("hand_r"), node("calf_l"), node("pelvis"));
        let upper = |node: usize| model.joints[node].upper;
        assert!(upper(hand) && !upper(calf) && !upper(pelvis));
        let swing = Layer::single("Sword_Attack", 0.4);
        let land = Layer::single("Jump_Land", 0.3);
        let layered = model.locals(&[
            Layer {
                mask: Mask::Upper,
                ..swing
            },
            Layer {
                mask: Mask::Lower,
                ..land
            },
        ]);
        let (swing, land) = (model.locals(&[swing]), model.locals(&[land]));
        let close = |a: Rest, b: Rest| {
            a.r.iter().zip(&b.r).all(|(x, y)| (x - y).abs() < 1e-5)
                && a.t.iter().zip(&b.t).all(|(x, y)| (x - y).abs() < 1e-5)
        };
        assert!(close(layered[hand], swing[hand]));
        assert!(close(layered[calf], land[calf]));
        assert!(close(layered[pelvis], land[pelvis]));
        assert_ne!(swing[calf], land[calf]);
        // A grip (asset-tooling #285) owns its hand's fingers over a clip that keys them; the
        // other hand keeps the clip's.
        let (index_r, index_l) = (node("index_02_r"), node("index_02_l"));
        let strafe = Layer::single("Walk_Strafe_Left_Loop", 0.3);
        let grip = Layer {
            mask: Mask::Fingers(mmorpg_presentation::units::imported::Hand::Right),
            ..Layer::single("Grip_Weapon_R", 0.)
        };
        let gripping = model.locals(&[strafe, grip]);
        let (strafe, grip) = (model.locals(&[strafe]), model.locals(&[grip]));
        assert!(close(gripping[index_r], grip[index_r]));
        assert!(!close(gripping[index_r], strafe[index_r]));
        assert!(close(gripping[index_l], strafe[index_l]));
    }

    /// The rotation angle, in radians, of `to` relative to `from`.
    fn angle(from: [f32; 4], to: [f32; 4]) -> f32 {
        let relative = kit::qm(qconj(from), to);
        2. * relative[3].abs().min(1.).acos()
    }

    fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f32>()
            .sqrt()
    }

    /// Where `character`'s joint `name` is in `pose`.
    fn joint_at(character: &Model, pose: &[Layer], name: &str) -> [f32; 3] {
        let at = character.joint(name, pose).expect(name);
        [12, 13, 14].map(|i| at.elements[i])
    }

    #[test]
    fn the_spring_rests_on_the_clip_keyed_pose_weighted_by_blend_and_else_on_bind() {
        let outfit = held_outfit(Outfit::new(mmorpg_core::PlayerClass::Cleric, None));
        let model = &outfit.model;
        let skirt = model
            .node("skirt_f_01")
            .expect("the robe has a skirt chain");
        let chain = model
            .chains()
            .iter()
            .find(|chain| chain.nodes[0] == skirt)
            .expect("the skirt chain is declared");
        let bind = model.rest[skirt].r;
        let keyed = model.locals(&[Layer::single("Mantle_Mid", 0.)])[skirt].r;
        assert!(
            angle(bind, keyed) > 0.05,
            "the mantle keys the panel away from bind"
        );
        let drive = sway::Swing {
            chain: [[0.5, 0.]; sway::CHAIN_DEPTH],
            ..sway::Swing::default()
        };
        let identity = [0., 0., 0., 1.];
        // Each frame with `pose`: the sampled rest target and the swung joint rotation.
        let swung = |pose: &[Layer]| {
            let (at_rest, _) = model.swung(pose, sway::Swing::default(), identity);
            let (with_swing, _) = model.swung(pose, drive, identity);
            (at_rest[skirt].r, with_swing[skirt].r)
        };
        // Half blended into the keyed clip: the rest target sits half way, and the swing
        // reaches the same angle around it as it does around full weight or bind.
        let blended = Layer {
            weight: 0.5,
            ..Layer::single("Mantle_Mid", 0.)
        };
        let (target, turned) = swung(&[blended]);
        let halfway = {
            let hemisphere = bind
                .iter()
                .zip(&keyed)
                .map(|(a, b)| a * b)
                .sum::<f32>()
                .signum();
            let mid: [f32; 4] =
                std::array::from_fn(|i| bind[i] * 0.5 + keyed[i] * hemisphere * 0.5);
            let len = mid.iter().map(|v| v * v).sum::<f32>().sqrt();
            mid.map(|v| v / len)
        };
        assert!(angle(target, halfway) < 1e-3, "{target:?} vs {halfway:?}");
        let swing = 0.5 * chain.limit / chain.nodes.len() as f32;
        assert!(
            (angle(target, turned) - swing).abs() < 1e-3,
            "around the blend"
        );
        // Fully keyed: the target is the keyed pose.
        let (keyed_target, keyed_turned) = swung(&[Layer::single("Mantle_Mid", 0.)]);
        assert!(angle(keyed_target, keyed) < 1e-3);
        assert!((angle(keyed_target, keyed_turned) - swing).abs() < 1e-3);
        // A clip that does not key the chain leaves the bind pose as the target.
        let (idle_target, idle_turned) = swung(&[Layer::single("Idle_Loop", 0.)]);
        assert!(angle(idle_target, bind) < 1e-5);
        assert!((angle(bind, idle_turned) - swing).abs() < 1e-3);
    }

    #[test]
    fn traversal_clips_turn_the_cloth_chains_by_their_secondary_pose() {
        // The Cleric's robe has the skirt and cape chains (asset-tooling #391).
        let outfit = held_outfit(Outfit::new(mmorpg_core::PlayerClass::Cleric, None));
        let model = &outfit.model;
        let Some(skirt) = model.node("skirt_f_01") else {
            panic!("the class outfit has no skirt chain");
        };
        let pose = &ranger_secondary()["Mantle_Mid"];
        let (_, rotations) = pose
            .joints
            .iter()
            .find(|(joint, _)| joint == "skirt_f_01")
            .expect("the mantle turns the front skirt panel");
        let locals = model.locals(&[Layer::single("Mantle_Mid", 0.)]);
        let turned = locals[skirt].r;
        assert!(
            turned
                .iter()
                .zip(&rotations[0])
                .all(|(a, b)| (a - b).abs() < 1e-5),
            "{turned:?}"
        );
        // Other clips leave the chain as authored.
        let idle = model.locals(&[Layer::single("Idle_Loop", 0.)]);
        assert_eq!(idle[skirt], model.rest[skirt]);
    }

    #[test]
    fn a_bow_shot_holds_the_bow_in_hand_and_draws_its_nock() {
        let character = &asset(Kind::Ranger).model;
        let equipment = Equipment::loadout(Loadout::BowAndQuiver);
        let bow = equipment
            .bow
            .as_ref()
            .expect("the bow-and-quiver loadout carries a bow");
        let pose = [Layer::single("Bow_Hold_Loop", 0.5)];
        let shot = BowShot {
            clip: "Bow_Hold_Loop",
            time: 0.5,
        };
        let origin = |shot: Option<BowShot>| {
            let draws = equipment.draws_swung(
                &"archer".into(),
                character,
                three_d_animation::Mat4::IDENTITY,
                &character.frame_pose(&pose, sway::Swing::default()),
                None,
                sway::Swing::default(),
                shot,
                Carry::default(),
            );
            let draw = draws
                .iter()
                .find(|draw| draw.id.starts_with(&format!("archer-item-{}-", bow.index)))
                .expect("the bow draws");
            [12, 13, 14].map(|i| draw.model.elements[i])
        };
        let joint = |name: &str| joint_at(character, &pose, name);
        let (hand, back) = (joint(bow.hand.0), joint("spine_03"));
        let (held, stowed) = (origin(Some(shot)), origin(None));
        assert!(
            distance(held, hand) < distance(held, back),
            "held at the hand"
        );
        assert!(
            distance(stowed, back) < distance(stowed, hand),
            "stowed on the back"
        );
        // The nock follows the hold's draw (about 0.48 m) along the bow's -Z.
        let (rate, table) = &bow_draws()["Bow_Hold_Loop"];
        let draw = draw_meters(table, *rate, 0.5);
        assert!((0.4..0.55).contains(&draw), "{draw}");
        let model = &equipment.items[bow.index].0;
        let nock = bow.nock.expect("the bow has a nock joint");
        let mut local = model.rest.clone();
        let braced = model.posed(&model.globals_of(&local));
        local[nock].t[2] -= draw;
        let drawn = model.posed(&model.globals_of(&local));
        let moved = braced
            .iter()
            .zip(&drawn)
            .filter_map(|(a, b)| Some((a.as_ref()?, b.as_ref()?)))
            .flat_map(|(a, b)| a.vertices().iter().zip(b.vertices()))
            .map(|(a, b)| distance([a.x, a.y, a.z], [b.x, b.y, b.z]))
            .fold(0., f32::max);
        assert!((moved - draw).abs() < 0.01, "the string moves {moved} m");
    }

    #[test]
    fn a_throw_sheathes_the_right_dagger_at_the_hip() {
        let character = &asset(Kind::Ranger).model;
        let equipment = Equipment::loadout(Loadout::TwinDaggers);
        assert_eq!(equipment.items.len(), 2);
        let pose = [Layer::single("Idle_Loop", 0.)];
        let right = |carry: Carry| {
            let draws = equipment.draws_swung(
                &"rogue".into(),
                character,
                three_d_animation::Mat4::IDENTITY,
                &character.frame_pose(&pose, sway::Swing::default()),
                None,
                sway::Swing::default(),
                None,
                carry,
            );
            let draw = draws
                .iter()
                .find(|draw| draw.id.starts_with("rogue-item-0-"))
                .expect("the right dagger draws");
            [12, 13, 14].map(|i| draw.model.elements[i])
        };
        let joint = |name: &str| joint_at(character, &pose, name);
        let sheathed = Carry {
            sheathed: [false, true],
            ..Carry::default()
        };
        let (held, stowed) = (right(Carry::default()), right(sheathed));
        assert!(distance(held, joint("hand_r")) < 0.15, "in hand: {held:?}");
        assert!(
            distance(stowed, joint("pelvis")) < 0.4,
            "at the hip: {stowed:?}"
        );
        // The bundle's flask hangs on the belt, then rides in the hand (#611).
        let flask = |carry: Carry| {
            let draws = equipment.throwable_draws(
                &"rogue".into(),
                character,
                three_d_animation::Mat4::IDENTITY,
                &character.frame_pose(&pose, sway::Swing::default()),
                carry,
                None,
            );
            assert!(!draws.is_empty(), "the flask draws for {carry:?}");
            [12, 13, 14].map(|i| draws[0].model.elements[i])
        };
        let belted = flask(Carry {
            belted: Some(Throwable::Flask),
            ..Carry::default()
        });
        let drawn = flask(Carry {
            sheathed: [false, true],
            throwable: Some(Throwable::Flask),
            ..Carry::default()
        });
        assert!(
            distance(belted, joint("pelvis")) < 0.4,
            "on the belt: {belted:?}"
        );
        assert!(
            distance(drawn, joint("hand_r")) < 0.15,
            "in hand: {drawn:?}"
        );
        assert!(
            equipment
                .throwable_draws(
                    &"rogue".into(),
                    character,
                    three_d_animation::Mat4::IDENTITY,
                    &character.frame_pose(&pose, sway::Swing::default()),
                    Carry::default(),
                    None
                )
                .is_empty()
        );
    }

    #[test]
    fn a_reload_hands_the_crossbow_off_where_it_was_and_lays_the_bolt_in_the_groove() {
        let character = &asset(Kind::Ranger).model;
        let equipment = Equipment::loadout(Loadout::Crossbow);
        let crossbow = equipment.crossbow.as_ref().expect("a carried crossbow");
        assert_eq!(crossbow.bolt, Some(1));
        let reload = ranger_motions()
            .get("Crossbow_Reload")
            .and_then(|motion| motion.crossbow)
            .expect("the reload's crossbow marks");
        let [start, _] = reload.left_hand.expect("leftHandSeconds");
        let reloaded = reload.reloaded.expect("reloadedSeconds");
        let at = |time: f64| [Layer::single("Crossbow_Reload", time as f32)];
        let position = |m: &M4| [m[12], m[13], m[14]];
        let hand = |name: &str, time: f64| character.joint(name, &at(time)).expect(name).elements;
        let offset = equipment.hand_off(crossbow, character).expect("a hand-off");
        let (_, joint, socket) = &equipment.items[crossbow.index];
        // At the hand-off the crossbow stays where the right hand held it.
        let right = mul(&hand(joint, start), &socket.elements);
        let left = mul(&hand(CROSSBOW_LEFT_JOINT, start), &offset);
        assert!(distance(position(&right), position(&left)) < 1e-3);
        // Where the right hand lays the bolt at `reloadedSeconds` is the groove, in the
        // crossbow's grip frame.
        let carried = mul(&hand(CROSSBOW_LEFT_JOINT, reloaded), &offset);
        let (_, bolt_joint, bolt_socket) = &equipment.items[1];
        let laid = mul(&hand(bolt_joint, reloaded), &bolt_socket.elements);
        let mut inverse = three_d_animation::Mat4::IDENTITY;
        inverse.elements = carried;
        let measured = mul(&inverse.inverse().expect("invertible").elements, &laid);
        let (groove, _) = BOLT_GROOVE;
        assert!(
            distance(position(&measured), groove) < 0.02,
            "the bolt is laid at {:?} in the crossbow's frame",
            position(&measured)
        );
    }

    #[test]
    fn ambient_animals_skin_their_idle_and_walk_at_the_contract_size() {
        // Heights from kits/greyhaven-ambient-animals.md (#419).
        for (key, height) in [
            ("greyhaven.ambient.cat", 0.45),
            ("greyhaven.ambient.dog", 0.65),
            ("greyhaven.ambient.rodent", 0.17),
        ] {
            let cat = (key == mmorpg_game_server::shared_assets::CAT).then(|| {
                let catalogue = mmorpg_game_server::shared_assets::Catalogue::open(
                    &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../web/public/kits/greyhaven.ambient-animals"),
                    0,
                )
                .expect("installed cat");
                let bundle = crate::shared_assets::VerifiedBundle::from_catalogue(&catalogue, 0)
                    .expect("verified cat");
                shared_cat(&bundle).expect("imported cat")
            });
            let (model, clips) = cat.as_ref().or_else(|| ambient_model(key)).expect(key);
            assert!(
                (model.height - height).abs() < 0.03,
                "{key} {}",
                model.height
            );
            assert!(model.floor.abs() < 0.03, "{key} {}", model.floor);
            let walk = clips["Walk"];
            assert!(clips["Idle"] > 0. && walk > 0.);
            let palette = |time| model.palette(&model.globals(&[Layer::single("Walk", time)]));
            assert_ne!(palette(0.), palette(walk * 0.5));
        }
    }

    /// The rolling kits are read live (#507): every module, roof variant and prop the world
    /// places must still exist in the fetched release and load as drawable glTF.
    #[test]
    fn every_placed_kit_entry_loads_from_the_live_bundles() {
        mmorpg_greyhaven::install();
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let mut budget = usize::MAX;
        for part in mmorpg_presentation::outpost_kit::parts(&scenery) {
            assert!(
                !outpost_draws(part.entry, &mut budget).is_empty(),
                "{}",
                part.entry
            );
            // The frame draws it textured (#753), a fort piece with its levels (#1742).
            assert!(
                if mmorpg_presentation::outpost_kit::is_fort(part.entry) {
                    crate::nature::entries().contains(&part.entry)
                } else {
                    crate::nature::kit_entry(part.entry).is_some()
                },
                "{}",
                part.entry
            );
        }
    }

    /// GPU skinning (#595): every figure of a model draws the same bind-pose meshes, frame
    /// after frame; only its palette is its own and follows its pose.
    #[test]
    fn figures_share_bind_meshes_and_pose_by_palette() {
        let model = &asset(Kind::Ranger).model;
        let idle = Kind::Ranger.clips().idle;
        let draws = |unit: usize, time: f32| {
            model.draws(
                &format!("observed-{unit}").into(),
                Frame {
                    p: [0.0; 3],
                    q: [0.0, 0.0, 0.0, 1.0],
                },
                1.8,
                &[Layer::single(idle, time)],
                None,
                &[],
                sway::Swing::default(),
            )
        };
        let (first, other, later) = (draws(0, 0.25), draws(1, 0.25), draws(0, 0.75));
        assert!(!first.is_empty());
        for ((a, b), c) in first.iter().zip(&other).zip(&later) {
            assert_eq!(a.resource_key, b.resource_key);
            assert!(Arc::ptr_eq(&a.mesh, &b.mesh) && Arc::ptr_eq(&a.mesh, &c.mesh));
            let skin = |draw: &SceneDraw| draw.skin.clone().expect("a posed figure is skinned");
            let (a, b, c) = (skin(a), skin(b), skin(c));
            assert_ne!(a.figure, b.figure);
            assert_eq!(a.palette, b.palette, "the same pose");
            assert_ne!(a.palette, c.palette, "a later pose");
            assert_eq!(a.palette.len(), model.slots.len());
        }
        // Items at rest are static meshes, baked once.
        let rest =
            || model.draws_placed(&"rest".into(), three_d_animation::Mat4::IDENTITY, &[], None);
        let (once, again) = (rest(), rest());
        assert!(once.iter().all(|draw| draw.skin.is_none()));
        assert!(
            once.iter()
                .zip(&again)
                .all(|(a, b)| Arc::ptr_eq(&a.mesh, &b.mesh))
        );
    }

    /// Every held item sits in the hand that grips it, through idle, travel and its own strikes
    /// (#804): the gripped fingers close round its handle, its long axis (`+Y` from the grip)
    /// leaves the fist on the thumb side, and a two-handed staff swing's second hand meets the
    /// shaft it grips. The hold is the bundle's socket and grip frame (asset-tooling #285); the
    /// hand and grip choice is the shared presentation's ([`Loadout::hands`]).
    #[test]
    fn held_items_sit_in_their_gripping_hand_through_the_clips() {
        use mmorpg_presentation::units::imported::{Hand, Held, Mask};
        let character = &asset(Kind::Ranger).model;
        let position = |m: &M4| [m[12], m[13], m[14]];
        let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let unit = |a: [f32; 3]| {
            let length = dot(a, a).sqrt();
            [a[0] / length, a[1] / length, a[2] / length]
        };
        // Along the item's long axis, `y` metres from its grip.
        let along =
            |held: &M4, y: f32| position(&mul(held, &trs([0., y, 0.], [0., 0., 0., 1.], [1.; 3])));
        // From `point` to the item's axis between `from` and `to` metres along it.
        let to_axis = |point: [f32; 3], held: &M4, from: f32, to: f32| {
            let (a, b) = (along(held, from), along(held, to));
            let ab = sub(b, a);
            let t = (dot(sub(point, a), ab) / dot(ab, ab)).clamp(0., 1.);
            let off = sub(
                point,
                [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t],
            );
            dot(off, off).sqrt()
        };
        for (loadout, clips) in [
            (
                Loadout::SwordAndShield,
                &[
                    "Sword_Idle",
                    "Jog_Fwd_Loop",
                    "Sword_Regular_A",
                    "Sword_Slash_High_R",
                ][..],
            ),
            (
                Loadout::TwinDaggers,
                &[
                    "Dagger_Idle_Loop",
                    "Jog_Fwd_Loop",
                    "Dagger_Stab_R",
                    "Dagger_Slash_L",
                ],
            ),
            (
                Loadout::BoneStaff,
                &[
                    "Idle_Loop",
                    "Jog_Fwd_Loop",
                    "Staff_Strike_A",
                    "Staff_Strike_B",
                ],
            ),
            (
                Loadout::FlangedMace,
                &["Idle_Loop", "Jog_Fwd_Loop", "Mace_Swing_A", "Mace_Swing_B"],
            ),
        ] {
            let equipment = Equipment::loadout(loadout);
            let hands = loadout.hands();
            for &clip in clips {
                let staff_swing = clip.starts_with("Staff_Strike");
                let duration = character.clips[clip].duration;
                for step in 0..=12u8 {
                    let time = duration * f32::from(step) / 12.;
                    let mut pose = vec![Layer::single(clip, time)];
                    for hand in Hand::BOTH {
                        let held = hands
                            .get(hand)
                            .or_else(|| (staff_swing && hand == Hand::Left).then_some(Held::Staff));
                        if let Some(held) = held {
                            pose.push(Layer {
                                clip: held.grip(hand),
                                time: 0.,
                                weight: 1.,
                                mask: Mask::Fingers(hand),
                            });
                        }
                    }
                    let joint = |name: String| {
                        position(
                            &character
                                .joint(&name, &pose)
                                .expect("a Ranger joint")
                                .elements,
                        )
                    };
                    for (_, joint_name, socket) in &equipment.items {
                        let side = &joint_name[joint_name.len() - 1..];
                        let held = mul(
                            &character.joint(joint_name, &pose).unwrap().elements,
                            &socket.elements,
                        );
                        let at = format!("{loadout:?} {joint_name} in {clip} at {time:.2} s");
                        // The proximal finger joints wrap the handle as a closed fist does, within
                        // 3.5 cm of its axis on average, the staff grip's index reaching further.
                        let offs = ["index", "middle", "ring", "pinky"].map(|finger| {
                            to_axis(joint(format!("{finger}_02_{side}")), &held, -0.12, 0.12)
                        });
                        let mean = offs.iter().sum::<f32>() / 4.;
                        let far = offs.iter().copied().fold(0., f32::max);
                        assert!(
                            mean < 0.035 && far < 0.05,
                            "{at}: fingers {offs:.3?} m off the handle"
                        );
                        // Thumb side: the axis leaves the fist past the thumb, not the pinky.
                        let thumb = unit(sub(
                            joint(format!("thumb_02_{side}")),
                            joint(format!("pinky_01_{side}")),
                        ));
                        let axis = unit(sub(along(&held, 0.1), position(&held)));
                        assert!(
                            dot(axis, thumb) > 0.5,
                            "{at}: the item leaves the fist backwards"
                        );
                        if staff_swing && *joint_name == "hand_r" {
                            let palm = joint("middle_01_l".into());
                            let off = to_axis(palm, &held, -0.8, 1.2);
                            assert!(
                                off < 0.12,
                                "{at}: the second hand is {off:.3} m off the shaft"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// How far worn plates stand off the posed body (#1053), for the fit tests of both figures.
#[cfg(test)]
mod fit {
    use super::*;

    /// The distance from `p` to triangle `abc` (Ericson, Real-Time Collision Detection 5.1.5).
    fn to_triangle(p: [f32; 3], [a, b, c]: [[f32; 3]; 3]) -> f32 {
        let sub = |x: [f32; 3], y: [f32; 3]| [x[0] - y[0], x[1] - y[1], x[2] - y[2]];
        let dot = |x: [f32; 3], y: [f32; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
        let along =
            |o: [f32; 3], d: [f32; 3], k: f32| [o[0] + d[0] * k, o[1] + d[1] * k, o[2] + d[2] * k];
        let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
        let (d1, d2) = (dot(ab, ap), dot(ac, ap));
        let bp = sub(p, b);
        let (d3, d4) = (dot(ab, bp), dot(ac, bp));
        let cp = sub(p, c);
        let (d5, d6) = (dot(ab, cp), dot(ac, cp));
        let (va, vb, vc) = (d3 * d6 - d5 * d4, d5 * d2 - d1 * d6, d1 * d4 - d3 * d2);
        let closest = if d1 <= 0. && d2 <= 0. {
            a
        } else if d3 >= 0. && d4 <= d3 {
            b
        } else if d6 >= 0. && d5 <= d6 {
            c
        } else if vc <= 0. && d1 >= 0. && d3 <= 0. {
            along(a, ab, d1 / (d1 - d3))
        } else if vb <= 0. && d2 >= 0. && d6 <= 0. {
            along(a, ac, d2 / (d2 - d6))
        } else if va <= 0. && d4 - d3 >= 0. && d5 - d6 >= 0. {
            along(b, sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)))
        } else {
            let total = va + vb + vc;
            along(along(a, ab, vb / total), ac, vc / total)
        };
        let d = sub(p, closest);
        dot(d, d).sqrt()
    }

    /// Per plate of `plates` on `model` posed in `pose`: its socket and its vertices' closest
    /// and median distance in metres to the body's surface, the `skip` glTF nodes left out.
    pub(super) fn plate_gaps(
        model: &Model,
        plates: &Plates,
        pose: &[Layer],
        skip: &[String],
    ) -> Vec<(String, f32, f32)> {
        let globals = model.globals(pose);
        let mut triangles = Vec::new();
        for (mesh, p) in model.posed(&globals).iter().zip(&model.primitives) {
            let Some(mesh) = mesh else { continue };
            if p.node.as_ref().is_some_and(|node| skip.contains(node)) {
                continue;
            }
            let at = |i: u32| {
                let v = mesh.vertices()[i as usize];
                [v.x, v.y, v.z]
            };
            triangles.extend(
                p.indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|&[a, b, c]| [at(a), at(b), at(c)]),
            );
        }
        plates
            .items
            .iter()
            .filter_map(|(socket, plate, joint, matrix)| {
                let at = mul(&globals[model.node(joint)?], &matrix.elements);
                let vertices: Vec<_> = plate
                    .posed(&plate.globals_of(&plate.rest))
                    .into_iter()
                    .flatten()
                    .flat_map(|mesh| mesh.vertices().to_vec())
                    .collect();
                // A couple of dozen vertices a plate keep the debug build quick.
                let step = (vertices.len() / 24).max(1);
                let mut gaps: Vec<f32> = vertices
                    .iter()
                    .step_by(step)
                    .map(|v| {
                        let p = std::array::from_fn(|r| {
                            at[r] * v.x + at[4 + r] * v.y + at[8 + r] * v.z + at[12 + r]
                        });
                        triangles
                            .iter()
                            .map(|&t| to_triangle(p, t))
                            .fold(f32::MAX, f32::min)
                    })
                    .collect();
                gaps.sort_by(f32::total_cmp);
                Some((socket.clone(), gaps[0], gaps[gaps.len() / 2]))
            })
            .collect()
    }

    /// The Warden's plates sit on the body at their authored clearance (#1053): asset-tooling
    /// fits each plate 0.8–2.2 cm off the clothed body, so a plate drawn on the wrong joint or
    /// frame stands decimetres off. Through rest, idle and walk none clears it by over 3 cm.
    #[test]
    fn the_wardens_plates_sit_on_the_body() {
        let worn = held_outfit(Outfit::new(mmorpg_core::PlayerClass::Warden, None));
        let clips = Kind::Ranger.clips();
        for pose in [
            vec![],
            vec![Layer::single(clips.idle, 0.)],
            vec![Layer::single(clips.walk, 0.4)],
        ] {
            let gaps = plate_gaps(&worn.model, &worn.plates, &pose, &worn.hood);
            assert_eq!(gaps.len(), worn.plates.items.len());
            for (socket, closest, median) in gaps {
                assert!(
                    closest < 0.03,
                    "{socket} clears the body by {closest} m in {pose:?}"
                );
                assert!(
                    median < 0.06,
                    "{socket} stands {median} m off the body in {pose:?}"
                );
            }
        }
    }
}

#[cfg(test)]
mod textured_material_tests {
    use super::*;

    /// A GLB written in one go is the one the `gltf` crate writes.
    #[test]
    fn a_glb_is_written_as_the_gltf_crate_writes_it() {
        let json = br#"{"asset":{"version":"2.0"}}"#;
        let segments = [
            (0, Cow::Borrowed(&[1_u8, 2, 3][..])),
            (4, Cow::Borrowed(&[4_u8, 5, 6, 7, 8][..])),
        ];
        let written = write_glb(json, 12, &segments);
        let expected = gltf::binary::Glb {
            header: gltf::binary::Header {
                magic: *b"glTF",
                version: 2,
                length: 0,
            },
            json: json.as_slice().into(),
            bin: Some(vec![1, 2, 3, 0, 4, 5, 6, 7, 8, 0, 0, 0].into()),
        };
        assert_eq!(written, expected.to_vec().unwrap());
        assert_eq!(written.capacity(), written.len());
    }

    /// The GLB of one masked card with an ORM map, a normal map and an emissive map, its
    /// `TANGENT` left out unless `tangents`.
    fn card(tangents: bool) -> Vec<u8> {
        let mut bin = Vec::new();
        let mut views = Vec::new();
        let mut append = |bytes: &[u8]| {
            views.push(serde_json::json!(
                {"buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()}
            ));
            bin.extend_from_slice(bytes);
            bin.resize(bin.len().next_multiple_of(4), 0);
        };
        let floats = |values: &[f32]| -> Vec<u8> {
            values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect()
        };
        append(&floats(&[0., 0., 0., 1., 0., 0., 0., 1., 0.]));
        append(&floats(&[0., 0., 1., 0., 0., 1., 0., 0., 1.]));
        append(&floats(&[0., 0., 1., 0., 0., 1.]));
        // Not what the UVs give, which is +X: the frame the file's map was baked in.
        append(&floats(&[0., 1., 0., -1.].repeat(3)));
        append(&floats(&[0.5; 9]));
        for colour in [[9, 9, 9, 40], [128, 128, 255, 255], [1, 2, 3, 255], [7; 4]] {
            let mut png = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(1, 1, image::Rgba(colour))
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            append(&png.into_inner());
        }
        let mut attributes =
            serde_json::json!({"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "COLOR_0": 4});
        if tangents {
            attributes["TANGENT"] = 3.into();
        }
        let accessor = |view: usize, kind: &str| {
            serde_json::json!({"bufferView": view, "componentType": 5126, "count": 3, "type": kind,
                "min": [0., 0., 0.], "max": [1., 1., 0.]})
        };
        let image =
            |index: usize| serde_json::json!({"bufferView": 5 + index, "mimeType": "image/png"});
        let mut json = serde_json::to_vec(&serde_json::json!({
            "asset": {"version": "2.0"},
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": attributes, "material": 0}]}],
            "materials": [{
                "alphaMode": "MASK",
                "alphaCutoff": 0.3,
                "emissiveFactor": [1., 1., 1.],
                "emissiveTexture": {"index": 3},
                "normalTexture": {"index": 1},
                "occlusionTexture": {"index": 2},
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.5, 1., 1., 0.5],
                    "baseColorTexture": {"index": 0},
                    "metallicRoughnessTexture": {"index": 2},
                },
            }],
            "textures": (0..4).map(|index| serde_json::json!({"source": index})).collect::<Vec<_>>(),
            "images": (0..4).map(image).collect::<Vec<_>>(),
            "accessors": [accessor(0, "VEC3"), accessor(1, "VEC3"), accessor(2, "VEC2"),
                accessor(3, "VEC4"), accessor(4, "VEC3")],
            "bufferViews": views,
            "buffers": [{"byteLength": bin.len()}],
        }))
        .unwrap();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut glb = b"glTF".to_vec();
        for word in [2, 28 + json.len() + bin.len(), json.len()] {
            glb.extend(u32::try_from(word).unwrap().to_le_bytes());
        }
        glb.extend(b"JSON");
        glb.extend(json);
        glb.extend(u32::try_from(bin.len()).unwrap().to_le_bytes());
        glb.extend(b"BIN\0");
        glb.extend(bin);
        glb
    }

    /// A creature's draw carries its glTF material whole (#1962): every map, the cutoff of a
    /// masked card, the file's vertex colour and the tangents its normal map was baked in.
    #[test]
    fn a_textured_draw_keeps_the_files_material_and_tangents() {
        let model = Model::parse_textured(&card(true), "").unwrap();
        let draws =
            model.draws_placed(&"card".into(), three_d_animation::Mat4::IDENTITY, &[], None);
        let texture = draws[0].material.texture.as_ref().unwrap();
        assert!(texture.maps().iter().all(Option::is_some));
        let orm = texture.metallic_roughness.as_ref().unwrap();
        assert_eq!(
            orm.id,
            texture.occlusion.as_ref().unwrap().id,
            "a packed map uploads once"
        );
        let format = |map: &Option<MaterialMap>| map.as_ref().unwrap().data.format;
        assert_eq!(
            format(&texture.emissive),
            render_engine::wgpu::TextureFormat::Rgba8UnormSrgb
        );
        assert_eq!(
            format(&texture.occlusion),
            render_engine::wgpu::TextureFormat::Rgba8Unorm
        );
        assert_eq!([texture.roughness, texture.metallic], [1.; 2]);
        // 0.3 on the texel times the factor's alpha of 0.5.
        assert_eq!(texture.alpha_cutoff, Some(0.6));
        let attributes = draws[0].mesh.attributes();
        let colour = attributes.colors.as_ref().unwrap()[0];
        assert!((colour.r - srgb(0.25)).abs() < 1e-5 && (colour.g - srgb(0.5)).abs() < 1e-5);
        let tangent = attributes.tangents.as_ref().unwrap()[0];
        assert_eq!([tangent.x, tangent.y, tangent.w], [0., 1., -1.]);
    }

    #[test]
    fn a_file_without_tangents_gets_them_from_its_uvs() {
        let model = Model::parse_textured(&card(false), "").unwrap();
        assert_eq!(model.primitives[0].tangents[..], [[1., 0., 0., 1.]; 3]);
    }
}

#[cfg(test)]
mod bind_shape_tests {
    use super::*;

    /// A rigid joint transform: a turn about +Y by `radians` and a translation.
    fn joint(radians: f32, at: [f32; 3]) -> M4 {
        let half = radians / 2.;
        trs(at, [0., half.sin(), 0., half.cos()], [1.; 3])
    }

    fn apply(m: &M4, p: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
    }

    /// A second quantized mesh of the same rig (`B = C·Q`) shares the first mesh's slots, and its
    /// folded vertices skin to where its own inverse binds put them (#1421); a mesh bound in
    /// another pose keeps its own slots.
    #[test]
    fn a_quantized_skin_folds_into_the_palette_it_shares() {
        let rig: Vec<(usize, M4)> = (0..4)
            .map(|node| {
                (
                    node,
                    joint(0.3 * node as f32, [0.1, node as f32 * 0.4, -0.2]),
                )
            })
            .collect();
        let mut slots = Vec::new();
        let first = BindShape::of(&slots, &rig);
        assert_eq!(first, BindShape::NONE);
        assert_eq!(first.slots(&mut slots, &rig), [0, 1, 2, 3]);

        let q = [
            0.62, 0., 0., 0., 0., 0.62, 0., 0., 0., 0., 0.62, 0., -0.03, 0.41, 0.07, 1.,
        ];
        let quantized: Vec<(usize, M4)> =
            rig.iter().map(|&(node, c)| (node, mul(&c, &q))).collect();
        let shape = BindShape::of(&slots, &quantized);
        assert!(shape.folded);
        assert_eq!(shape.slots(&mut slots, &quantized), [0, 1, 2, 3]);
        assert_eq!(slots.len(), 4, "no copy of the rig");
        let vertex = [0.3, -0.7, 1.1];
        for ((_, b), (_, c)) in quantized.iter().zip(&slots) {
            let [was, now] = [apply(b, vertex), apply(c, shape.point(vertex))];
            for (was, now) in was.iter().zip(now) {
                assert!((was - now).abs() < 1e-5, "{was} != {now}");
            }
        }

        let other: Vec<(usize, M4)> = rig
            .iter()
            .map(|&(node, c)| (node, mul(&joint(0.2, [0.; 3]), &c)))
            .collect();
        let shape = BindShape::of(&slots, &other);
        assert_eq!(shape, BindShape::NONE);
        assert_eq!(shape.slots(&mut slots, &other), [4, 5, 6, 7]);
    }
}
