//! Behaviour of the shared static world both clients draw (#184).
use mmorpg_greyhaven::greyhaven_vale_definition;
use mmorpg_presentation::{Cull, Draw, Kits, StaticScene, geometry::V, grass::Grass};
use mmorpg_scenery::{Prop, PropKind, RockSize, Scenery, TreeVariant, greyhaven_vale_scenery};

fn only(props: Vec<Prop>) -> StaticScene {
    let mut scenery = greyhaven_vale_scenery();
    scenery
        .collision_surfaces
        .retain(|mesh| props.iter().any(|prop| prop.collider == Some(mesh.id)));
    scenery.props = props;
    StaticScene::new(&scenery)
}

/// The first procedurally drawn prop of `kind`: Elden's house (#158) is its bundle.
fn first(scenery: &Scenery, kind: PropKind) -> Prop {
    *scenery
        .props
        .iter()
        .find(|prop| {
            prop.kind == kind
                && prop.collider != Some(mmorpg_greyhaven::greyhaven_vale::ids::MARSHAL_HOUSE)
        })
        .unwrap()
}

/// The visible static draws, water and placed animated parts for one camera eye.
fn frame(
    scene: &StaticScene,
    seconds: f64,
    animate: bool,
    eye: [f32; 3],
    viewer: Option<[f64; 3]>,
    kits: Kits,
) -> Vec<Draw> {
    let mut draws: Vec<_> = scene
        .groups
        .iter()
        .filter(|group| group.shown(eye, kits))
        .flat_map(|group| group.draws.iter().cloned())
        .chain(scene.water.iter().cloned())
        .collect();
    for ((part, model), shown) in scene
        .animated
        .iter()
        .zip(scene.motion(seconds, animate))
        .zip(scene.shown(viewer, kits))
    {
        if shown {
            draws.extend(part.draws.iter().map(|draw| Draw {
                model,
                ..draw.clone()
            }));
        }
    }
    draws
}

