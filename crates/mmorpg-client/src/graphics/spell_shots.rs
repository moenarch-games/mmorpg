//! Review evidence of the spell effects (G13b): each spell, telegraph and hit staged as the
//! projections and events a zone sends, drawn at the game camera's distance at 60 Hz, a few
//! frames of each saved as `<scene>-<seconds>.png` in `MMORPG_SPELL_SHOTS`.
//! `MMORPG_SPELL_ONLY` keeps the scenes whose name contains one of its comma-separated parts.
//! `MMORPG_SPELL_BENCH=<frames>` times the `battle` scene, every effect at once, instead.
use super::{offscreen, texture_pixels};
use crate::{camera::CameraView, presentation::Presentation, world::WorldScene};
use mmorpg_core::{
    AbilityId, AuraKind, AuraView, CreatureId, EntityFlags, EntityKind, EntityRef, EntitySnapshot,
    PlayerClass, ProjectileKind, ProjectileView, StrikeHeight, ZoneEvent, ZoneId, ZoneSimulation,
    ZoneSnapshot, ability::ids,
};
use mmorpg_greyhaven::greyhaven_vale::{self, units::templates};
use mmorpg_scenery::greyhaven_vale_scenery;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const ME: EntityRef = EntityRef::Player(1);
const FOE: EntityRef = EntityRef::Creature(CreatureId::new(900));
const SECOND: EntityRef = EntityRef::Creature(CreatureId::new(901));
const THIRD: EntityRef = EntityRef::Creature(CreatureId::new(902));
/// Where the caster stands on the Southmeadow and where its enemies do, in units; it faces them.
const HOME: [i32; 2] = [9_400, 16_600];
const FOES: [[i32; 2]; 3] = [[9_400, 15_950], [9_160, 15_820], [9_630, 15_780]];
/// Facing -Z.
const AHEAD: u16 = 32_768;

/// What a scene's tick may change of its projection.
type Script = Box<dyn Fn(u64, &mut ZoneSnapshot, &dyn Fn(i32, i32) -> i32)>;

struct Scene {
    name: &'static str,
    class: PlayerClass,
    hour: f32,
    shots: &'static [f64],
    script: Script,
}

fn scene(
    name: &'static str,
    class: PlayerClass,
    shots: &'static [f64],
    script: impl Fn(u64, &mut ZoneSnapshot, &dyn Fn(i32, i32) -> i32) + 'static,
) -> Scene {
    Scene {
        name,
        class,
        hour: 15.,
        shots,
        script: Box::new(script),
    }
}

fn used(id: u32, target: Option<EntityRef>) -> ZoneEvent {
    ZoneEvent::AbilityUsed {
        source: ME,
        target,
        ability: AbilityId::new(id),
    }
}

fn hurt(target: EntityRef) -> ZoneEvent {
    ZoneEvent::DamageDealt {
        source: ME,
        target,
        amount: 12,
        critical: false,
    }
}

fn aura(ability: AbilityId, kind: AuraKind) -> AuraView {
    AuraView {
        ability,
        kind,
        remaining: 600,
        amount: 20,
    }
}

/// Seconds into a scene its first event falls, so the figures have settled.
const LEAD: u64 = 30;

/// A shot of `kind` from the caster to the first enemy over `ticks`, then the hit.
fn flight(id: u32, kind: ProjectileKind, ticks: u64) -> Script {
    Box::new(move |tick, s, ground| {
        if tick == LEAD {
            s.events.push(used(id, None));
        }
        if (LEAD..LEAD + ticks).contains(&tick) {
            #[allow(clippy::cast_precision_loss)]
            let t = (tick - LEAD) as f64 / ticks as f64;
            #[allow(clippy::cast_possible_truncation)]
            let at = [0, 1].map(|k| {
                (f64::from(HOME[k]) + f64::from(FOES[0][k] - HOME[k]) * (0.1 + 0.85 * t)) as i32
            });
            let y = [HOME, FOES[0]].map(|p| f64::from(ground(p[0], p[1])) + 125.);
            #[allow(clippy::cast_possible_truncation)]
            s.projectiles.push(ProjectileView {
                id: 7,
                kind,
                position: [at[0], (y[0] + (y[1] - y[0]) * t) as i32, at[1]],
                yaw: AHEAD,
                pitch: 0,
                stuck: false,
                burst: false,
            });
        }
        if tick == LEAD + ticks {
            s.events.push(hurt(FOE));
        }
    })
}

