//! Characters dressed from asset-tooling's humanoid garment library (#1338 step e, #1332): one
//! rig, the generic male and female bodies in underwear (`humanoid-body-*`), shared clips, and
//! garments as three independent axes, a mesh, a texture per material zone and a palette colour.
//!
//! The one runtime path both clients use:
//! 1. [`resolve`]: body, morph weights and worn items → garment meshes, a texture layer and
//!    colour per zone, and the body regions and parts to hide;
//! 2. [`merge`]: the garments (and optionally the visible skin) → one skinned mesh per material
//!    family, morphs baked once;
//! 3. [`AppearanceCache`]: merges by [`AppearanceKey`], so identical outfits share one.
//!
//! The clients only decode the scenes into [`SourceScene`]s and upload and draw the result.
//! Presentation only, never read by gameplay.

pub mod approved;
mod cache;
pub mod items;
mod library;
mod merge;
mod resolve;

pub use cache::*;
pub use items::{GarmentItem, Worn, ZoneLook};
pub use library::*;
pub use merge::*;
pub use resolve::*;

/// Why an appearance could not be dressed from the library.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GarmentError {
    /// The descriptor is not a garment library this reader understands.
    Descriptor(String),
    /// An item names something the library or a decoded scene lacks.
    Missing(String),
    /// Source geometry the merge cannot bind.
    Geometry(String),
    /// Bytes that are not the approved revision's, refused before use (#1436).
    Unapproved(String),
}

impl std::fmt::Display for GarmentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Descriptor(why) => write!(f, "garment library descriptor: {why}"),
            Self::Missing(what) => write!(f, "the garment library has no {what}"),
            Self::Geometry(why) => write!(f, "garment geometry: {why}"),
            Self::Unapproved(why) => write!(f, "refused unapproved figure bytes: {why}"),
        }
    }
}

impl std::error::Error for GarmentError {}

/// The male body's barefoot stature in metres (asset-tooling `HUMANOID_BODY_MALE_STATURE`):
/// every humanoid figure is drawn at one scale, the collision height over it, so the woman stays
/// her `stature.ofMale` of him (#1332).
pub const MALE_STATURE_METRES: f64 = 1.8196;