fn transform(model: &[f32; 16], p: V) -> V {
    let m = model.map(f64::from);
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

/// Scene-wide draws: terrain, lake beds, worn handholds (#512) and
/// authored dressing that stays in the scene when the fixture replaces its props.
fn scene_wide(draw: &Draw) -> bool {
    draw.id.starts_with("static-all-")
        || draw.id.contains(":handholds:")
        || draw.id.contains("greyhaven-brook-turf")
        || draw.id.contains("greyhaven-fern-understory")
        || draw.id.starts_with("fall-strand-")
        || (draw.id.starts_with("brook-") && draw.id.contains("-foam-"))
        || draw.id.starts_with("settlement-fallback-")
        // The bare curb under a well windlass (#891) is the dressing's, whichever props are shown.
        || draw.id.contains(":settlement-curb:")
        || matches!(
            draw.id.as_str(),
            "brook-wet-banks" | "brook-bank-shingle" | "outpost-west-lane-window-light"
        )
}

/// Prop draws (everything but [`scene_wide`] ones) in world space.
fn prop_triangles(scene: &StaticScene) -> Vec<[V; 3]> {
    let rest = scene.motion(0., false);
    let placed = scene
        .groups
        .iter()
        .flat_map(|group| &group.draws)
        .filter(|draw| !scene_wide(draw))
        .map(|draw| (draw, draw.model))
        .chain(scene.animated.iter().zip(rest).flat_map(|(part, model)| {
            part.draws
                .iter()
                .filter(|draw| !scene_wide(draw))
                .map(move |draw| (draw, model))
        }));
    placed
        .flat_map(|(draw, model)| {
            let g = &draw.geometry;
            g.indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|tri| std::array::from_fn(|k| transform(&model, g.p[tri[k] as usize])))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn assert_valid(draw: &Draw) {
    let g = &draw.geometry;
    assert!(
        !g.indices.is_empty() && g.indices.len().is_multiple_of(3),
        "{}",
        draw.id
    );
    assert_eq!(g.n.len(), g.p.len(), "{}", draw.id);
    assert!(
        g.colors.is_empty() || g.colors.len() == g.p.len(),
        "{}",
        draw.id
    );
    assert!(
        g.indices.iter().all(|i| (*i as usize) < g.p.len()),
        "{}",
        draw.id
    );
    for n in &g.n {
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!((length - 1.).abs() < 1e-6, "{}: normal {n:?}", draw.id);
    }
}

#[test]
fn every_prop_kind_draws_valid_geometry_and_the_same_scenery_builds_the_same_scene() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let scene = StaticScene::new(&scenery);
    for draw in scene
        .groups
        .iter()
        .flat_map(|group| &group.draws)
        .chain(&scene.water)
        .chain(scene.animated.iter().flat_map(|part| &part.draws))
    {
        assert_valid(draw);
    }
    // The inn and the Sunken Shrine are drawn from their asset-tooling bundles
    // (`mmorpg_presentation::buildings`, the shrine kit through `world_dressing::placed_kits`).
    for &kind in PropKind::all()
        .iter()
        // Grass tufts draw nothing: the clients' grass fields grow the turf (`mmorpg_presentation::grass`).
        // Field rows and reeds are placed kits' too (`content/greyhaven/dressing/workings.json`).
        .filter(|kind| {
            !matches!(
                kind,
                PropKind::Inn
                    | PropKind::ShrineKit
                    | PropKind::GrassTuft
                    | PropKind::CropRow
                    | PropKind::Reeds
            )
        })
    {
        // Greyhaven has no graybox geometry (#552), and its farmhouses are all walk-in (#886):
        // place one box of each such kind.
        let prop = if kind.graybox() || kind == PropKind::Farmhouse {
            Prop {
                kind,
                position: [0, 200, 0],
                yaw: 0,
                scale_permille: 1_000,
                collider: None,
                half_extents: [200, 100, 300],
            }
        } else {
            first(&scenery, kind)
        };
        assert!(
            !prop_triangles(&only(vec![prop])).is_empty(),
            "{kind:?} draws nothing"
        );
    }
    assert_eq!(StaticScene::new(&scenery).prefix, scene.prefix);
    assert!(
        scene
            .prefix
            .starts_with(&format!("scenery:{}:", scenery.content_revision))
    );
    // The terrain is drawn in visual tiles (#526): textured ground layers (#525) near, every
    // overlay weighted per vertex, and flat baked colours far; water stays translucent; lights
    // glow.
    for draw in scene.groups.iter().flat_map(|group| &group.draws) {
        if let Some(ground) = draw.material.ground {
            use mmorpg_presentation::ground::Layer;
            let (layer, overlay) = if draw.id == "brook-wet-banks" {
                (Layer::Mud, true)
            } else {
                assert!(
                    draw.id == "brook-bank-shingle"
                        || draw.id.starts_with("rock-face-")
                        || draw.id.starts_with("cave-surface-"),
                    "{}",
                    draw.id
                );
                (Layer::Rock, false)
            };
            assert_eq!(ground.layer, layer, "{}", draw.id);
            assert_eq!(ground.overlay, overlay, "{}", draw.id);
            assert!(!ground.far, "{}", draw.id);
            assert_eq!(draw.geometry.uv.len(), draw.geometry.p.len(), "{}", draw.id);
            assert_eq!(
                draw.geometry.tangents.len(),
                draw.geometry.p.len(),
                "{}",
                draw.id
            );
        }
    }
    let tiles = &scene.terrain;
    let near: Vec<_> = (0..tiles.tiles.len())
        .step_by(7)
        .flat_map(|i| tiles.near(i))
        .collect();
    assert!(near.iter().any(|draw| draw.id.ends_with(":ground-grass")));
    for draw in tiles.tiles.iter().flat_map(|tile| &tile.far) {
        assert_valid(draw);
        assert!(
            draw.material.ground.is_some_and(|ground| ground.far),
            "{}",
            draw.id
        );
        assert!(draw.resource_key.starts_with(&scene.prefix), "{}", draw.id);
    }
    for draw in &near {
        assert_valid(draw);
        assert!(draw.resource_key.starts_with(&scene.prefix), "{}", draw.id);
        let g = &draw.geometry;
        assert!(!g.colors.is_empty(), "{}", draw.id);
        assert_eq!(g.uv.len(), g.p.len(), "{}", draw.id);
        assert_eq!(g.tangents.len(), g.p.len(), "{}", draw.id);
        let overlay = draw.material.ground.is_some_and(|ground| ground.overlay);
        assert_eq!(
            g.alpha.len(),
            if overlay { g.p.len() } else { 0 },
            "{}",
            draw.id
        );
    }
    // Streams and lakes are water surfaces (#1342): flat, facing up, a stream's UVs and tangents
    // per vertex for its current; the other surfaces on the water list (waterfall, ice, tar) blend.
    for draw in &scene.water {
        let g = &draw.geometry;
        match draw.material.water {
            Some(water) => {
                assert!(g.n.iter().all(|n| *n == [0., 1., 0.]), "{}", draw.id);
                let uvs = if water.along_uv { g.p.len() } else { 0 };
                assert_eq!((g.uv.len(), g.tangents.len()), (uvs, uvs), "{}", draw.id);
                // Stillwater's inflow and outlet stop at its edge: one water surface per bed.
                if draw.id.starts_with("stillwater-") {
                    let lake =
                        mmorpg_greyhaven::greyhaven_vale::lake::CENTRE.map(|v| f64::from(v) / 100.);
                    let radii =
                        mmorpg_greyhaven::greyhaven_vale::lake::RADII.map(|v| f64::from(v) / 100.);
                    assert!(!g.p.is_empty(), "{}", draw.id);
                    assert!(
                        g.p.iter().all(|p| {
                            ((p[0] - lake[0]) / radii[0]).hypot((p[2] - lake[1]) / radii[1])
                                >= 1. - 1e-3
                        }),
                        "{}",
                        draw.id
                    );
                }
            }
            None => assert!(draw.material.opacity < 1., "{}", draw.id),
        }
    }
    assert!(
        scene
            .water
            .iter()
            .any(|draw| draw.material.water.is_some_and(|w| w.along_uv))
            && scene
                .water
                .iter()
                .any(|draw| draw.material.water.is_some_and(|w| !w.along_uv))
    );
    assert!(
        scene
            .groups
            .iter()
            .flat_map(|group| &group.draws)
            .any(|draw| draw.material.emissive != [0.; 3])
    );
}

#[test]
fn props_stand_on_the_drawn_terrain() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let scene = StaticScene::new(&scenery);
    for kind in [
        PropKind::Tree(TreeVariant::Oak),
        PropKind::Flowers,
        PropKind::House,
    ] {
        let prop = first(&scenery, kind);
        let (x, z) = (
            f64::from(prop.position[0]) / 100.,
            f64::from(prop.position[2]) / 100.,
        );
        let surface = scene.surface_y(x, z);
        let lowest = prop_triangles(&only(vec![prop]))
            .into_iter()
            .flatten()
            .map(|p| p[1])
            .fold(f64::INFINITY, f64::min);
        // Trunks and blades reach a little into the ground; nothing hovers above it.
        assert!(
            lowest <= surface + 0.02,
            "{kind:?}: {lowest} above {surface}"
        );
        assert!(
            lowest > surface - 0.35,
            "{kind:?}: {lowest} sinks below {surface}"
        );
    }
}

/// XZ points where prop triangles cross the horizontal plane `y`.
fn slice(triangles: &[[V; 3]], y: f64) -> Vec<[f64; 2]> {
    let mut points = Vec::new();
    for tri in triangles {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if (a[1] - y) * (b[1] - y) < 0. {
                let t = (y - a[1]) / (b[1] - a[1]);
                points.push([a[0] + (b[0] - a[0]) * t, a[2] + (b[2] - a[2]) * t]);
            }
        }
    }
    points
}