/// A thrown `kind` lying burst on the ground for `ticks`, launched by ability `id`.
fn burst(id: u32, kind: ProjectileKind, ticks: u64) -> Script {
    Box::new(move |tick, s, ground| {
        if tick == 10 {
            s.events.push(used(id, None));
        }
        if (10..LEAD + ticks).contains(&tick) {
            let [x, z] = FOES[0];
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            let z = if tick < LEAD {
                HOME[1] + ((z - HOME[1]) as f32 * (tick - 10) as f32 / (LEAD - 10) as f32) as i32
            } else {
                z
            };
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            let up = if tick < LEAD {
                (120. * (1. - (tick - 10) as f32 / 20.) + 60.) as i32
            } else {
                0
            };
            s.projectiles.push(ProjectileView {
                id: 9,
                kind,
                position: [x, ground(x, z) + up, z],
                yaw: AHEAD,
                pitch: 0,
                stuck: false,
                burst: tick >= LEAD,
            });
        }
        if tick == LEAD {
            s.events.extend([hurt(FOE), hurt(SECOND)]);
        }
    })
}

/// A creature special of `id` winding up on the first enemy for `ticks`, then resolving.
fn telegraph(id: u32, ticks: u16) -> Script {
    Box::new(move |tick, s, _| {
        let ability = AbilityId::new(id);
        if tick == LEAD {
            s.events.push(ZoneEvent::CastStarted {
                source: FOE,
                target: Some(ME),
                ability,
                ticks,
            });
        }
        if tick == LEAD + u64::from(ticks) {
            s.events.push(ZoneEvent::AbilityUsed {
                source: FOE,
                target: Some(ME),
                ability,
            });
        }
    })
}

/// An aura of the viewer from the lead to `until` seconds.
fn ward(id: AbilityId, until: u64) -> Script {
    Box::new(move |tick, s, _| {
        if tick == LEAD {
            s.events.push(used(id.get(), None));
        }
        if (LEAD..until).contains(&tick) {
            s.auras.push(aura(id, AuraKind::Absorb));
        }
        if tick == LEAD + 40 {
            s.events.push(ZoneEvent::Absorbed {
                source: FOE,
                target: ME,
                amount: 8,
            });
        }
    })
}

/// `id`'s aura put on the first enemy for five seconds, lifted at `until`.
fn condition(id: AbilityId, until: u64) -> Script {
    Box::new(move |tick, s, _| {
        if tick == LEAD {
            s.events.push(used(id.get(), Some(FOE)));
            s.events.push(ZoneEvent::AuraApplied {
                source: ME,
                target: FOE,
                ability: id,
                ticks: 300,
            });
        }
        if tick == until {
            s.events.push(ZoneEvent::AuraRemoved {
                source: ME,
                target: FOE,
                ability: id,
            });
        }
    })
}

/// A channel of `id` for `ticks`, hurting the first enemy every half second.
fn channel(id: AbilityId, ticks: u16) -> Script {
    Box::new(move |tick, s, _| {
        if tick == LEAD {
            s.events.push(ZoneEvent::CastStarted {
                source: ME,
                target: Some(FOE),
                ability: id,
                ticks,
            });
        }
        if (LEAD..LEAD + u64::from(ticks)).contains(&tick) {
            s.viewer.target = Some(FOE);
            s.viewer.cast = Some(mmorpg_core::CastView {
                ability: id,
                elapsed: u16::try_from(tick - LEAD).unwrap(),
                total: ticks,
                channel: true,
            });
            if (tick - LEAD) % 30 == 15 {
                s.events.push(hurt(FOE));
            }
        }
    })
}

/// An instant of `id` at `target` that hurts `victims`.
fn instant(id: u32, target: Option<EntityRef>, victims: &'static [EntityRef]) -> Script {
    Box::new(move |tick, s, _| {
        if tick == LEAD {
            s.events.push(used(id, target));
            s.events.extend(victims.iter().map(|&unit| hurt(unit)));
        }
    })
}

/// A heroic leap: reported as it starts, and as it lands on the first enemy.
fn leap() -> Script {
    Box::new(|tick, s, _| {
        if tick == 5 || tick == LEAD {
            s.events.push(used(51, None));
        }
        if tick == LEAD {
            s.events.push(hurt(FOE));
        }
    })
}

