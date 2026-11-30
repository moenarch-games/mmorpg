//! Players dressed from the garment library in the native client (#1332, #1338 e): the man's
//! generic body in underwear wearing the shared wardrobe's merge
//! (`mmorpg_presentation::units::garments`), as the browser draws him. The garment scenes are
//! decoded into the shared [`SourceScene`]s once; each resolved appearance is merged once (the
//! [`AppearanceCache`]) into a [`Model`] that keeps the body's skeleton, clips and sockets, the
//! body regions the garments cover dropped and one primitive per material family and texture
//! layer added. render-engine samples one 2D texture per draw, so the native merge groups by
//! family and layer ([`Grouping::FamilyLayer`]); the browser draws a family's layers in one
//! draw from its texture array. Without the body or the kit, players keep the Ranger figure.

use super::{
    Color3, DrawTexture, Kind, M4, Model, NormalTexture, Primitive, bundle_glb,
    linear_texture_data, next_texture_id, ranger_clips, ranger_secondary, srgb, texture_data,
};
use mmorpg_core::{ItemId, PlayerClass};
use mmorpg_presentation::units::garments::{
    self, AppearanceCache, Grouping, Library, SourcePrimitive, SourceScene, SourceTarget,
};
use mmorpg_presentation::units::imported::{Figure, Hat};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

/// The man's body entry and its files, embedded by `build.rs`; `BODY` is empty without it.
mod body_bundle {
    include!(concat!(env!("OUT_DIR"), "/body_bundle.rs"));
}

/// The garment library's entries and resources, embedded when fetched; empty otherwise.
mod clothing_bundle {
    include!(concat!(env!("OUT_DIR"), "/clothing_bundle.rs"));
}

/// The garment library's `humanoid-clothing-descriptor`; empty when it was not fetched.
mod clothing_descriptor {
    include!(concat!(env!("OUT_DIR"), "/clothing_descriptor.rs"));
}

/// The garment library, None when it or the body was not fetched before the build.
fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let text = clothing_descriptor::DESCRIPTOR;
            (!text.is_empty() && !body_bundle::BODY.is_empty()).then(|| {
                Library::parse(text).expect("the embedded garment library descriptor is valid")
            })
        })
        .as_ref()
}

/// The man's body with the Ranger's shared clips, cloth chains and sockets, imported once.
fn body() -> &'static Model {
    static BODY: OnceLock<Model> = OnceLock::new();
    BODY.get_or_init(|| {
        let mut body = Model::parse_with_clips(
            &bundle_glb(body_bundle::BODY, body_bundle::files()),
            Kind::Ranger.clips().idle,
            Some(ranger_clips()),
            false,
        )
        .expect("the embedded body is valid glTF")
        .with_secondary(ranger_secondary());
        // The eyebrows' material is the tintable (near-white) hair texture: they follow the
        // starter hair's brown, as the native hair does and the browser tints both.
        let appearance: serde_json::Value =
            serde_json::from_str(body_bundle::APPEARANCE).unwrap_or_default();
        let brows = &appearance["eyebrows"];
        let brown = appearance["tints"]
            .as_array()
            .and_then(|tints| tints.iter().find(|tint| tint["id"] == "tint.brown"))
            .and_then(|tint| tint["baseColorFactor"].as_array())
            .map(|c| std::array::from_fn(|i| c[i].as_f64().unwrap_or(1.) as f32));
        if brows["followsHairTint"] == true
            && let Some(brown) = brown
        {
            let nodes = super::strings(&brows["nodes"]);
            body.tint_nodes(
                Some(&nodes),
                &super::strings(&brows["tintMaterials"]),
                brown,
            );
        }
        body
    })
}

/// The embedded glTF of the kit entry `key/variant` as one GLB.
fn kit_glb(key: &str, variant: &str) -> Option<Vec<u8>> {
    let id = if variant == "default" {
        key.to_owned()
    } else {
        format!("{key}/{variant}")
    };
    let path = clothing_bundle::ENTRIES
        .iter()
        .find(|(entry, _)| *entry == id)
        .map(|(_, path)| *path)?;
    Some(bundle_glb(path, clothing_bundle::files()))
}