#[test]
fn walls_at_body_height_stay_on_their_collider() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let definition = greyhaven_vale_definition();
    // What collides as its art (#683) also has a placement, which its stand-in is drawn in.
    let placements = mmorpg_greyhaven::greyhaven_vale::placements(definition.colliders());
    // Loose dressing (the barn's hay bales, the inn's barrels) may stand outside; walls may not.
    for kind in [
        PropKind::House,
        PropKind::Keep,
        PropKind::Windmill,
        PropKind::PalisadeSegment,
        PropKind::GatePost,
        PropKind::Waystone,
        PropKind::Well,
        PropKind::Cliff,
    ] {
        let prop = first(&scenery, kind);
        // Its collision's bounds, or for a stand-in drawn under a kit prop (a waystone under its
        // standing stone, #683) its placement.
        let boxes: Vec<_> = [definition.colliders(), &placements[..]]
            .into_iter()
            .filter_map(|colliders| {
                colliders
                    .iter()
                    .find(|collider| Some(collider.id) == prop.collider)
            })
            .map(|collider| {
                (
                    collider.position.map(|v| f64::from(v) / 100.),
                    collider.half_extents.map(|v| f64::from(v) / 100.),
                )
            })
            .collect();
        assert!(!boxes.is_empty(), "{kind:?} has no collider");
        let centre = boxes[0].0;
        let scene = only(vec![prop]);
        let ground = scene.surface_y(centre[0], centre[2]);
        let triangles = prop_triangles(&scene);
        let mut crossed = 0;
        for lift in [0.5, 1.0, 1.6] {
            for [x, z] in slice(&triangles, ground + lift) {
                crossed += 1;
                assert!(
                    boxes.iter().any(|(centre, half)| {
                        (x - centre[0]).abs() <= half[0] + 0.35
                            && (z - centre[2]).abs() <= half[2] + 0.35
                    }),
                    "{kind:?} at {x} {z}"
                );
            }
        }
        assert!(crossed > 0, "{kind:?} has no walls at body height");
    }
}