fn scenes() -> Vec<Scene> {
    use PlayerClass::{Arcanist, Cleric, Druid, Necromancer, Ranger, Rogue, Warden};
    let all: &'static [EntityRef] = &[FOE, SECOND, THIRD];
    let staged = |name, class, shots, script: Script| Scene {
        name,
        class,
        hour: 15.,
        shots,
        script,
    };
    const BURST: &[f64] = &[0.03, 0.12, 0.3, 0.6, 1.];
    const FLIGHT: &[f64] = &[0.05, 0.25, 0.4, 0.47, 0.6, 0.9];
    const LONG: &[f64] = &[0.1, 0.5, 1., 1.6, 2.3, 2.8];
    let mut scenes = vec![
        staged(
            "fire-bolt",
            Arcanist,
            FLIGHT,
            flight(9, ProjectileKind::Missile, 24),
        ),
        staged("fire-blast", Arcanist, BURST, instant(16, Some(FOE), all)),
        staged("inferno", Arcanist, BURST, instant(83, Some(FOE), all)),
        staged("flamestrike", Arcanist, BURST, instant(84, None, all)),
        staged("flame-wave", Arcanist, BURST, instant(73, None, &[FOE])),
        staged("frost-nova", Arcanist, BURST, instant(10, None, &[FOE])),
        staged("frost-breath", Arcanist, BURST, instant(21, None, &[FOE])),
        staged("frozen", Arcanist, LONG, condition(ids::FROST_NOVA, 160)),
        staged("blizzard", Arcanist, LONG, channel(ids::BLIZZARD, 150)),
        staged(
            "lightning-beam",
            Arcanist,
            &[0.05, 0.3, 1.],
            channel(ids::LIGHTNING_BEAM, 90),
        ),
        staged(
            "chain-lightning",
            Arcanist,
            &[0.03, 0.12, 0.25, 0.4],
            instant(23, Some(FOE), all),
        ),
        staged(
            "arcane-barrier",
            Arcanist,
            LONG,
            ward(ids::ARCANE_BARRIER, 160),
        ),
        staged("blink", Arcanist, BURST, instant(53, None, &[])),
        staged(
            "smite",
            Cleric,
            FLIGHT,
            flight(34, ProjectileKind::Holy, 24),
        ),
        staged(
            "holy-beam",
            Cleric,
            &[0.05, 0.3, 1.],
            channel(ids::HOLY_BEAM, 90),
        ),
        staged("reckoning", Cleric, BURST, instant(56, Some(FOE), &[FOE])),
        staged("divine-shield", Cleric, LONG, ward(ids::DIVINE_SHIELD, 160)),
        staged(
            "wrath",
            Druid,
            FLIGHT,
            flight(38, ProjectileKind::Nature, 24),
        ),
        staged("roots", Druid, LONG, condition(ids::ENTANGLING_ROOTS, 160)),
        staged("barkskin", Druid, LONG, ward(ids::BARKSKIN, 160)),
        staged(
            "shadow-bolt",
            Necromancer,
            FLIGHT,
            flight(26, ProjectileKind::Shadow, 24),
        ),
        staged(
            "corruption",
            Necromancer,
            LONG,
            condition(ids::CORRUPTION, 160),
        ),
        staged(
            "drain-life",
            Necromancer,
            &[0.1, 0.5, 1.],
            channel(ids::DRAIN_LIFE, 90),
        ),
        staged(
            "bone-shield",
            Necromancer,
            LONG,
            ward(ids::BONE_SHIELD, 160),
        ),
        staged(
            "corpse-burst",
            Necromancer,
            BURST,
            instant(55, Some(FOE), all),
        ),
        staged("raise-skeleton", Necromancer, BURST, instant(45, None, &[])),
        staged("poison", Rogue, LONG, condition(ids::POISONED_BLADE, 160)),
        staged(
            "venom-flask",
            Rogue,
            BURST,
            burst(43, ProjectileKind::Flask, 18),
        ),
        staged(
            "blasting-bomb",
            Rogue,
            BURST,
            burst(44, ProjectileKind::Bomb, 18),
        ),
        staged(
            "smoke-bomb",
            Rogue,
            LONG,
            burst(61, ProjectileKind::Smoke, 240),
        ),
        staged(
            "firepot",
            Ranger,
            BURST,
            burst(82, ProjectileKind::Flask, 18),
        ),
        staged("heroic-leap", Warden, BURST, leap()),
        staged("earthsplitter", Warden, BURST, instant(78, None, &[FOE])),
        staged("rallying-cry", Warden, BURST, instant(3, None, &[])),
        staged("rapid-fire", Ranger, BURST, instant(8, None, &[])),
        staged("sword-hit", Warden, BURST, instant(0, None, &[FOE])),
        staged("ogre-stomp", Warden, LONG, telegraph(18, 120)),
        staged("overhead-smash", Warden, LONG, telegraph(25, 120)),
        staged("last-command", Warden, LONG, telegraph(48, 150)),
    ];
    scenes.push(scene("heal", Cleric, BURST, |tick, s, _| {
        if tick == LEAD {
            s.events.push(used(35, Some(ME)));
            s.events.push(ZoneEvent::Healed {
                source: ME,
                target: ME,
                ability: AbilityId::new(35),
                amount: 20,
            });
        }
    }));
    scenes.push(scene("block", Warden, BURST, |tick, s, _| {
        if tick == LEAD {
            s.events.push(ZoneEvent::Blocked {
                source: FOE,
                target: ME,
                lane: StrikeHeight::Middle,
                amount: 9,
            });
        }
    }));
    scenes.push(scene("foe-ring", Warden, LONG, |tick, s, ground| {
        let index = s.entities.iter().position(|e| e.entity() == FOE).unwrap();
        #[allow(clippy::cast_possible_truncation)]
        if (LEAD..LEAD + 120).contains(&tick) {
            let [x, z] = [FOES[0][0], FOES[0][1] + 220];
            s.foe_poses.push(mmorpg_core::FoePose {
                index: index as u8,
                kind: 0,
                half_height: 90,
                alive: true,
                motion: mmorpg_core::FoeMotion::Humanoid {
                    crossbow: false,
                    angles: [0; mmorpg_core::sim_fight::figure::CHANNELS],
                    ring: Some((
                        [x, ground(x, z), z],
                        250,
                        ((tick - LEAD) * 65_535 / 120) as u16,
                    )),
                },
            });
        }
    }));
    let mut night = scene("fire-bolt-night", Arcanist, FLIGHT, |_, _, _| {});
    night.script = flight(9, ProjectileKind::Missile, 24);
    night.hour = 23.;
    scenes.push(night);
    let mut night = scene("inferno-night", Arcanist, BURST, |_, _, _| {});
    night.script = instant(83, Some(FOE), all);
    night.hour = 23.;
    scenes.push(night);
    scenes.push(battle());
    scenes
}