/// A decoded garment scene and its skin: joint names and inverse bind matrices in order.
struct Garment {
    scene: SourceScene,
    joints: Vec<String>,
    inverses: Vec<M4>,
}

/// Decodes the garment scene `key/variant` into the shared merge's source primitives.
fn decode(key: &str, variant: &str) -> Option<Garment> {
    let bytes = kit_glb(key, variant)?;
    let (document, buffers, _) = gltf::import_slice(&bytes).ok()?;
    let mut garment = Garment {
        scene: SourceScene::default(),
        joints: Vec::new(),
        inverses: Vec::new(),
    };
    for node in document.nodes() {
        let (Some(mesh), Some(skin)) = (node.mesh(), node.skin()) else {
            continue;
        };
        let joint_names: Vec<String> = skin
            .joints()
            .map(|joint| joint.name().unwrap_or_default().to_owned())
            .collect();
        if garment.joints.is_empty() {
            let reader = skin.reader(|b| Some(&buffers[b.index()]));
            garment.inverses = reader.read_inverse_bind_matrices().map_or_else(
                || vec![super::IDENTITY; joint_names.len()],
                |m| {
                    m.map(|c| std::array::from_fn(|i| c[i / 4][i % 4]))
                        .collect()
                },
            );
            garment.joints.clone_from(&joint_names);
        }
        let names: Vec<String> = mesh
            .extras()
            .as_ref()
            .and_then(|extras| serde_json::from_str::<serde_json::Value>(extras.get()).ok())
            .map(|extras| super::strings(&extras["targetNames"]))
            .unwrap_or_default();
        for primitive in mesh.primitives() {
            let reader = primitive.reader(|b| Some(&buffers[b.index()]));
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let positions: Vec<[f32; 3]> = positions.collect();
            garment.scene.primitives.push(SourcePrimitive {
                node: node.name().unwrap_or_default().to_owned(),
                material: primitive.material().name().unwrap_or_default().to_owned(),
                normals: reader
                    .read_normals()
                    .map_or_else(Vec::new, Iterator::collect),
                uvs: reader
                    .read_tex_coords(0)
                    .map_or_else(Vec::new, |uvs| uvs.into_f32().collect()),
                colors: Vec::new(),
                joints: reader
                    .read_joints(0)
                    .map_or_else(Vec::new, |joints| joints.into_u16().collect()),
                weights: reader
                    .read_weights(0)
                    .map_or_else(Vec::new, |weights| weights.into_f32().collect()),
                indices: reader.read_indices().map_or_else(
                    || (0..u32::try_from(positions.len()).unwrap_or(0)).collect(),
                    |indices| indices.into_u32().collect(),
                ),
                targets: reader
                    .read_morph_targets()
                    .zip(&names)
                    .map(|((positions, normals, _), name)| SourceTarget {
                        name: name.clone(),
                        positions: positions.map_or_else(Vec::new, Iterator::collect),
                        normals: normals.map_or_else(Vec::new, Iterator::collect),
                    })
                    .collect(),
                joint_names: joint_names.clone(),
                positions,
            });
        }
    }
    Some(garment)
}

/// The decoded garment scene `key/variant`, once per process.
fn garment(key: &str, variant: &str) -> Option<&'static Garment> {
    static SCENES: OnceLock<Mutex<HashMap<String, Option<&'static Garment>>>> = OnceLock::new();
    *SCENES
        .get_or_init(Mutex::default)
        .lock()
        .expect("the garment scenes are not poisoned")
        .entry(format!("{key}/{variant}"))
        .or_insert_with(|| decode(key, variant).map(|garment| &*Box::leak(Box::new(garment))))
}

/// A family's texture layers as draw textures, in array order; None where a layer is missing.
type Layers = &'static [Option<DrawTexture>];