#[test]
fn repeated_props_add_instance_transforms_not_geometry() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    for kind in [
        PropKind::Tree(TreeVariant::Oak),
        PropKind::Tree(TreeVariant::Pine),
        PropKind::Rock(RockSize::Small),
    ] {
        let prop = Prop {
            position: [0, 0, 0],
            ..first(&scenery, kind)
        };
        let single = only(vec![prop]);
        let repeated = only(vec![prop; 5]);
        let instanced = |scene: &StaticScene| {
            scene
                .groups
                .iter()
                .filter(|group| group.instanced && !scene_wide(&group.draws[0]))
                .map(|group| (group.draws[0].resource_key.clone(), group.draws.len()))
                .collect::<Vec<_>>()
        };
        let (one, five) = (instanced(&single), instanced(&repeated));
        assert!(!one.is_empty(), "{kind:?}");
        assert_eq!(one.len(), five.len(), "{kind:?}");
        for ((_, a), (_, b)) in one.iter().zip(&five) {
            assert_eq!(*b, a * 5, "{kind:?}");
        }
        let ordinary = |scene: &StaticScene| {
            scene
                .groups
                .iter()
                .filter(|group| !group.instanced && !scene_wide(&group.draws[0]))
                .count()
        };
        assert_eq!((ordinary(&single), ordinary(&repeated)), (0, 0), "{kind:?}");
    }
}

#[test]
fn scenery_classes_keep_their_distance_policy() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    for (kind, collidable, cull) in [
        (PropKind::Tree(TreeVariant::Oak), false, Cull::Always),
        (PropKind::Tree(TreeVariant::Pine), true, Cull::Far),
        (PropKind::Rock(RockSize::Small), false, Cull::Mid),
        (PropKind::Rock(RockSize::Large), true, Cull::Always),
    ] {
        let original = first(&scenery, kind);
        let prop = Prop {
            collider: collidable.then_some(original.collider.unwrap_or(1)),
            ..original
        };
        let scene = only(vec![prop]);
        let groups: Vec<_> = scene
            .groups
            .iter()
            .filter(|group| group.instanced && !scene_wide(&group.draws[0]))
            .collect();
        assert!(!groups.is_empty(), "{kind:?}");
        for group in groups {
            assert_eq!(group.cull, cull, "{kind:?}");
            let centre = [
                (group.min[0] + group.max[0]) / 2.,
                (group.min[1] + group.max[1]) / 2.,
            ];
            let radius = (group.max[0] - group.min[0]).hypot(group.max[1] - group.min[1]) / 2.;
            let at = |x: f64| [x as f32, 5., centre[1] as f32];
            if cull == Cull::Always {
                assert!(group.visible(at(centre[0] + 1e6)));
            } else {
                let edge = centre[0] + radius + cull.reach();
                assert!(group.visible(at(edge - 0.01)), "{kind:?}");
                assert!(!group.visible(at(edge + 0.01)), "{kind:?}");
            }
        }
    }
}

#[test]
fn animated_parts_only_move_with_time() {
    mmorpg_greyhaven::install();
    let scene = StaticScene::new(&greyhaven_vale_scenery());
    assert!(!scene.animated.is_empty());
    assert_eq!(scene.motion(3., false), scene.motion(9., false));
    assert_ne!(scene.motion(9., true), scene.motion(3., false));
    let ids = |draws: Vec<Draw>| draws.into_iter().map(|draw| draw.id).collect::<Vec<_>>();
    assert_eq!(
        ids(frame(&scene, 9., true, [0., 5., 0.], None, Kits::default())),
        ids(frame(
            &scene,
            3.,
            false,
            [0., 5., 0.],
            None,
            Kits::default()
        ))
    );
    assert!(
        frame(
            &scene,
            0.,
            false,
            [5_000., 5., 5_000.],
            None,
            Kits::default()
        )
        .len()
            < frame(&scene, 0., false, [0., 5., 0.], None, Kits::default()).len()
    );
}

#[test]
fn the_cave_roof_is_cut_away_while_the_viewer_stands_under_it() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let roof = first(&scenery, PropKind::CaveRoof);
    let scene = only(vec![roof]);
    let roofs: Vec<_> = scene
        .animated
        .iter()
        .enumerate()
        .filter(|(_, part)| matches!(part.motion, mmorpg_presentation::Motion::Roof { .. }))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(roofs.len(), 1, "the roof is its own part");
    let draw = &scene.animated[roofs[0]].draws[0];
    assert!(
        draw.material.ground.is_some(),
        "the exterior uses the rock material"
    );
    assert_eq!(draw.geometry.uv.len(), draw.geometry.p.len());
    assert_eq!(draw.geometry.tangents.len(), draw.geometry.p.len());
    let [x, _, z] = roof.position.map(|units| f64::from(units) / 100.);
    // The cave's floor lies on the basin's rim (#423).
    let floor = f64::from(mmorpg_greyhaven::greyhaven_vale::cave::GREYFANG.floor_y) / 100.;
    let shown = |viewer| scene.shown(viewer, Kits::default())[roofs[0]];
    assert!(shown(None));
    assert!(!shown(Some([x, floor, z])), "inside the cave");
    assert!(shown(Some([x, floor + 6., z])), "standing on the roof");
    assert!(shown(Some([x, floor, z + 30.])), "outside");
    let eye = floor as f32 + 5.;
    let drawn = |viewer| {
        frame(
            &scene,
            0.,
            false,
            [x as f32, eye, z as f32],
            viewer,
            Kits::default(),
        )
        .len()
    };
    assert!(drawn(Some([x, floor, z])) < drawn(None));
}