/// Many spells at once, over and over: the frame-time scene.
fn battle() -> Scene {
    let parts: Vec<Script> = vec![
        flight(9, ProjectileKind::Missile, 24),
        instant(83, Some(FOE), &[FOE, SECOND, THIRD]),
        instant(10, None, &[FOE]),
        instant(21, None, &[SECOND]),
        condition(ids::CORRUPTION, 130),
        condition(ids::ENTANGLING_ROOTS, 130),
        channel(ids::BLIZZARD, 90),
        burst(44, ProjectileKind::Bomb, 18),
        telegraph(48, 90),
        ward(ids::ARCANE_BARRIER, 130),
        instant(23, Some(FOE), &[FOE, SECOND, THIRD]),
    ];
    scene(
        "battle",
        PlayerClass::Arcanist,
        &[0.1, 0.6, 1.4],
        move |tick, s, ground| {
            for part in &parts {
                part(tick % 150, s, ground);
            }
        },
    )
}

#[test]
#[ignore = "requires a GPU; manual effect evidence"]
#[allow(clippy::too_many_lines)]
fn spell_shots() {
    let Some(directory) = std::env::var_os("MMORPG_SPELL_SHOTS").map(std::path::PathBuf::from)
    else {
        return;
    };
    std::fs::create_dir_all(&directory).unwrap();
    let only = std::env::var("MMORPG_SPELL_ONLY").unwrap_or_default();
    let bench: usize = std::env::var("MMORPG_SPELL_BENCH")
        .ok()
        .and_then(|frames| frames.parse().ok())
        .unwrap_or(0);
    let content = greyhaven_vale::content();
    let terrain = greyhaven_vale::terrain();
    let ground = |x: i32, z: i32| terrain.height_at(x, z);
    let scenery = greyhaven_vale_scenery();
    let world = WorldScene::new(&scenery);
    let metres = |[x, z]: [i32; 2], up: f32| {
        #[allow(clippy::cast_precision_loss)]
        [
            x as f32 / 100.,
            ground(x, z) as f32 / 100. + up,
            z as f32 / 100.,
        ]
    };
    // Over the caster's shoulder, as the orbit camera frames a fight.
    let home = metres(HOME, 0.);
    let view = CameraView {
        field_of_view_degrees: 60.,
        eye: [home[0] + 1.6, home[1] + 3.4, home[2] + 5.4],
        target: [home[0] - 0.2, home[1] + 0.6, home[2] - 4.4],
    };
    let size = [1280, 720];
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let (mut renderer, texture) = offscreen(size).await.unwrap();
        let target = texture.create_view(&Default::default());
        let mut clock = 0_f64;
        for scene in scenes() {
            let wanted = if bench > 0 {
                scene.name == "battle"
            } else {
                only.is_empty() || only.split(',').any(|part| scene.name.contains(part))
            };
            if !wanted {
                continue;
            }
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            let choose = mmorpg_core::ZoneCommand::ChooseClass {
                class: scene.class.code(),
                sex: 1,
            };
            zone.apply_command(1, 1, choose).unwrap();
            zone.advance_tick().unwrap();
            let mut base = zone.snapshot_for_player(1).unwrap();
            base.events.clear();
            base.foe_poses.clear();
            base.fight_poses.clear();
            base.entities.retain(|record| record.entity() == ME);
            base.entities[0].position = [HOME[0], ground(HOME[0], HOME[1]) + 90, HOME[1]];
            base.entities[0].facing = AHEAD;
            let foe = if scene.name == "ogre-stomp" {
                templates::HILL_OGRE
            } else {
                templates::REDBRAND_BANDIT
            };
            for (id, at) in (900..).zip(FOES) {
                let template = content.creature_template(foe).unwrap();
                base.entities.push(EntitySnapshot {
                    kind: EntityKind::Creature,
                    id,
                    appearance: template.id.get(),
                    position: [at[0], ground(at[0], at[1]) + template.half_extents[1], at[1]],
                    velocity: [0; 3],
                    facing: 0,
                    level: 3,
                    health_percent: 80,
                    flags: EntityFlags {
                        attackable: true,
                        hostile: true,
                        in_combat: true,
                        ..EntityFlags::default()
                    },
                });
            }
            let start = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
            let tick_time = Duration::from_secs(1) / u32::from(mmorpg_core::TICK_HZ);
            let shots: Vec<u64> = scene
                .shots
                .iter()
                .map(|at| {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let tick = (at * 60.).round() as u64;
                    LEAD + tick
                })
                .collect();
            let last = if bench > 0 { bench as u64 } else { shots[shots.len() - 1] };
            let mut spent = Vec::new();
            // A second of nothing first, so what the last scene left has gone.
            for step in 0..=last + 90 {
                let mut snapshot = base.clone();
                snapshot.tick = 10 + step;
                if let Some(tick) = step.checked_sub(90) {
                    (scene.script)(tick, &mut snapshot, &ground);
                }
                let now = start + tick_time * u32::try_from(step).unwrap();
                let began = Instant::now();
                presentation.push(snapshot, now).unwrap();
                let mut frame = presentation.frame(&world, now, view);
                clock += 1. / 60.;
                frame.particle_seconds = clock;
                frame.lighting.set_hour(scene.hour);
                renderer.render(&target, &frame, view, None).unwrap();
                if bench > 0 {
                    renderer
                        .device
                        .poll(wgpu::PollType::Wait {
                            submission_index: None,
                            timeout: Some(Duration::from_secs(10)),
                        })
                        .unwrap();
                    if step > 240 {
                        spent.push(began.elapsed().as_secs_f64() * 1e3);
                    }
                    continue;
                }
                let Some(tick) = step.checked_sub(90) else {
                    continue;
                };
                if let Some(at) = shots.iter().position(|&shot| shot == tick) {
                    let pixels =
                        texture_pixels(&renderer, &texture, size, Duration::from_secs(30)).unwrap();
                    let path = directory.join(format!("{}-{:.2}.png", scene.name, scene.shots[at]));
                    image::save_buffer(
                        &path,
                        &pixels,
                        size[0],
                        size[1],
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
            if bench > 0 {
                spent.sort_by(f64::total_cmp);
                let at = |share: f64| {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
                    let index = ((spent.len() - 1) as f64 * share) as usize;
                    spent[index]
                };
                println!(
                    "battle, frame and its GPU work, ms: median {:.2}, p95 {:.2}, max {:.2} over {} frames",
                    at(0.5), at(0.95), at(1.), spent.len()
                );
            } else {
                println!("shot {}", scene.name);
            }
        }
    });
}
