//! Same-build transfer of Greyhaven’s immutable base parts and compiled definitions between browser
//! Wasm instances.

use std::collections::BTreeMap;

use super::DefinitionParts;
#[cfg(test)]
use mmorpg_core::ZoneDefinition;
use mmorpg_core::{StaticCollider, StaticMesh};
use strum::VariantArray;

/// Greyhaven's costly [`super::base_parts`] and its two compiled definitions
/// ([`super::base_definition`], [`super::greyhaven_vale_definition`]) as one array, for another
/// instance of this build to [`install`] with (#855), whether straight from the browser's
/// world-build worker or from the page's release-keyed cache of it: the terrain's height count
/// and heights, the collider count and each collider's ID (bits), position and half extents, the
/// dressing piece count and each piece's ID (bits), kind, feet, quarter turns and scale; then the
/// two definitions' meshes once each, as a mesh count and each mesh's ID (bits), position, vertex
/// count, vertices, triangle count and triangles (bits); then each definition (the base, then the
/// Vale) as its collider count and colliders but its meshes' bounds, and its mesh count and
/// indices into those meshes.
#[must_use]
pub fn encode() -> Vec<i32> {
    let (heights, colliders, pieces) = super::base_parts();
    let definitions = [super::base_definition(), super::greyhaven_vale_definition()];
    let mut seed =
        Vec::with_capacity(3 + heights.len() + colliders.len() * 7 + pieces.len() * PIECE_LEN);
    seed.push(count(heights.len()));
    seed.extend_from_slice(heights);
    seed.push(count(colliders.len()));
    for collider in colliders {
        push_collider(&mut seed, collider);
    }
    seed.push(count(pieces.len()));
    for piece in pieces {
        seed.extend([
            piece.id.cast_signed(),
            i32::from(piece.kind as u8),
            piece.at[0],
            piece.at[1],
            i32::from(piece.quarters),
            i32::from(piece.scale_permille),
        ]);
    }
    // The definitions share most of their meshes: each distinct one is carried once.
    let mut meshes: Vec<&StaticMesh> = Vec::new();
    let mut by_id: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    let indices: Vec<Vec<usize>> = definitions
        .iter()
        .map(|definition| {
            definition
                .static_meshes()
                .iter()
                .map(|mesh| {
                    let known = by_id.entry(mesh.id).or_default();
                    known
                        .iter()
                        .copied()
                        .find(|&index| meshes[index] == mesh)
                        .unwrap_or_else(|| {
                            known.push(meshes.len());
                            meshes.push(mesh);
                            meshes.len() - 1
                        })
                })
                .collect()
        })
        .collect();
    seed.push(count(meshes.len()));
    for mesh in &meshes {
        seed.push(mesh.id.cast_signed());
        seed.extend(mesh.position);
        seed.push(count(mesh.vertices.len()));
        seed.extend(mesh.vertices.iter().flatten());
        seed.push(count(mesh.triangles.len()));
        seed.extend(
            mesh.triangles
                .iter()
                .flatten()
                .map(|index| index.cast_signed()),
        );
    }
    for (definition, indices) in definitions.iter().zip(indices) {
        let bounds = |id: u32| {
            definition
                .static_meshes()
                .binary_search_by_key(&id, |mesh| mesh.id)
                .is_ok()
        };
        let colliders: Vec<_> = definition
            .colliders()
            .iter()
            .filter(|collider| !bounds(collider.id))
            .collect();
        seed.push(count(colliders.len()));
        for collider in colliders {
            push_collider(&mut seed, collider);
        }
        seed.push(count(indices.len()));
        seed.extend(indices.into_iter().map(count));
    }
    seed
}

/// The numbers one dressing piece takes in an encoded seed.
const PIECE_LEN: usize = 6;

fn count(len: usize) -> i32 {
    i32::try_from(len).unwrap_or(i32::MAX)
}

fn push_collider(seed: &mut Vec<i32>, collider: &StaticCollider) {
    seed.push(collider.id.cast_signed());
    seed.extend(collider.position.into_iter().chain(collider.half_extents));
}

/// Seeds Greyhaven's base parts and compiled definitions from [`encode`] in the same build, so
/// this instance need not build them; false, changing nothing, when they were built already or
/// the seed is malformed or invalid. The content is then assembled and validated as usual.
pub fn install(seed: &[i32]) -> bool {
    decode(seed).is_some_and(|(heights, colliders, pieces, definitions)| {
        super::seed_base(heights, colliders, pieces, definitions)
    })
}

/// The parts of an encoded seed.
type SeedParts = (
    Vec<i32>,
    Vec<StaticCollider>,
    Vec<super::dressing::Piece>,
    [DefinitionParts; 2],
);