#[test]
fn the_outpost_kit_buildings_keep_their_blockouts_only_as_the_fallback() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let scene = StaticScene::new(&scenery);
    let fallback = |kit| {
        frame(
            &scene,
            0.,
            false,
            [0., 5., 20.],
            None,
            Kits {
                outpost: kit,
                ..Kits::default()
            },
        )
        .iter()
        .filter(|draw| draw.id.contains("outpost-fallback-"))
        .count()
    };
    assert!(fallback(false) > 0);
    assert_eq!(fallback(true), 0);
    // Every wall module stands on its building's unchanged collider footprint.
    let parts = mmorpg_presentation::outpost_kit::parts(&scenery);
    for entry in mmorpg_presentation::outpost_kit::FORT_ENTRIES {
        assert!(parts.iter().any(|part| part.entry == entry), "{entry}");
    }
    let houses = scenery.props.iter().filter_map(|prop| {
        prop.collider.filter(|&id| {
            mmorpg_greyhaven::greyhaven_vale::settlements::building(id)
                == Some(mmorpg_greyhaven::greyhaven_vale::settlements::Building::House)
                && mmorpg_presentation::world_dressing::stand_in(&scenery, id).is_some()
        })
    });
    for collider in [102, 105].into_iter().chain(houses) {
        let prop = scenery
            .props
            .iter()
            .find(|prop| prop.collider == Some(collider))
            .unwrap();
        let [cx, _, cz] = prop.position.map(|units| f64::from(units) / 100.);
        let [hx, _, hz] = prop.half_extents.map(|units| f64::from(units) / 100.);
        let walls = mmorpg_presentation::world_dressing::placed(&scenery)
            .iter()
            .filter(|placement| {
                placement.fallback_collider == Some(collider)
                    && placement.asset.starts_with("outpost.kit.wall")
            })
            .collect::<Vec<_>>();
        assert!(!walls.is_empty());
        for wall in walls {
            let [x, _, z] = wall.position.map(|units| f64::from(units) / 100.);
            let on_edge = ((x - cx).abs() - hx).abs() < 1e-9 || ((z - cz).abs() - hz).abs() < 1e-9;
            assert!(on_edge, "{} at {x}, {z} on collider {collider}", wall.asset);
        }
    }
}

