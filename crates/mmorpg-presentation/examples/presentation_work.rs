//! Deterministic work samples of Greyhaven's client presentation (#645), printed as the
//! `operations` part of `coding-tooling/work-evidence/v1` for `.performance/contract.json`
//! (`scripts/operation-work.py` merges them with the zone's). With `--report` it prints one
//! advisory JSON line per declared scenario instead. Nothing here is timed.
#[path = "../tests/support/presentation_work.rs"]
mod presentation_work;

use mmorpg_presentation::StaticScene;
use mmorpg_scenery::greyhaven_vale_scenery;
use presentation_work::{LAP_FRAMES, StaticWork, UnitWork, camera_only, crowd, region_walk};

fn sample(dimensions: &[(&str, usize)], metrics: &[(&str, usize)]) -> String {
    let list = |pairs: &[(&str, usize)]| {
        pairs
            .iter()
            .map(|(name, value)| format!("\"{name}\":{value}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "{{\"dimensions\":{{{}}},\"metrics\":{{{}}}}}",
        list(dimensions),
        list(metrics)
    )
}

fn statics(work: &StaticWork) -> String {
    format!(
        "\"frames\":{},\"group_builds\":{},\"tile_builds\":{},\"evictions\":{},\"uploaded_vertices\":{},\"uploaded_bytes\":{},\"largest_frame_builds\":{},\"largest_frame_draws\":{},\"resident_tiles\":{}",
        work.frames,
        work.group_builds,
        work.tile_builds,
        work.evictions,
        work.uploaded_vertices,
        work.uploaded_bytes,
        work.largest_frame_builds,
        work.largest_frame_draws,
        work.resident_tiles,
    )
}

fn units(work: &UnitWork) -> String {
    format!(
        "\"frames\":{},\"units\":{},\"unit_draws\":{},\"geometries\":{},\"geometry_uploads\":{},\"uploaded_vertices\":{}",
        work.frames,
        work.units,
        work.unit_draws,
        work.geometries,
        work.geometry_uploads,
        work.uploaded_vertices,
    )
}

fn report(scene: &StaticScene) {
    let schema = "mmorpg.presentation-work/v1";
    println!(
        "{{\"schema\":\"{schema}\",\"scene\":{{\"groups\":{},\"group_draws\":{},\"tiles\":{}}}}}",
        scene.groups.len(),
        scene.groups.iter().map(|g| g.draws.len()).sum::<usize>(),
        scene.terrain.tiles.len(),
    );
    for (name, work) in [
        ("stationary-frame", camera_only(scene, 0., LAP_FRAMES)),
        ("camera-only-orbit", camera_only(scene, 6., LAP_FRAMES)),
        ("region-walk-512", region_walk(scene, 512)),
    ] {
        println!(
            "{{\"schema\":\"{schema}\",\"scenario\":\"{name}\",{}}}",
            statics(&work)
        );
    }
    for (name, work) in [
        ("one-moving-character", crowd(1, 1, LAP_FRAMES)),
        ("dense-crowd-64", crowd(64, 8, LAP_FRAMES)),
    ] {
        println!(
            "{{\"schema\":\"{schema}\",\"scenario\":\"{name}\",{}}}",
            units(&work)
        );
    }
}

/// What dressing a crowd from the garment library did (#1332).
struct DressWork {
    merges: usize,
    hits: usize,
    draws: usize,
    most_draws: usize,
    vertices: usize,
}

/// Dresses `characters` players in the Ranger outfit, cycling through `looks` cloth colours,
/// through the shared resolver, merge and cache (#1338 e), over a library whose every zone is one
/// triangle: merges follow the looks, not the crowd, and each character costs one cache lookup
/// and one draw per material family.
fn garment_dress(characters: usize, looks: usize) -> DressWork {
    use mmorpg_presentation::units::garments::{
        self, AppearanceCache, Grouping, Library, SourcePrimitive, SourceScene, Worn, items,
    };
    use mmorpg_presentation::units::imported::Figure;
    const ZONES: [&str; 3] = ["cloth", "leather", "metal"];
    const COLOURS: [&str; 4] = ["forest", "woad", "madder", "moss"];
    let meshes: Vec<String> = items::RANGER_OUTFIT
        .iter()
        .map(|item| {
            format!(
                r#"{{"id":"{0}","entry":"humanoid-clothing.{0}","slot":"{2}","zones":[{1}],
                "variants":[{{"figure":"humanoid.body.male","variant":"male","hides":["body.torso"]}}]}}"#,
                item.mesh,
                ZONES
                    .map(|zone| format!(r#"{{"id":"{zone}","family":"{zone}","material":"{zone}"}}"#))
                    .join(","),
                item.slot,
            )
        })
        .collect();
    let library = Library::parse(&format!(
        r#"{{"schema":"humanoid-garment-library-v1",
        "families":[{{"id":"cloth","entry":"c","textures":["wool"],"tint":1}},{{"id":"leather","entry":"l","textures":["leather"],"tint":2}},{{"id":"metal","entry":"m","textures":["iron"],"tint":3}}],
        "textures":[{{"id":"wool","family":"cloth","index":0,"metresPerTile":0.7}},{{"id":"leather","family":"leather","index":0,"metresPerTile":0.5}},{{"id":"iron","family":"metal","index":0,"metresPerTile":0.5}}],
        "palette":[{}],"meshes":[{}]}}"#,
        ["forest", "woad", "madder", "moss", "saddle", "iron"]
            .iter()
            .enumerate()
            .map(|(i, id)| format!(r#"{{"id":"{id}","rgb":[0.{i},0.1,0.1]}}"#))
            .collect::<Vec<_>>()
            .join(","),
        meshes.join(",")
    ))
    .expect("a valid synthetic library");
    let scene = SourceScene {
        primitives: ZONES
            .map(|zone| SourcePrimitive {
                node: "garment".to_owned(),
                material: zone.to_owned(),
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                normals: vec![[0., 0., 1.]; 3],
                uvs: vec![[0., 0.]; 3],
                joints: vec![[0; 4]; 3],
                weights: vec![[1., 0., 0., 0.]; 3],
                indices: vec![0, 1, 2],
                joint_names: vec!["pelvis".to_owned()],
                ..SourcePrimitive::default()
            })
            .to_vec(),
    };
    let rig = ["pelvis".to_owned()];
    let mut cache = AppearanceCache::default();
    let (mut draws, mut most_draws, mut vertices) = (0, 0, 0);
    for character in 0..characters {
        let colour = COLOURS[character % looks];
        let worn: Vec<Worn> = items::wardrobe(&items::RANGER_OUTFIT, [], None)
            .expect("the outfit has no drops")
            .into_iter()
            .map(|worn| worn.with_colour("cloth", colour))
            .collect();
        let resolved = garments::resolve(&library, Figure::Male, &worn, &Default::default())
            .expect("the outfit resolves");
        let merged = cache
            .get_or_merge(resolved.key(), || {
                let merged =
                    garments::merge(&resolved, &rig, |_, _| Some(&scene), None, Grouping::Family)?;
                vertices += merged.work.vertices;
                Ok::<_, garments::GarmentError>(merged)
            })
            .expect("the outfit merges");
        draws += merged.parts.len();
        most_draws = most_draws.max(merged.parts.len());
    }
    let work = cache.work();
    DressWork {
        merges: work.merges,
        hits: work.hits,
        draws,
        most_draws,
        vertices,
    }
}

fn training_guides() -> Vec<String> {
    use mmorpg_core::{EntityRef, ZoneCommand, ZoneId, ZoneSimulation, training};
    use mmorpg_greyhaven::greyhaven_vale;
    use mmorpg_presentation::units::{FrameInput, UnitPresenter, Viewer};
    use std::{collections::BTreeSet, sync::Arc};

    let content = greyhaven_vale::content();
    let scenery = Arc::new(greyhaven_vale_scenery());
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content.clone()).unwrap();
    zone.add_player(1).unwrap();
    let mut canonical = zone.snapshot().unwrap();
    canonical.players[0].position = [-465., 90., 200.];
    let mut zone = ZoneSimulation::from_snapshot(canonical, content.clone()).unwrap();
    let standing = zone.snapshot_for_player(1).unwrap();
    let mut range = training::Range::new(&standing, content.clone()).unwrap();
    range
        .submit(ZoneCommand::SelectTarget(Some(EntityRef::Creature(
            content.training_yard().unwrap().dummies[1].id,
        ))))
        .unwrap();
    range
        .submit(ZoneCommand::Swing {
            facing: 49_152,
            aim: Some(0),
        })
        .unwrap();
    zone.advance_tick().unwrap();
    let mut winding = zone.snapshot_for_player(1).unwrap();
    range.present(&mut winding, true).unwrap();
    assert!(
        !mmorpg_client_model::training::geometry(&winding, &content)
            .strikes
            .is_empty()
    );

    [2, 16, 128]
        .into_iter()
        .map(|frames| {
            let mut presenter = UnitPresenter::new(1, content.clone(), scenery.clone());
            presenter.set_training_geometry(true);
            let mut meshes = BTreeSet::new();
            let mut most_draws = 0;
            for index in 0..frames {
                let snapshot = if index < frames / 2 {
                    &standing
                } else {
                    &winding
                };
                let drawing = presenter.frame(&FrameInput {
                    snapshot,
                    units: &[],
                    viewer: Viewer::default(),
                    seconds: 0.,
                    dt: 0.,
                    reduced_motion: false,
                    bar_yaw: 0.,
                });
                let mut draws = 0;
                for draw in drawing.draws {
                    if draw.id == "fx-training-guides" {
                        draws += 1;
                        meshes.insert(draw.resource_key);
                    }
                }
                most_draws = most_draws.max(draws);
            }
            assert_ne!(most_draws, 0);
            assert_eq!(meshes.len(), 2);
            sample(
                &[("frames", frames)],
                &[
                    ("largest_frame_draws", most_draws),
                    ("geometry_builds", meshes.len()),
                ],
            )
        })
        .collect()
}

fn combat_marks() -> Vec<String> {
    use mmorpg_core::{EntityRef, StrikeVariant, WeaponFamily, ZoneEvent, ZoneId, ZoneSimulation};
    use mmorpg_presentation::units::{FrameInput, SampledUnit, UnitPresenter, Viewer};
    use std::sync::Arc;

    let content = mmorpg_greyhaven::greyhaven_vale::content();
    let scenery = Arc::new(greyhaven_vale_scenery());
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content.clone()).unwrap();
    zone.add_player(1).unwrap();
    let actor = EntityRef::Player(1);
    let dummy = content.training_yard().unwrap().dummies[1];
    let victim = EntityRef::Creature(dummy.id);
    let mut view = zone.snapshot_for_player(1).unwrap();
    let mut source = view.entities.remove(0);
    source.position = [-475, 90, 200];
    source.facing = 49_152;
    let target = mmorpg_core::EntitySnapshot {
        kind: mmorpg_core::EntityKind::Creature,
        id: dummy.id.get(),
        appearance: dummy.template.get(),
        position: [-600, 126, 200],
        velocity: [0; 3],
        facing: 16_384,
        level: 1,
        health_percent: 100,
        flags: Default::default(),
    };
    view.entities = vec![source, target];
    [1, 32, 128]
        .into_iter()
        .map(|hits| {
            view.entities[0].facing = 49_152;
            let mut presenter = UnitPresenter::new(1, content.clone(), scenery.clone());
            let mut samples = 0;
            for tick in 0..hits {
                view.tick = 2 * tick + 1;
                view.events = vec![ZoneEvent::StrikeBegan {
                    source: actor,
                    family: WeaponFamily::Sword,
                    variant: StrikeVariant::First,
                    contact: 1,
                    aim: Some(0),
                }];
                presenter.push(&view, 0.);
                view.tick += 1;
                view.events = vec![
                    ZoneEvent::AttackPerformed {
                        source: actor,
                        target: Some(victim),
                    },
                    ZoneEvent::DamageDealt {
                        source: actor,
                        target: victim,
                        amount: 10,
                        critical: false,
                    },
                ];
                presenter.push(&view, 0.);
                samples = samples.max(presenter.combat_mark_work().box_samples);
            }
            let units: Vec<_> = view
                .entities
                .iter()
                .map(|unit| SampledUnit {
                    record: unit.clone(),
                    centre: presenter.rendered(unit.position),
                    yaw: f32::from(unit.facing) / 65536. * std::f32::consts::TAU,
                })
                .collect();
            let _ = presenter.frame(&FrameInput {
                snapshot: &view,
                units: &units,
                viewer: Viewer::default(),
                seconds: 0.1,
                dt: 0.1,
                reduced_motion: false,
                bar_yaw: 0.,
            });
            let marked = presenter.combat_mark_work();
            // One environmental miss runs the authored ray path with no unit confirmation.
            view.tick += 1;
            view.events = vec![ZoneEvent::StrikeBegan {
                source: actor,
                family: WeaponFamily::Sword,
                variant: StrikeVariant::First,
                contact: 1,
                aim: Some(0),
            }];
            view.entities[0].facing = 16_384;
            presenter.push(&view, 0.15);
            view.tick += 1;
            view.events = vec![ZoneEvent::AttackPerformed {
                source: actor,
                target: None,
            }];
            presenter.push(&view, 0.16);
            let cold = presenter.combat_mark_work();
            view.tick += 1;
            view.events = vec![ZoneEvent::StrikeBegan {
                source: actor,
                family: WeaponFamily::Sword,
                variant: StrikeVariant::First,
                contact: 1,
                aim: Some(0),
            }];
            presenter.push(&view, 0.18);
            view.tick += 1;
            view.events = vec![ZoneEvent::AttackPerformed {
                source: actor,
                target: None,
            }];
            presenter.push(&view, 0.19);
            let warm = presenter.combat_mark_work();
            assert_eq!(warm.static_bodies_built, 0);
            assert_eq!(warm.terrain_samples_built, 0);
            let hit_count = usize::try_from(hits).unwrap();
            assert_eq!(marked.marks_visited, hit_count.min(32));
            sample(
                &[("hits", hit_count)],
                &[
                    ("box_samples", samples),
                    ("surface_queries", cold.surface_queries),
                    ("static_candidates_indexed", cold.static_candidates_indexed),
                    ("static_bodies_built", cold.static_bodies_built),
                    ("terrain_samples_built", cold.terrain_samples_built),
                    ("warm_static_bodies_built", warm.static_bodies_built),
                    ("marks_visited", marked.marks_visited),
                    ("draws", marked.draws),
                ],
            )
        })
        .collect()
}

/// The per-frame lookup of the body of water the camera is in (#1530): over the first `bodies`
/// of Greyhaven's water volumes, the most bodies and air pockets one frame tests, at an eye on
/// dry land (every body tested), under Stillwater, over the village brook and in the Sunken
/// Shrine's air pocket.
fn water_lookup() -> Vec<String> {
    use mmorpg_greyhaven::greyhaven_vale;
    use mmorpg_presentation::water::{LookupWork, bodies, body_at_counted};
    let content = greyhaven_vale::content();
    let all = bodies(content.waters());
    let lake = greyhaven_vale::stillwater_lake();
    let metres = |units: i32| units as f32 / 100.;
    let pocket = greyhaven_vale::shrine::AIR_POCKET;
    let eyes = [
        [0., 40., -400.],
        [
            metres(lake.centre[0]),
            metres(lake.surface) - 1.5,
            metres(lake.centre[1]),
        ],
        [-9., 1.7, 32.],
        std::array::from_fn(|axis| metres(pocket.min[axis] + pocket.max[axis]) / 2.),
    ];
    WATER_BODIES
        .into_iter()
        .map(|count| {
            assert!(
                all.len() >= count,
                "Greyhaven has {} water volumes",
                all.len()
            );
            let mut most = LookupWork::default();
            for eye in eyes {
                let mut work = LookupWork::default();
                let _ = body_at_counted(&all[..count], eye, &mut work);
                most.bodies_tested = most.bodies_tested.max(work.bodies_tested);
                most.pockets_tested = most.pockets_tested.max(work.pockets_tested);
            }
            let pockets = all[..count]
                .iter()
                .map(mmorpg_presentation::water::Body::air_pockets)
                .sum();
            sample(
                &[("bodies", count)],
                &[
                    ("bodies_tested", most.bodies_tested),
                    ("pockets_tested", most.pockets_tested),
                    ("air_pockets", pockets),
                ],
            )
        })
        .collect()
}

/// Prefixes of Greyhaven's water volumes `water_lookup` samples.
const WATER_BODIES: [usize; 3] = [8, 32, 80];

/// The ambient life over a walk (#1698): a camera at 6 m/s and 60 frames a second from
/// Barrowdown west through the woods and past Stillwater, `frames` long. It chooses the running
/// sites again only after moving [`ambient_life::RESELECT_METRES`], each time looking at every
/// site once; at most [`ambient_life::MAX_ACTIVE_SITES`] run, so as many emitters change.
fn ambient_life_walk(scenery: &mmorpg_scenery::Scenery) -> Vec<String> {
    use mmorpg_presentation::ambient_life::{self, AmbientLife, RESELECT_METRES};
    let placements = mmorpg_presentation::nature::placements(scenery);
    let water: Vec<_> = scenery
        .water
        .iter()
        .map(|water| {
            let metres = |units: i32| units as f32 / 100.;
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
    let life = AmbientLife::derive(&placements, &water).with_sites(ambient_life::greyhaven_sites());
    [256, 1024, 4096]
        .into_iter()
        .map(|frames| {
            let (mut reselections, mut most_running, mut most_changes, mut most_scanned) =
                (0, 0, 0, 0);
            let mut last: Option<[f32; 3]> = None;
            let mut running: Vec<u32> = Vec::new();
            let mut near = Vec::new();
            for frame in 0..frames {
                let eye = [520. - 0.1 * frame as f32, 12., 640. - 0.05 * frame as f32];
                if last.is_some_and(|last| {
                    (eye[0] - last[0]).hypot(eye[2] - last[2]) < RESELECT_METRES
                }) {
                    continue;
                }
                last = Some(eye);
                reselections += 1;
                most_scanned = most_scanned.max(life.near(eye, &mut near));
                let changes = near.iter().filter(|site| !running.contains(site)).count()
                    + running.iter().filter(|site| !near.contains(site)).count();
                most_changes = most_changes.max(changes);
                running.clone_from(&near);
                most_running = most_running.max(running.len());
            }
            sample(
                &[("frames", frames)],
                &[
                    ("reselections", reselections),
                    ("largest_running_sites", most_running),
                    ("largest_reselection_emitter_changes", most_changes),
                    ("sites_scanned_per_reselection", most_scanned),
                ],
            )
        })
        .collect()
}

/// The two-handed grip fit (#1718) of `holders` figures each holding a great weapon in both
/// hands in one frame: each holder's off-hand arm is fitted once, over a hold out of the clip's
/// reach (the off hand slides along the haft) and the trunk in the arm's way.
fn offhand_grips() -> Vec<String> {
    use mmorpg_presentation::units::grip::{GripWork, offhand_fit_counted, trunk};
    use mmorpg_presentation::units::kit::{Frame, IQ, qa};
    [1, 8, 32]
        .into_iter()
        .map(|holders| {
            let (mut most, mut arms) = (GripWork::default(), 0);
            for holder in 0..holders {
                let lean = f64::from(holder as u32) * 0.05;
                let frames = [
                    Frame {
                        p: [0.05, 1.45, 0.],
                        q: IQ,
                    },
                    Frame {
                        p: [0.19, 1.41, 0.],
                        q: IQ,
                    },
                    Frame {
                        p: [0.25, 1.15, -0.05],
                        q: IQ,
                    },
                    Frame {
                        p: [0.30, 0.90, 0.],
                        q: IQ,
                    },
                ];
                let held = Frame {
                    p: [-0.25, 1.0, 0.3],
                    q: qa(0, -0.6 - lean),
                };
                let socket = Frame {
                    p: [0.0365, 0.0839, -0.0043],
                    q: qa(2, 0.4),
                };
                let body = trunk([[0., 0.91, -0.06], [0., 1.27, -0.04], [0., 1.48, -0.02]]);
                let mut work = GripWork::default();
                let _ = offhand_fit_counted(
                    frames,
                    held,
                    [0., -0.22, 0.],
                    socket,
                    &body,
                    1.,
                    &mut work,
                );
                most.reach_checks = most.reach_checks.max(work.reach_checks);
                most.candidate_arms = most.candidate_arms.max(work.candidate_arms);
                arms += work.candidate_arms;
            }
            sample(
                &[("holders", holders)],
                &[
                    ("largest_fit_reach_checks", most.reach_checks),
                    ("largest_fit_candidate_arms", most.candidate_arms),
                    ("candidate_arms", arms),
                ],
            )
        })
        .collect()
}

/// The book clearing (#1718 slice 2b) of `holders` figures each resting a book on a relaxed
/// left hand that hangs into its hip, in one frame: each holder's arm is cleared once, the book
/// its 48 sampled vertices.
/// The load graph's tracker (#1810): `reports` state reports over the Outpost spawn's WebGL 2
/// plan, then one overlay summary. A summary visits every node a fixed number of times however
/// many reports came before; the timeline keeps at most `EVENT_CAPACITY` of them.
fn load_graph_tracking(scenery: &mmorpg_scenery::Scenery) -> Vec<String> {
    use mmorpg_presentation::load_graph::{Client, Closures, LoadTracker, NodeState, ZoneArt};
    let art = ZoneArt::greyhaven(scenery);
    let spawn = art
        .areas
        .iter()
        .find(|area| area.name == "Greyhaven Outpost")
        .map(|area| area.id);
    let plan = art.plan(Client::WebGl2, &[], spawn, Closures::new());
    [64, 512, 4_096, 16_384]
        .into_iter()
        .map(|reports| {
            let mut tracker = LoadTracker::new("work", plan.clone());
            for at in 0..reports {
                let node = &plan.nodes()[at % plan.nodes().len()];
                tracker.report(&node.id, NodeState::Warmed, at as f64, 0);
            }
            let before = tracker.work().summary_visits;
            let _ = tracker.summary();
            let work = tracker.work();
            sample(
                &[("reports", reports)],
                &[
                    ("plan_nodes", plan.nodes().len()),
                    (
                        "summary_node_visits",
                        usize::try_from(work.summary_visits - before).unwrap_or(usize::MAX),
                    ),
                    (
                        "events_kept",
                        usize::try_from(work.events_kept).unwrap_or(usize::MAX),
                    ),
                ],
            )
        })
        .collect()
}

fn book_clears() -> Vec<String> {
    use mmorpg_presentation::units::kit::{Frame, IQ};
    use mmorpg_presentation::units::surface::{body, clear_fit_counted};
    [1, 8, 32]
        .into_iter()
        .map(|holders| {
            let (mut most, mut all) = (0, 0);
            for holder in 0..holders {
                let hand_x = 0.18 + f64::from(holder as u32) * 0.001;
                let frames = [
                    Frame {
                        p: [0.05, 1.45, 0.],
                        q: IQ,
                    },
                    Frame {
                        p: [0.19, 1.41, 0.],
                        q: IQ,
                    },
                    Frame {
                        p: [hand_x - 0.02, 1.15, 0.],
                        q: IQ,
                    },
                    Frame {
                        p: [hand_x, 0.92, 0.],
                        q: IQ,
                    },
                ];
                let book: Vec<[f64; 3]> = (0..48)
                    .map(|i| {
                        let (u, v) = (f64::from(i % 8) / 7., f64::from(i / 8) / 5.);
                        [hand_x - 0.03 + 0.05 * u, 0.92 - 0.2 * v, -0.1 + 0.2 * u]
                    })
                    .collect();
                let surface = body([
                    [0., 0.9, 0.],
                    [0., 1.25, 0.],
                    [0., 1.45, 0.],
                    [0.09, 0.9, 0.],
                    [0.09, 0.5, 0.],
                    [-0.09, 0.9, 0.],
                    [-0.09, 0.5, 0.],
                ]);
                let mut tests = 0;
                let _ = clear_fit_counted(frames, &book, &surface, 1., &mut tests);
                most = most.max(tests);
                all += tests;
            }
            sample(
                &[("holders", holders)],
                &[("largest_fit_vertex_tests", most), ("vertex_tests", all)],
            )
        })
        .collect()
}

/// The grass field's tiles (#1760, `grass::FieldStream`) round an eye walking `metres` east from the
/// hub at a run (0.1 m a frame) after a first frame there: the tiles a frame measures, builds (and
/// their lattice samples) and keeps. The first frame builds every tile within reach at once.
fn grass_walk(scene: &StaticScene, scenery: &mmorpg_scenery::Scenery) -> Vec<String> {
    use mmorpg_presentation::grass::{FieldStream, Grass};
    let grass = Grass::new(scene, scenery);
    [128, 512, 2048]
        .into_iter()
        .map(|metres| {
            let mut stream = FieldStream::default();
            stream.update(&grass, [0., 2., 20.]);
            let first = stream.work;
            let (mut built, mut samples, mut considered, mut resident, mut listed) =
                (0, 0, 0, 0, 0);
            for frame in 1..=metres * 10 {
                stream.update(&grass, [frame as f64 * 0.1, 2., 20.]);
                let work = stream.work;
                built = built.max(work.tiles_built);
                samples = samples.max(work.samples_built);
                considered = considered.max(work.tiles_considered);
                resident = resident.max(work.resident);
                listed = listed.max(work.listed);
            }
            sample(
                &[("metres", metres)],
                &[
                    ("first_frame_tiles_built", first.tiles_built),
                    ("largest_frame_tiles_built", built),
                    ("largest_frame_samples_built", samples),
                    ("tiles_considered", considered),
                    ("largest_resident_tiles", resident),
                    ("largest_listed_tiles", listed),
                ],
            )
        })
        .collect()
}

fn main() {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let scene = StaticScene::new(&greyhaven_vale_scenery());
    if std::env::args().any(|arg| arg == "--report") {
        report(&scene);
        return;
    }
    let mut camera = Vec::new();
    for (frames, orbit) in [(64, 4), (128, 4), (256, 4), (128, 2), (128, 8)] {
        let work = camera_only(&scene, orbit as f64, frames);
        camera.push(sample(
            &[("frames", frames), ("orbit_metres", orbit)],
            &[
                ("static_builds", work.builds()),
                ("static_evictions", work.evictions),
                ("uploaded_bytes", work.uploaded_bytes),
                ("largest_frame_draws", work.largest_frame_draws),
            ],
        ));
    }
    let walk: Vec<_> = [128, 256, 512]
        .into_iter()
        .map(|metres| {
            let work = region_walk(&scene, metres);
            sample(
                &[("metres", metres)],
                &[("largest_frame_builds", work.largest_frame_builds)],
            )
        })
        .collect();
    let unit_frames: Vec<_> = [8, 16, 32, 64]
        .into_iter()
        .map(|characters| {
            let work = crowd(characters, 1, LAP_FRAMES);
            sample(
                &[("characters", characters)],
                &[
                    ("unit_draws", work.unit_draws),
                    ("geometry_uploads", work.geometry_uploads),
                ],
            )
        })
        .collect();
    let dress: Vec<_> = [(8, 2), (16, 2), (32, 2), (64, 2), (32, 1), (32, 4)]
        .into_iter()
        .map(|(characters, looks)| {
            let work = garment_dress(characters, looks);
            sample(
                &[("characters", characters), ("looks", looks)],
                &[
                    ("merges", work.merges),
                    ("cache_hits", work.hits),
                    ("garment_draws", work.draws),
                    ("draws_per_character", work.most_draws),
                    ("merged_vertices", work.vertices),
                ],
            )
        })
        .collect();
    // The static scene's batching over Greyhaven's first `props` props (#855).
    let scenery = greyhaven_vale_scenery();
    let batching: Vec<_> = [1_000, 4_000, 16_000]
        .into_iter()
        .map(|props| {
            let mut part = scenery.clone();
            part.props.truncate(props);
            let work = StaticScene::batch_work(&part);
            sample(
                &[("props", props)],
                &[
                    ("extra_batch_names", work.names - work.batches),
                    ("failed_geometry_comparisons", work.failed_comparisons),
                ],
            )
        })
        .collect();
    let operations = [
        ("ambient-life-frame", ambient_life_walk(&scenery)),
        ("water-body-lookup", water_lookup()),
        ("camera-only-frames", camera),
        ("region-walk", walk),
        ("unit-frame", unit_frames),
        ("garment-dress", dress),
        ("static-scene-batching", batching),
        ("draw-training-guides", training_guides()),
        ("combat-mark-frame", combat_marks()),
        ("offhand-grip-fit", offhand_grips()),
        ("book-clear-fit", book_clears()),
        ("grass-field-stream", grass_walk(&scene, &scenery)),
        ("load-graph-tracking", load_graph_tracking(&scenery)),
    ]
    .into_iter()
    .map(|(id, samples)| format!("{{\"id\":\"{id}\",\"samples\":[{}]}}", samples.join(",")))
    .collect::<Vec<_>>()
    .join(",");
    println!("{{\"operations\":[{operations}]}}");
}
