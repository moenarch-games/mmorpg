//! Frozen cosmetic placements lowered by the pinned authoring package.

use crate::{Prop, PropKind};

type Placement = (&'static str, [i32; 3], u16, u16, [i32; 3]);
const SELECTED: &[Placement] = &include!("../assets/outpost-grass/selected.props.rs");

fn prop((_, position, yaw, scale_permille, half_extents): Placement) -> Prop {
    Prop {
        kind: PropKind::GrassTuft,
        position,
        yaw,
        scale_permille,
        collider: None,
        half_extents,
    }
}

/// Saved instance IDs and ground anchors for the selected Outpost grass.
/// Relief is applied by clients exactly as for other scenery props.
pub fn outpost_grass_placements() -> impl ExactSizeIterator<Item = (&'static str, Prop)> {
    SELECTED
        .iter()
        .copied()
        .map(|placement| (placement.0, prop(placement)))
}

fn in_family(prop: &Prop) -> bool {
    prop.kind == PropKind::GrassTuft
        && prop.collider.is_none()
        && (-3_500..=3_500).contains(&prop.position[0])
        && (-1_300..=5_300).contains(&prop.position[2])
}

pub(crate) fn apply(props: &mut Vec<Prop>) {
    props.retain(|prop| !in_family(prop));
    props.extend(outpost_grass_placements().map(|(_, prop)| prop));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scenery, unmasked_greyhaven_vale_scenery};

    const ACCEPTED: &[Placement] = &include!("../assets/outpost-grass/accepted.props.rs");

    #[test]
    fn saved_family_is_the_exact_original_acceptance_and_other_scenery_is_unchanged() {
        mmorpg_greyhaven::install();
        let before = unmasked_greyhaven_vale_scenery();
        // The scenery the family was accepted against (captured under content
        // revisions 3 and 4; the hash leaves the revision out).
        // Re-recorded for solid dressing (#577), ropes (#621), the authored landscape (#644),
        // surface hazards (#294), the Highlands' landforms (#528), the whole region (#810) and its
        // redesign and its heart (#816), its walk-in cottages (#843, #847), its village props (#851), the hamlets' creatures (#859),
        // its walk-in farmhouses (#886), its second settlement props batch (#891), the beasts
        // of #889, the Eastdown meadow (#872), Trapper Sela's hunting bear (#991), the forest lynxes (#989), the
        // river crayfish (#996), the Southwood stags (#997), the highland crags' outcrop
        // groups (#1195), the Redbrand Hollow's re-modelled cliffs (#1195) and its quarry (#1195), the
        // Sunken Shrine's sealed vault (#1019), the village basin rim's rock band (#1195) and the
        // one biome palette the clients draw (#1268), the Outpost kit buildings' collision generated
        // from their art (#683), every other structure's from what it draws (#683) and the last
        // hand-written collision's: fences, the shrine, the brook crossing and the ramps (#683),
        // Stillwater's woodland basin, shore talus and lurkers (#1343), the rare enemies (#1388) and Delving Heights' adopted
        // erosion (#1395), the Vale's wooded hills and farm clearings (#1300), and the widened
        // Greywater through the Outpost (#1301) and the rim band covering the faces under the climbs' lanes
        // (#1526), Fenford's stall, nets and ford post with the crossing's boars (#1655), and
        // Greyhaven ground 4: its ground, the brook's new course and the world on it (#1598), and
        // Delving Heights' candidate 2 with its fine ground (#1394).
        assert_eq!(before.stable_hash(), 0x4865_0ca8_87a5_cc87);
        let original: Vec<_> = before
            .props
            .iter()
            .filter(|prop| in_family(prop))
            .copied()
            .collect();
        // The outer valley's roads (#159) reject a few earlier scatter candidates, so the
        // generator now places one later tuft here too, the Sunken Shrine (#274) two more, the
        // re-routed Millbrook Road (#423) three more, the re-routed Lakeshore Path three more and
        // the rerouted Hollow Road, Wolfrun Trail and South Road five more;
        // the 118 accepted ones remain, but for the one under the market square's stall, which
        // now collides (#577) and keeps the scatter off.
        let market = |tuft: &Prop| {
            mmorpg_greyhaven::greyhaven_vale::base_definition()
                .colliders()
                .iter()
                .filter(|collider| {
                    mmorpg_greyhaven::greyhaven_vale::ids::MARKET.contains(&collider.id)
                })
                .any(|collider| {
                    tuft.footprint().intersects(crate::Rect::around(
                        [collider.position[0], collider.position[2]],
                        [collider.half_extents[0], collider.half_extents[2]],
                    ))
                })
        };
        let accepted: Vec<_> = ACCEPTED.iter().copied().map(prop).collect();
        assert_eq!(accepted.iter().filter(|tuft| market(tuft)).count(), 1);
        assert!(SELECTED.iter().all(|selected| ACCEPTED.contains(selected)));
        assert_eq!(accepted.len(), 118);
        assert!(!original.is_empty());
        let unrelated = |scenery: &Scenery| {
            scenery
                .props
                .iter()
                .filter(|prop| !in_family(prop))
                .copied()
                .collect::<Vec<_>>()
        };
        let mut after = before.clone();
        apply(&mut after.props);
        assert_eq!(unrelated(&before), unrelated(&after));
        assert_eq!(after.roads, before.roads);
        assert_eq!(after.water, before.water);
        assert_eq!(after.terrain_grid(400), before.terrain_grid(400));
        assert_eq!(
            after.far_terrain_grid(2_000),
            before.far_terrain_grid(2_000)
        );
        let placed: Vec<_> = after
            .props
            .iter()
            .filter(|prop| in_family(prop))
            .copied()
            .collect();
        assert_eq!(
            placed,
            SELECTED.iter().copied().map(prop).collect::<Vec<_>>()
        );
        assert_eq!(placed.len(), 55);
        // The tuft under the market's stall is placed here and cut away by the layout's
        // composition (`crate::layout::compose`).
        for selected in placed {
            assert!(market(&selected) || accepted.contains(&selected));
        }
    }
}