#[test]
fn the_market_square_dresses_the_outpost_without_touching_colliders_or_paths() {
    mmorpg_greyhaven::install();
    use mmorpg_greyhaven::greyhaven_vale::market;
    let scenery = greyhaven_vale_scenery();
    let scene = StaticScene::new(&scenery);
    let fallback = |kit| {
        frame(
            &scene,
            0.,
            false,
            [24., 5., 27.],
            None,
            Kits {
                settlement_props: kit,
                ..Kits::default()
            },
        )
        .iter()
        .filter(|draw| draw.id.contains("settlement-fallback-"))
        .count()
    };
    assert!(fallback(false) > 0);
    assert_eq!(fallback(true), 0);
    // One adopted prop or more from each family, shared by entry.
    let parts = mmorpg_presentation::settlement_props::parts(&scenery);
    assert_eq!(parts.len(), 1305);
    for family in [
        ["stall", "cart", "crate"],
        ["signpost", "lantern-post", "bench"],
        ["fence", "planter", "firewood"],
    ] {
        for prop in family {
            let entry = format!("settlement.props.{prop}");
            assert!(parts.iter().any(|part| part.entry == entry), "{entry}");
        }
    }
    // The footbridge (#828) and the cottages' furniture (#843) collide through their own bodies,
    // not the square's proxies.
    let parts: Vec<_> = parts
        .into_iter()
        .filter(|part| {
            part.entry != "settlement.props.footbridge"
                && !mmorpg_greyhaven::greyhaven_vale::cottages::FURNITURE
                    .iter()
                    .any(|piece| piece.asset == part.entry)
        })
        .collect();
    // The square stays off the roads, the spawn plaza and every other collider's footprint; its
    // own props collide through their proxies (#577).
    let house = scenery
        .props
        .iter()
        .find(|prop| prop.collider == Some(market::HOUSE))
        .unwrap();
    // A refinement that moves the house leaves its square where it stood (#1598: Greyhaven ground
    // 4 moves house 106 4.5 m south, the brook running between them).
    let by =
        mmorpg_greyhaven::greyhaven_vale::world_changes::moved(market::HOUSE).unwrap_or([0; 3]);
    let [cx, cz] = market::centre([house.position[0] - by[0], house.position[2] - by[2]]);
    let [hx, hz] = market::HALF_EXTENTS;
    // The square's own props, not the villages' clutter and stand-ins (#851), the Wolfrun cart scene
    // (#984), the quests' own props such as Millbrook's timber pile (#1019) or the walk-in houses'
    // furniture (#843, #886) elsewhere, nor the smith's bench (#917) on its own collider.
    let elsewhere: Vec<[i32; 2]> = mmorpg_presentation::world_dressing::placed(&scenery)
        .iter()
        .filter(|placed| {
            placed.id.starts_with("village-")
                || placed.id.starts_with("settlement-")
                || placed.id.starts_with("wolfrun-cart-")
                || placed.id.starts_with("quest-")
                || placed.id.starts_with("training-dummy-")
                || placed.fallback_collider.is_some()
                || placed.collider.is_some()
        })
        .map(|placed| [placed.position[0], placed.position[2]])
        .collect();
    let parts: Vec<_> = parts
        .into_iter()
        .filter(|part| {
            let at = [part.model[12], part.model[14]].map(|m| (m * 100.).round() as i32);
            !elsewhere.contains(&at)
        })
        .collect();
    // A prop moved in dressing must still stand over its solid proxy boxes.
    let definition = greyhaven_vale_definition();
    let colliders: Vec<_> = definition
        .colliders()
        .iter()
        .filter(|collider| mmorpg_greyhaven::greyhaven_vale::ids::MARKET.contains(&collider.id))
        .collect();
    let footprint = |collider: &mmorpg_core::StaticCollider| {
        mmorpg_scenery::Rect::around(
            [collider.position[0], collider.position[2]],
            [collider.half_extents[0], collider.half_extents[2]],
        )
    };
    let proxy_count = |entry: &str| {
        market::SQUARE
            .iter()
            .map(|(item, ..)| *item)
            .find(|item| entry.strip_prefix("settlement.props.") == Some(item.name()))
            .unwrap_or_else(|| panic!("{entry} has no collision proxy kind"))
            .proxies()
            .len()
    };
    assert_eq!(
        colliders.len(),
        parts
            .iter()
            .map(|part| proxy_count(part.entry))
            .sum::<usize>()
    );
    let mut next = colliders.iter();
    for part in &parts {
        let [x, z] = [part.model[12], part.model[14]].map(|metres| (metres * 100.).round() as i32);
        for _ in 0..proxy_count(part.entry) {
            let collider = next.next().unwrap();
            assert!(
                footprint(collider).intersects(mmorpg_scenery::Rect::around([x, z], [1, 1])),
                "{part:?} does not stand over proxy {}",
                collider.id
            );
        }
    }
    let walkway = mmorpg_scenery::Rect::around([cx, cz], [hx, 140]);
    assert!(
        colliders
            .iter()
            .all(|collider| !footprint(collider).intersects(walkway))
    );
    let square = mmorpg_core::StaticCollider {
        id: 0,
        position: [cx, 100, cz],
        half_extents: [hx, 100, hz],
    };
    assert!(mmorpg_greyhaven::greyhaven_vale::clear_of_roads(&square));
    let plaza = mmorpg_greyhaven::greyhaven_vale::SPAWN_PLAZA;
    assert!(cx - hx > plaza.max[0] || cz - hz > plaza.max[1]);
    let added: std::collections::BTreeSet<_> =
        mmorpg_greyhaven::greyhaven_vale::world_changes::collision_sources()
            .flat_map(|source| {
                let generated: serde_json::Value = serde_json::from_str(source).unwrap();
                let meshes = generated["meshes"].as_array().unwrap();
                meshes
                    .iter()
                    .map(|mesh| mesh["id"].as_u64())
                    .collect::<Vec<_>>()
            })
            .collect();
    for collider in greyhaven_vale_definition().colliders() {
        let [px, _, pz] = collider.position;
        let [phx, _, phz] = collider.half_extents;
        let apart = (px - cx).abs() >= phx + hx || (pz - cz).abs() >= phz + hz;
        let own = mmorpg_greyhaven::greyhaven_vale::ids::MARKET.contains(&collider.id);
        // The stalls' goods (#891) lie on their counters.
        let goods = mmorpg_greyhaven::greyhaven_vale::ids::SETTLEMENT_PROPS.contains(&collider.id);
        // Greyhaven ground 4 (#1598) stands the well and a lamp off the stair spot on the plaza's
        // east edge by the market's lantern, inside the square's corner, and walls the brook
        // along the square's south edge: what it moves or adds there keeps clear of the square's
        // own props.
        let changes = mmorpg_greyhaven::greyhaven_vale::world_changes::moved(collider.id).is_some()
            || added.contains(&Some(u64::from(collider.id)));
        let moved = changes
            && colliders
                .iter()
                .all(|prop| !footprint(prop).intersects(footprint(collider)));
        assert!(
            apart || own || goods || moved || collider.id == 1,
            "collider {}",
            collider.id
        );
    }
}