/// Reads an encoded seed front to back.
struct Reader<'a>(&'a [i32]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [i32]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn len(&mut self) -> Option<usize> {
        usize::try_from(*self.take(1)?.first()?).ok()
    }

    /// A count, then that many items of `N` numbers each.
    fn items<const N: usize>(&mut self) -> Option<&'a [[i32; N]]> {
        let len = self.len()?.checked_mul(N)?;
        match self.take(len)?.as_chunks::<N>() {
            (items, []) => Some(items),
            _ => None,
        }
    }

    fn colliders(&mut self) -> Option<Vec<StaticCollider>> {
        Some(
            self.items::<7>()?
                .iter()
                .map(|&[id, x, y, z, half_x, half_y, half_z]| StaticCollider {
                    id: id.cast_unsigned(),
                    position: [x, y, z],
                    half_extents: [half_x, half_y, half_z],
                })
                .collect(),
        )
    }

    fn mesh(&mut self) -> Option<StaticMesh> {
        let &[id, x, y, z] = self.take(4)? else {
            return None;
        };
        let vertices = self.items::<3>()?.to_vec();
        let triangles = self
            .items::<3>()?
            .iter()
            .map(|triangle| triangle.map(i32::cast_unsigned))
            .collect();
        Some(StaticMesh {
            id: id.cast_unsigned(),
            position: [x, y, z],
            vertices,
            triangles,
        })
    }

    fn definition(&mut self, meshes: &[StaticMesh]) -> Option<DefinitionParts> {
        let colliders = self.colliders()?;
        let len = self.len()?;
        let meshes = self
            .take(len)?
            .iter()
            .map(|&index| meshes.get(usize::try_from(index).ok()?).cloned())
            .collect::<Option<_>>()?;
        Some((colliders, meshes))
    }
}

/// The parts of an encoded seed, or `None` when malformed.
fn decode(seed: &[i32]) -> Option<SeedParts> {
    let mut reader = Reader(seed);
    let len = reader.len()?;
    let heights = reader.take(len)?.to_vec();
    let colliders = reader.colliders()?;
    let pieces = reader
        .items::<PIECE_LEN>()?
        .iter()
        .map(|&[id, kind, x, z, quarters, scale]| {
            Some(super::dressing::Piece {
                id: id.cast_unsigned(),
                kind: *super::dressing::Kind::VARIANTS.get(usize::try_from(kind).ok()?)?,
                at: [x, z],
                quarters: u8::try_from(quarters).ok()?,
                scale_permille: u16::try_from(scale).ok()?,
            })
        })
        .collect::<Option<_>>()?;
    let len = reader.len()?;
    let meshes = (0..len)
        .map(|_| reader.mesh())
        .collect::<Option<Vec<_>>>()?;
    let definitions = [reader.definition(&meshes)?, reader.definition(&meshes)?];
    reader
        .0
        .is_empty()
        .then_some((heights, colliders, pieces, definitions))
}

/// A definition's parts as [`encode`] carries them, for the tests.
#[cfg(test)]
fn parts(definition: &ZoneDefinition) -> DefinitionParts {
    let meshes = definition.static_meshes().to_vec();
    let colliders = definition
        .colliders()
        .iter()
        .filter(|collider| !meshes.iter().any(|mesh| mesh.id == collider.id))
        .cloned()
        .collect();
    (colliders, meshes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_content_seed_carries_the_built_base_parts_and_definitions() {
        let seed = encode();
        let (heights, colliders, pieces) = crate::greyhaven_vale::base_parts();
        let definitions = [
            crate::greyhaven_vale::base_definition(),
            crate::greyhaven_vale::greyhaven_vale_definition(),
        ];
        assert!(!pieces.is_empty());
        assert_eq!(
            decode(&seed),
            Some((
                heights.to_vec(),
                colliders.to_vec(),
                pieces.to_vec(),
                definitions.each_ref().map(parts)
            ))
        );
        // Built already, so a seed changes nothing; a malformed one is refused.
        assert!(!install(&seed));
        assert_eq!(decode(&seed[..seed.len() - 1]), None);
        assert_eq!(decode(&[seed.as_slice(), &[0]].concat()), None);
    }

    #[test]
    fn a_definition_assembles_again_from_its_seeded_parts() {
        let terrain = crate::greyhaven_vale::base_definition()
            .terrain()
            .cloned()
            .expect("Greyhaven has terrain");
        for definition in [
            crate::greyhaven_vale::base_definition(),
            crate::greyhaven_vale::greyhaven_vale_definition(),
        ] {
            let (colliders, meshes) = parts(&definition);
            let assembled = ZoneDefinition::with_spawn_grid(
                definition.gravity(),
                definition.spawn_grid(),
                colliders,
            )
            .and_then(|assembled| assembled.with_static_meshes(meshes))
            .and_then(|assembled| assembled.with_terrain(terrain.clone()));
            assert_eq!(assembled, Ok(definition));
        }
    }
}