/// Family `family`'s texture layers, once per process.
fn layers(library: &Library, family: &str) -> Layers {
    static FAMILIES: OnceLock<Mutex<HashMap<String, Layers>>> = OnceLock::new();
    FAMILIES
        .get_or_init(Mutex::default)
        .lock()
        .expect("the garment textures are not poisoned")
        .entry(family.to_owned())
        .or_insert_with(|| {
            let Some(found) = library.family(family) else {
                return &[];
            };
            let decoded = kit_glb(&found.entry, &found.variant)
                .and_then(|bytes| gltf::import_slice(&bytes).ok());
            let textures: Vec<Option<DrawTexture>> = found
                .textures
                .iter()
                .map(|id| {
                    let (document, _, images) = decoded.as_ref()?;
                    let material = document.materials().find(|m| m.name() == Some(id))?;
                    let info = material.pbr_metallic_roughness().base_color_texture()?;
                    let image = &images[info.texture().source().index()];
                    // The layer's normal map, drawn in the merge's tangent frame.
                    let normal = material.normal_texture().and_then(|normal| {
                        let image = &images[normal.texture().source().index()];
                        Some(NormalTexture {
                            id: next_texture_id(),
                            data: Arc::new(linear_texture_data(image)?),
                        })
                    });
                    Some(DrawTexture {
                        id: next_texture_id(),
                        data: Arc::new(texture_data(image)?),
                        roughness: library.texture(family, id).map_or(0.9, |t| t.roughness),
                        metallic: library.texture(family, id).map_or(0., |t| t.metallic),
                        normal,
                    })
                })
                .collect();
            Box::leak(textures.into_boxed_slice())
        })
}

/// A dressed look: its model and whether the garments force the hair off.
#[derive(Clone, Copy)]
pub(in crate::presentation) struct Dressed {
    pub model: &'static Model,
    pub hair_forced_off: bool,
}

/// The cache of merged looks, and its work for the profile.
fn cache() -> &'static Mutex<AppearanceCache<Dressed>> {
    static CACHE: OnceLock<Mutex<AppearanceCache<Dressed>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// The garment cache's work so far (hits, merges), for the profile.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "read by tests and the profile only")
)]
pub(in crate::presentation) fn work() -> garments::CacheWork {
    cache()
        .lock()
        .expect("the garment cache is not poisoned")
        .work()
}