/// Worn handhold vertices (#512), in world space.
fn handholds(scene: &StaticScene) -> Vec<V> {
    scene
        .groups
        .iter()
        .flat_map(|group| &group.draws)
        .filter(|draw| draw.id.contains(":handholds:"))
        .flat_map(|draw| draw.geometry.p.iter().map(|p| transform(&draw.model, *p)))
        .collect()
}

#[test]
fn climbable_rock_wears_handholds_and_sheer_rock_stays_smooth() {
    mmorpg_greyhaven::install();
    // The highland crags are sculpted outcrops (#1195), their rock the crag kit's art: their
    // climbable and sheer outcrops are the dressing's, not boxes worn here.
    use mmorpg_greyhaven::greyhaven_vale::{SHEER_HOLLOW_WALL, SHEER_LAKE_CLIFF, ids};
    let scenery = greyhaven_vale_scenery();
    let by_collider = |id: u32| {
        *scenery
            .props
            .iter()
            .find(|prop| prop.collider == Some(id))
            .unwrap()
    };
    let terrain = handholds(&only(Vec::new())).len();
    for (prop, climbable) in [
        (by_collider(*ids::BOULDERS.start()), true),
        (by_collider(*ids::SHORE_ROCKS.start()), true),
        (by_collider(*ids::CLIFFS.start()), true),
        (by_collider(SHEER_HOLLOW_WALL), false),
        (by_collider(*ids::CAVE_WALLS.start()), false),
    ] {
        let worn = handholds(&only(vec![prop])).len();
        assert_eq!(worn > terrain, climbable, "{:?}", prop.collider);
    }
    // On the terrain the sheer cliff under the lake is not worn.
    let worn = handholds(&StaticScene::new(&scenery));
    let inside = |bounds: mmorpg_core::XzBounds, margin: f64, p: &V| {
        let [x, z] = [p[0] * 100., p[2] * 100.];
        x > f64::from(bounds.min[0]) + margin
            && x < f64::from(bounds.max[0]) - margin
            && z > f64::from(bounds.min[1]) + margin
            && z < f64::from(bounds.max[1]) - margin
    };
    assert!(!worn.iter().any(|p| inside(SHEER_LAKE_CLIFF, 50., p)));
}

#[test]
fn the_cave_ceiling_stays_textured_below_the_cutaway_roof() {
    mmorpg_greyhaven::install();
    let scene = StaticScene::new(&greyhaven_vale_scenery());
    let draws = frame(
        &scene,
        0.,
        false,
        [64., 13., -143.],
        Some([64., 11., -143.]),
        Kits::default(),
    );
    let ceiling = draws
        .iter()
        .find(|d| d.id.contains("cave-surface-547"))
        .expect("interior ceiling stays drawn");
    assert!(ceiling.material.ground.is_some());
    assert!(
        !ceiling.material.double_sided,
        "overhead cameras see through its back face"
    );
    assert!(
        ceiling.geometry.n.iter().all(|n| n[1] < 0.),
        "ceiling faces into the cave"
    );
}

#[test]
fn the_brook_crossing_retains_its_fallback_until_settlement_art_is_ready() {
    mmorpg_greyhaven::install();
    let scene = StaticScene::new(&greyhaven_vale_scenery());
    let frame = |ready| {
        frame(
            &scene,
            0.,
            false,
            [0., 3., 32.],
            None,
            Kits {
                outpost: ready,
                ..Kits::default()
            },
        )
    };
    let fallback = frame(false);
    let loaded = frame(true);
    for name in ["brook-deck", "brook-approach", "brook-posts", "brook-rails"] {
        assert!(
            fallback.iter().any(|draw| draw.id.contains(name)),
            "missing {name} fallback"
        );
        assert!(
            !loaded.iter().any(|draw| draw.id.contains(name)),
            "duplicate {name} after art loads"
        );
    }
    assert!(
        loaded
            .iter()
            .any(|draw| draw.id.contains("brook-drain-stone")),
        "culverts remain visible independently"
    );
}

