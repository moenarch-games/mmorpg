//! Same-build transfer of Greyhaven’s immutable base parts between browser Wasm instances.

use crate::StaticCollider;

/// Greyhaven's costly [`super::base_parts`] as one array, for
/// another instance of this build to [`install`] with (#855), whether straight from
/// the browser's world-build worker or from the page's release-keyed cache of it: the terrain's
/// height count and heights, the collider count and each collider's ID (bits), position and half
/// extents, then each dressing piece's ID (bits), kind, feet, quarter turns and scale.
#[must_use]
pub fn encode() -> Vec<i32> {
    let (heights, colliders, pieces) = super::base_parts();
    let mut seed =
        Vec::with_capacity(2 + heights.len() + colliders.len() * 7 + pieces.len() * PIECE_LEN);
    seed.push(i32::try_from(heights.len()).unwrap_or(i32::MAX));
    seed.extend_from_slice(heights);
    seed.push(i32::try_from(colliders.len()).unwrap_or(i32::MAX));
    for collider in colliders {
        seed.push(collider.id.cast_signed());
        seed.extend(collider.position.into_iter().chain(collider.half_extents));
    }
    for piece in pieces {
        seed.extend([
            piece.id.cast_signed(),
            i32::from(piece.kind.index()),
            piece.at[0],
            piece.at[1],
            i32::from(piece.quarters),
            i32::from(piece.scale_permille),
        ]);
    }
    seed
}

/// The numbers one dressing piece takes in an encoded seed.
const PIECE_LEN: usize = 6;

/// Seeds Greyhaven's base parts from [`encode`] in the same build, so
/// this instance need not build them; false, changing nothing, when they were built already or
/// the seed is malformed or invalid. The content is then assembled and validated as usual.
pub fn install(seed: &[i32]) -> bool {
    decode(seed)
        .is_some_and(|(heights, colliders, pieces)| super::seed_base(heights, colliders, pieces))
}

/// The parts of an encoded seed.
type SeedParts = (Vec<i32>, Vec<StaticCollider>, Vec<super::dressing::Piece>);

/// The heights, colliders and dressing of an encoded seed, or `None` when malformed.
fn decode(seed: &[i32]) -> Option<SeedParts> {
    let (&count, rest) = seed.split_first()?;
    let (heights, rest) = rest.split_at_checked(usize::try_from(count).ok()?)?;
    let (&count, rest) = rest.split_first()?;
    let (colliders, pieces) =
        rest.split_at_checked(usize::try_from(count).ok()?.checked_mul(7)?)?;
    let (colliders, []) = colliders.as_chunks::<7>() else {
        return None;
    };
    let (pieces, []) = pieces.as_chunks::<PIECE_LEN>() else {
        return None;
    };
    let colliders = colliders
        .iter()
        .map(|&[id, x, y, z, half_x, half_y, half_z]| StaticCollider {
            id: id.cast_unsigned(),
            position: [x, y, z],
            half_extents: [half_x, half_y, half_z],
        })
        .collect();
    let pieces = pieces
        .iter()
        .map(|&[id, kind, x, z, quarters, scale]| {
            Some(super::dressing::Piece {
                id: id.cast_unsigned(),
                kind: *super::dressing::Kind::ALL.get(usize::try_from(kind).ok()?)?,
                at: [x, z],
                quarters: u8::try_from(quarters).ok()?,
                scale_permille: u16::try_from(scale).ok()?,
            })
        })
        .collect::<Option<_>>()?;
    Some((heights.to_vec(), colliders, pieces))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_content_seed_carries_the_built_base_parts() {
        let seed = encode();
        let (heights, colliders, pieces) = crate::greyhaven_vale::base_parts();
        assert!(!pieces.is_empty());
        assert_eq!(
            decode(&seed),
            Some((heights.to_vec(), colliders.to_vec(), pieces.to_vec()))
        );
        // Built already, so a seed changes nothing; a malformed one is refused.
        assert!(!install(&seed));
        assert_eq!(decode(&seed[..seed.len() - 1]), None);
    }
}