/// The model scale that draws a humanoid figure for a collision `height`: one factor for every
/// figure (#1332). Each client used to fit each figure's own rest bounds to the height, which drew
/// the woman as tall as the man, her head and held items about 10 % larger.
#[must_use]
pub fn figure_scale(height: f64) -> f64 {
    height / MALE_STATURE_METRES
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::imported::{Figure, Hat};
    use std::collections::BTreeMap;

    /// A two-mesh library in the descriptor's shape.
    fn library() -> Library {
        Library::parse(
            r#"{
              "schema": "humanoid-garment-library-v1",
              "regions": ["body.torso", "body.feet"],
              "families": [
                {"id": "cloth", "entry": "humanoid-clothing.textures.cloth", "textures": ["wool", "linen"], "tint": 1},
                {"id": "leather", "entry": "humanoid-clothing.textures.leather", "textures": ["leather"], "tint": 2},
                {"id": "metal", "entry": "humanoid-clothing.textures.metal", "textures": ["iron"], "tint": 3}
              ],
              "textures": [
                {"id": "wool", "family": "cloth", "index": 0, "metresPerTile": 0.5, "meanShade": 0.9},
                {"id": "linen", "family": "cloth", "index": 1, "metresPerTile": 0.25},
                {"id": "leather", "family": "leather", "index": 0, "metresPerTile": 0.5},
                {"id": "iron", "family": "metal", "index": 0, "metresPerTile": 0.5}
              ],
              "palette": [{"id": "forest", "rgb": [0.1, 0.2, 0.05]}, {"id": "saddle", "rgb": [0.3, 0.1, 0.05]},
                          {"id": "iron", "rgb": [0.5, 0.5, 0.5]}, {"id": "woad", "rgb": [0.05, 0.1, 0.3]}],
              "meshes": [
                {"id": "ranger.tunic", "entry": "humanoid-clothing.ranger.tunic", "slot": "chest", "forcesOff": [],
                 "zones": [{"id": "cloth", "family": "cloth", "material": "cloth"},
                           {"id": "leather", "family": "leather", "material": "leather"},
                           {"id": "metal", "family": "metal", "material": "metal"}],
                 "variants": [{"figure": "humanoid.body.male", "variant": "male", "hides": ["body.torso"]},
                              {"figure": "humanoid.body.female", "variant": "female", "hides": ["body.torso"]}]},
                {"id": "ranger.hood", "entry": "humanoid-clothing.ranger.hood", "slot": "helm", "forcesOff": ["hair"],
                 "zones": [{"id": "cloth", "family": "cloth", "material": "cloth"}],
                 "variants": [{"figure": "humanoid.body.male", "variant": "male"}]}
              ]
            }"#,
        )
        .expect("a valid descriptor")
    }

    const TUNIC: GarmentItem = items::RANGER_OUTFIT[1];

    /// A one-triangle primitive of `material` skinned to the joint `joint` of a two-joint skin,
    /// with a morph target `build.heavy` moving it up by one.
    fn triangle(node: &str, material: &str, joint: u16) -> SourcePrimitive {
        SourcePrimitive {
            node: node.to_owned(),
            material: material.to_owned(),
            positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            normals: vec![[0., 0., 1.]; 3],
            uvs: vec![[0.5, 0.25]; 3],
            joints: vec![[joint, 0, 0, 0]; 3],
            weights: vec![[1., 0., 0., 0.]; 3],
            indices: vec![0, 1, 2],
            targets: vec![SourceTarget {
                name: "build.heavy".to_owned(),
                positions: vec![[0., 1., 0.]; 3],
                normals: Vec::new(),
            }],
            joint_names: vec!["pelvis".to_owned(), "spine_01".to_owned()],
            ..SourcePrimitive::default()
        }
    }

    fn tunic_scene() -> SourceScene {
        SourceScene {
            primitives: vec![
                triangle("Male_Ranger_Body", "cloth", 1),
                triangle("Male_Ranger_Arms", "cloth", 0),
                triangle("Male_Ranger_Body", "leather", 1),
                triangle("Male_Ranger_Body", "metal", 1),
            ],
        }
    }

    #[test]
    fn the_resolver_names_meshes_layers_colours_and_what_they_hide() {
        let library = library();
        let mut worn = items::wardrobe(&[items::RANGER_HOOD, TUNIC], [], None).unwrap();
        worn[1] = worn[1].clone().with_colour("cloth", "woad");
        let resolved = resolve(&library, Figure::Male, &worn, &BTreeMap::new()).expect("resolves");
        assert_eq!(resolved.garments.len(), 2);
        assert_eq!(resolved.hidden, ["body.torso"]);
        assert!(resolved.forces_off("hair"));
        let cloth = &resolved.garments[1].zones[0];
        assert_eq!(
            (cloth.layer, cloth.tiles_per_metre, cloth.colour),
            (0, 2., [0.05, 0.1, 0.3])
        );
        // The hood has no female fit in this library; a missing palette colour fails closed.
        assert!(resolve(&library, Figure::Female, &worn, &BTreeMap::new()).is_err());
        let undyed = [Worn::new(TUNIC).with_colour("cloth", "madder")];
        assert!(resolve(&library, Figure::Male, &undyed, &BTreeMap::new()).is_err());
    }

    #[test]
    fn one_mesh_per_slot_and_keys_follow_what_is_worn_and_the_shape() {
        let library = library();
        let plain = resolve(
            &library,
            Figure::Male,
            &[Worn::new(TUNIC)],
            &BTreeMap::new(),
        )
        .unwrap();
        let twice = [
            Worn::new(TUNIC).with_colour("cloth", "woad"),
            Worn::new(TUNIC),
        ];
        let replaced = resolve(&library, Figure::Male, &twice, &BTreeMap::new()).unwrap();
        assert_eq!(replaced.garments.len(), 1);
        assert_eq!(plain.key(), replaced.key());
        let dyed = resolve(&library, Figure::Male, &twice[..1], &BTreeMap::new()).unwrap();
        assert_ne!(plain.key(), dyed.key());
        let female = resolve(
            &library,
            Figure::Female,
            &[Worn::new(TUNIC)],
            &BTreeMap::new(),
        )
        .unwrap();
        assert_ne!(plain.key(), female.key());
        let heavy = BTreeMap::from([("build.heavy".to_owned(), 0.5)]);
        let shaped = resolve(&library, Figure::Male, &[Worn::new(TUNIC)], &heavy).unwrap();
        assert_ne!(plain.key(), shaped.key());
        // A jitter below the quantum keeps the key: a slider nudge does not re-merge.
        let nudged = BTreeMap::from([("build.heavy".to_owned(), 0.5 + 1e-4)]);
        let same = resolve(&library, Figure::Male, &[Worn::new(TUNIC)], &nudged).unwrap();
        assert_eq!(shaped.key(), same.key());
    }

    #[test]
    fn the_merge_draws_one_mesh_per_family_with_morphs_tiles_and_rig_joints() {
        let library = library();
        let heavy = BTreeMap::from([("build.heavy".to_owned(), 0.5)]);
        let resolved = resolve(&library, Figure::Male, &[Worn::new(TUNIC)], &heavy).unwrap();
        // The rig orders the joints differently from the garment's skin.
        let rig = ["root", "spine_01", "pelvis"].map(str::to_owned);
        let scene = tunic_scene();
        let merged = merge(
            &resolved,
            &rig,
            |entry, variant| {
                (entry == "humanoid-clothing.ranger.tunic" && variant == "male").then_some(&scene)
            },
            None,
            Grouping::Family,
        )
        .unwrap();
        let families: Vec<_> = merged
            .parts
            .iter()
            .map(|part| part.family.as_deref())
            .collect();
        assert_eq!(families, [Some("cloth"), Some("leather"), Some("metal")]);
        let cloth = &merged.parts[0];
        assert_eq!(cloth.indices, [0, 1, 2, 3, 4, 5]);
        assert_eq!(cloth.positions[2], [0., 1.5, 0.]);
        assert_eq!(cloth.uvs[0], [1., 0.5]);
        assert_eq!(cloth.colors[0], [0.1, 0.2, 0.05]);
        assert_eq!(cloth.tangents.len(), cloth.positions.len());
        assert_eq!((cloth.joints[0][0], cloth.joints[3][0]), (1, 2));
        assert_eq!(
            merged.work,
            MergeWork {
                primitives: 4,
                vertices: 12,
                triangles: 4,
                morph_terms: 12,
                parts: 3
            }
        );
        // A rig without the garment's joints fails closed.
        let bare = ["root".to_owned()];
        assert!(
            merge(
                &resolved,
                &bare,
                |_, _| Some(&scene),
                None,
                Grouping::Family
            )
            .is_err()
        );
    }

    #[test]
    fn the_skin_merges_the_body_regions_no_garment_hides() {
        let library = library();
        let resolved = resolve(
            &library,
            Figure::Male,
            &[Worn::new(TUNIC)],
            &BTreeMap::new(),
        )
        .unwrap();
        let body = SourceScene {
            primitives: vec![
                triangle("SuperHero_Male", "skin", 0),
                triangle("body.torso", "skin", 0),
                triangle("body.feet", "skin", 0),
            ],
        };
        let rig = ["pelvis", "spine_01"].map(str::to_owned);
        let scene = tunic_scene();
        let merged = merge(
            &resolved,
            &rig,
            |_, _| Some(&scene),
            Some(&body),
            Grouping::FamilyLayer,
        )
        .unwrap();
        assert_eq!(merged.parts[0].family, None);
        assert_eq!(merged.parts[0].positions.len(), 6, "the torso is hidden");
        assert_eq!(merged.parts[1].layer, Some(0));
    }

    #[test]
    fn the_cache_merges_an_appearance_once_and_drops_it_when_unworn() {
        let mut cache = AppearanceCache::default();
        let key = AppearanceKey(7);
        let first = cache.get_or_merge(key, || Ok::<_, ()>(1)).unwrap();
        let again = cache.get_or_merge(key, || Err(())).unwrap();
        assert_eq!((*first, *again), (1, 1));
        assert_eq!(
            cache.work(),
            CacheWork {
                hits: 1,
                merges: 1,
                evictions: 0
            }
        );
        cache.sweep();
        assert_eq!(cache.len(), 1);
        drop((first, again));
        cache.sweep();
        assert!(cache.is_empty());
        assert_eq!(cache.work().evictions, 1);
    }

    #[test]
    fn every_figure_draws_at_the_mans_scale() {
        assert!((figure_scale(MALE_STATURE_METRES) - 1.).abs() < 1e-12);
        // The headwear choice the outfit dresses by: the viewer's hood keeps the hood.
        assert_eq!(
            items::wardrobe(&items::RANGER_OUTFIT, [], Some(Some(Hat::Helm)))
                .map(|worn| worn.len()),
            Some(6)
        );
    }
}