/// A scene rebuilt from another instance's skeleton (#855) answers motion, visibility, group
/// streaming, lights and the terrain as the derived one, and refuses another revision's skeleton.
#[test]
fn a_scene_rebuilt_from_its_skeleton_answers_as_the_derived_one() {
    mmorpg_greyhaven::install();
    let scenery = greyhaven_vale_scenery();
    let scene = StaticScene::new(&scenery);
    let skeleton = scene.skeleton();
    let rebuilt = StaticScene::from_skeleton(&skeleton, &scenery).unwrap();
    assert_eq!(rebuilt.prefix, scene.prefix);
    assert!(rebuilt.groups.iter().all(|group| group.draws.is_empty()));
    assert_eq!(rebuilt.groups.len(), scene.groups.len());
    let eye = [40., 2., -30.];
    for (rebuilt, derived) in rebuilt.groups.iter().zip(&scene.groups) {
        assert_eq!(
            (
                rebuilt.cull,
                rebuilt.instanced,
                rebuilt.fallback,
                rebuilt.min,
                rebuilt.max
            ),
            (
                derived.cull,
                derived.instanced,
                derived.fallback,
                derived.min,
                derived.max
            )
        );
        assert_eq!(
            rebuilt.shown(eye, Kits::default()),
            derived.shown(eye, Kits::default())
        );
    }
    assert_eq!(rebuilt.motion(3.5, true), scene.motion(3.5, true));
    assert_eq!(
        rebuilt.shown(Some([1., 0., 2.]), Kits::ALL),
        scene.shown(Some([1., 0., 2.]), Kits::ALL)
    );
    assert_eq!(
        mmorpg_presentation::lights::point_lights(&rebuilt, &scenery),
        mmorpg_presentation::lights::point_lights(&scene, &scenery)
    );
    assert_eq!(
        rebuilt.surface_y(12.5, -40.25),
        scene.surface_y(12.5, -40.25)
    );
    assert_eq!(rebuilt.terrain.tiles.len(), scene.terrain.tiles.len());
    // The terrain rebuilt over the skeleton's weights draws the same ground, bit for bit.
    let ids = |draws: &[Draw]| {
        draws
            .iter()
            .map(|draw| (draw.resource_key.clone(), (*draw.geometry).clone()))
            .collect::<Vec<_>>()
    };
    // It holds no far levels (#855: the deriving instance hands them over) but builds the same
    // on demand.
    assert!(rebuilt.terrain.tiles.iter().all(|tile| tile.far.is_empty()));
    assert!(rebuilt.terrain.chunks.is_empty());
    for index in [0, scene.terrain.tiles.len() / 2] {
        assert_eq!(
            ids(&rebuilt.terrain.far_level(index)),
            ids(&scene.terrain.tiles[index].far)
        );
        assert_eq!(
            ids(&scene.terrain.far_level(index)),
            ids(&scene.terrain.tiles[index].far)
        );
        assert_eq!(
            ids(&rebuilt.terrain.near(index)),
            ids(&scene.terrain.near(index))
        );
    }

    // Grass seeded from the derived scene's grows as the rebuilt scene's own would.
    let grass = Grass::new(&scene, &scenery);
    let seed = grass.seed(&scene);
    let seeded = Grass::from_seed(&seed, &rebuilt, &scenery).unwrap();
    assert_eq!(seeded.tile_count(), grass.tile_count());
    // The Outpost's, Barrowdown's and a corner's tiles.
    for index in [grass.tile_count() / 2, grass.tile_count() / 2 + 3, 0] {
        assert_eq!(seeded.tile(index), grass.tile(index));
    }
    assert!(Grass::from_seed(&seed[..seed.len() / 2], &rebuilt, &scenery).is_none());

    let mut other = scenery.clone();
    other.content_revision += 1;
    assert!(StaticScene::from_skeleton(&skeleton, &other).is_none());
    assert!(StaticScene::from_skeleton(&skeleton[..skeleton.len() / 2], &scenery).is_none());
}

/// The inn and Elden's house are drawn by their bundles: their solid roofs are collision only, not
/// a layer of rock over the shingles.
#[test]
fn a_walk_in_roof_is_no_rock() {
    use mmorpg_greyhaven::greyhaven_vale::ids;
    let scene = StaticScene::new(&greyhaven_vale_scenery());
    for roof in [ids::INN_ROOF, ids::MARSHAL_HOUSE_ROOF] {
        let id = format!("cave-surface-{roof}");
        assert!(
            scene
                .groups
                .iter()
                .flat_map(|group| &group.draws)
                .all(|draw| !draw.id.contains(&id)),
            "{id}"
        );
    }
}