/// A player of class `class` (None: unclassed) with the armour `drops` equipped (the viewer's,
/// head to feet) dressed from the library under the viewer's headwear choice `hat` (None for
/// everyone else): the man's body wearing the merged garments. None when the class or a drop
/// is not in the library or the body or kit is missing.
pub(in crate::presentation) fn dressed(
    class: Option<PlayerClass>,
    drops: [Option<ItemId>; 4],
    hat: Option<Option<Hat>>,
) -> Option<Dressed> {
    // Each ask resolves once: a frame then costs one lookup per player, not a resolve.
    type Ask = (Option<u8>, [Option<u32>; 4], Option<Option<&'static str>>);
    static ASKED: OnceLock<Mutex<HashMap<Ask, Option<Dressed>>>> = OnceLock::new();
    let ask = (
        class.map(PlayerClass::code),
        drops.map(|drop| drop.map(ItemId::get)),
        hat.map(|hat| hat.map(Hat::name)),
    );
    let mut asked = ASKED
        .get_or_init(Mutex::default)
        .lock()
        .expect("the dressed looks are not poisoned");
    *asked.entry(ask).or_insert_with(|| dress(class, drops, hat))
}

/// Resolves and merges (or finds in the cache) the look [`dressed`] asks for.
fn dress(
    class: Option<PlayerClass>,
    drops: [Option<ItemId>; 4],
    hat: Option<Option<Hat>>,
) -> Option<Dressed> {
    let library = library()?;
    let worn = garments::items::player_wardrobe(class, drops.into_iter().flatten(), hat)?;
    let resolved = garments::resolve(library, Figure::Male, &worn, &BTreeMap::new()).ok()?;
    let mut cache = cache().lock().expect("the garment cache is not poisoned");
    let dressed = cache
        .get_or_merge(resolved.key(), || {
            let first = resolved
                .garments
                .first()
                .and_then(|worn| garment(&worn.entry, &worn.variant))
                .ok_or(())?;
            let merged = garments::merge(
                &resolved,
                &first.joints,
                |entry, variant| garment(entry, variant).map(|garment| &garment.scene),
                None,
                Grouping::FamilyLayer,
            )
            .map_err(|error| eprintln!("The garment library could not dress a player: {error}"))?;
            let mut model = body().clone();
            model.primitives.retain(|primitive| {
                primitive
                    .node
                    .as_ref()
                    .is_none_or(|node| !resolved.hidden.contains(node))
            });
            // The garments' joints in the body's palette: the body's joint by name, the
            // garments' own inverse bind matrix (their positions are not the body's quantized ones).
            let slots: Vec<u16> = first
                .joints
                .iter()
                .zip(&first.inverses)
                .map(|(name, inverse)| {
                    let node = model
                        .names
                        .iter()
                        .position(|candidate| candidate.as_deref() == Some(name.as_str()))
                        .unwrap_or(0);
                    let index = model
                        .slots
                        .iter()
                        .position(|slot| slot.0 == node && slot.1 == *inverse)
                        .unwrap_or_else(|| {
                            model.slots.push((node, *inverse));
                            model.slots.len() - 1
                        });
                    u16::try_from(index).unwrap_or(0)
                })
                .collect();
            for part in merged.parts {
                let family = part.family.clone().unwrap_or_default();
                let texture = part.layer.and_then(|layer| {
                    layers(library, &family)
                        .get(layer as usize)
                        .cloned()
                        .flatten()
                });
                model.primitives.push(Primitive {
                    node: Some(format!("garments:{family}")),
                    material: Some(family),
                    factor: [1.; 3],
                    double_sided: false,
                    opacity: 1.,
                    emissive: [0.; 3],
                    colors: part
                        .colors
                        .iter()
                        .map(|c| Color3::new(srgb(c[0]), srgb(c[1]), srgb(c[2])))
                        .collect(),
                    influences: part
                        .joints
                        .iter()
                        .zip(&part.weights)
                        .map(|(joints, weights)| {
                            std::array::from_fn(|i| {
                                (
                                    slots[usize::from(joints[i]).min(slots.len() - 1)],
                                    weights[i],
                                )
                            })
                        })
                        .collect(),
                    uvs: part.uvs.into(),
                    tangents: part.tangents.into(),
                    targets: Arc::from([]),
                    texture,
                    positions: part.positions,
                    normals: part.normals,
                    indices: part.indices,
                });
            }
            model.changed();
            Ok::<_, ()>(Dressed {
                model: Box::leak(Box::new(model)),
                hair_forced_off: resolved.forces_off("hair"),
            })
        })
        .ok()?;
    Some(*dressed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_DROPS: [Option<ItemId>; 4] = [None; 4];

    /// The Ranger on the man's body: the garments' families drawn as a few primitives instead
    /// of the covered regions, merged once per look and shared after.
    #[test]
    fn a_ranger_wears_the_library_on_the_body_merged_once_per_look() {
        if library().is_none() {
            // CI fetches the kit; a developer without it may skip, never silently (#1158).
            assert_eq!(
                std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                Ok("1"),
                "the humanoid body or garment library is not fetched: run scripts/fetch-bundles.sh"
            );
            eprintln!("SKIPPED: the garment library is not fetched");
            return;
        }
        // Advisory only (no timing gates correctness): a look's first merge, its scenes and
        // textures decoded already, is the cost of an equipment change.
        let _ = dressed(Some(PlayerClass::Ranger), NO_DROPS, Some(Some(Hat::Cap)));
        let started = std::time::Instant::now();
        let hooded =
            dressed(Some(PlayerClass::Ranger), NO_DROPS, None).expect("the Ranger is dressed");
        eprintln!(
            "garment re-merge: {:.2} ms",
            started.elapsed().as_secs_f64() * 1e3
        );
        let again =
            dressed(None, NO_DROPS, Some(Some(Hat::Hood))).expect("the unclassed look is dressed");
        assert!(
            std::ptr::eq(hooded.model, again.model),
            "one look, one merge"
        );
        assert!(hooded.hair_forced_off);
        let bare = dressed(Some(PlayerClass::Ranger), NO_DROPS, Some(None)).expect("bare-headed");
        assert!(!bare.hair_forced_off);
        // Three looks (capped, hooded, bare-headed), each merged at most once whatever asked first.
        assert!(work().merges <= 3);
        let garments: Vec<_> = hooded
            .model
            .primitives
            .iter()
            .filter(|p| {
                p.node
                    .as_deref()
                    .is_some_and(|n| n.starts_with("garments:"))
            })
            .collect();
        // Wool, leather and iron: one draw per family with one texture layer each.
        assert_eq!(garments.len(), 3);
        assert!(garments.iter().all(|p| p.texture.is_some()));
        // The metal family draws as metal, cloth and leather as dielectrics.
        let metallic = |family: &str| {
            garments
                .iter()
                .find(|p| p.material.as_deref() == Some(family))
                .and_then(|p| p.texture.as_ref())
                .map(|t| t.metallic)
        };
        assert_eq!((metallic("cloth"), metallic("metal")), (Some(0.), Some(1.)));
        // The eyebrows follow the starter hair's brown, not the white of the tintable texture.
        let brows: Vec<_> = hooded
            .model
            .primitives
            .iter()
            .filter(|p| p.node.as_deref() == Some("Eyebrows"))
            .flat_map(|p| &p.colors)
            .collect();
        assert!(!brows.is_empty(), "the body draws its eyebrows");
        let shade = brows.iter().map(|c| c.r + c.g + c.b).sum::<f32>() / (3. * brows.len() as f32);
        assert!(shade < 0.5, "the eyebrows are tinted (mean {shade})");
        // Each layer's normal map, drawn in the merge's tangent frame.
        assert!(garments.iter().all(|p| {
            p.texture.as_ref().is_some_and(|t| t.normal.is_some())
                && p.tangents.len() == p.positions.len()
        }));
        let bind = hooded.model.binds()[hooded.model.primitives.len() - 1]
            .as_ref()
            .expect("the last garment part uploads");
        assert!(bind.mesh.attributes().tangents.is_some());
        assert!(
            hooded
                .model
                .primitives
                .iter()
                .all(|p| p.node.as_deref() != Some("body.torso")),
            "the tunic covers the torso"
        );
    }

    /// Every class, on both bodies, under every headwear choice and with every armour drop, is
    /// in the library; the man merges each class's outfit into at most three garment draws per
    /// material family's layers.
    #[test]
    fn every_class_and_drop_is_dressed_from_the_library() {
        let Some(library) = library() else {
            assert_eq!(
                std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                Ok("1"),
                "the humanoid body or garment library is not fetched: run scripts/fetch-bundles.sh"
            );
            eprintln!("SKIPPED: the garment library is not fetched");
            return;
        };
        let classes =
            std::iter::once(None).chain((0..=u8::MAX).map_while(PlayerClass::from_code).map(Some));
        let drops: Vec<ItemId> = garments::items::DROP_GARMENTS
            .iter()
            .map(|drop| drop.item)
            .collect();
        for class in classes {
            for figure in [Figure::Male, Figure::Female] {
                for hat in [
                    None,
                    Some(None),
                    Some(Some(Hat::Hood)),
                    Some(Some(Hat::Cap)),
                ] {
                    for drop in std::iter::once(None).chain(drops.iter().copied().map(Some)) {
                        let worn = garments::items::player_wardrobe(class, drop, hat)
                            .expect("every drop has a library look");
                        if let Err(error) =
                            garments::resolve(library, figure, &worn, &BTreeMap::new())
                        {
                            panic!("{class:?} {figure:?} {hat:?} {drop:?}: {error}");
                        }
                    }
                }
            }
            let dressed = dressed(class, NO_DROPS, None)
                .unwrap_or_else(|| panic!("the man dresses as {class:?}"));
            let garments = dressed
                .model
                .primitives
                .iter()
                .filter(|p| {
                    p.node
                        .as_deref()
                        .is_some_and(|n| n.starts_with("garments:"))
                })
                .count();
            assert!(garments > 0, "{class:?} wears garments");
        }
        let plate = [None, Some(ItemId::new(16)), None, Some(ItemId::new(18))];
        assert!(dressed(Some(PlayerClass::Ranger), plate, None).is_some());
    }
}
