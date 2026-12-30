use super::*;
use mmorpg_core::{
    ZoneCommand, ZoneId, ZoneSimulation,
    training::{Control, Range},
};
use mmorpg_greyhaven::greyhaven_vale;

fn along(yaw: u16, pitch: i16) -> mmorpg_core::FightAim {
    mmorpg_core::FightAim { yaw, pitch }
}

#[test]
fn yard_blades_leave_surface_marks_only_on_contacts() {
    let content = greyhaven_vale::content();
    let scenery = mmorpg_scenery::greyhaven_vale_scenery();
    for (index, dummy) in content.training_yard().unwrap().dummies.iter().enumerate() {
        let zone_id = ZoneId::new(1);
        let mut host = ZoneSimulation::with_content(zone_id, content.clone()).unwrap();
        host.add_player(1).unwrap();
        host.apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 0 })
            .unwrap();
        host.advance_tick().unwrap();
        let mut state = host.snapshot().unwrap();
        let [x, z] = dummy.position;
        state.players[0].position = [(x + 125) as f32, 90., z as f32];
        state.players[0].facing = 49_152;
        let mut host = ZoneSimulation::from_snapshot(state, content.clone()).unwrap();
        let start = host.snapshot_for_player(1).unwrap();
        let mut practice = Range::new(&start, content.clone()).unwrap();
        let mut marks = Marks::default();
        let mut equipment = start.equipment;
        let mut frames = vec![start];
        let mut advance =
            |practice: &mut Range, marks: &mut Marks, frames: &mut Vec<ZoneSnapshot>, ticks| {
                let mut last = None;
                for _ in 0..ticks {
                    host.advance_tick().unwrap();
                    let mut snapshot = host.snapshot_for_player(1).unwrap();
                    practice.present(&mut snapshot, true).unwrap();
                    equipment = snapshot.equipment.or(equipment);
                    marks.observe(
                        &snapshot,
                        &content,
                        &scenery,
                        equipment,
                        snapshot.tick as f64 / 60.,
                    );
                    frames.push(snapshot.clone());
                    last = Some(snapshot);
                }
                last.unwrap()
            };
        let target = EntityRef::Creature(dummy.id);
        for command in along(16_384, 0).basic_attack() {
            practice.submit(command).unwrap();
        }
        advance(&mut practice, &mut marks, &mut frames, 60);
        assert!(
            marks.marks.is_empty(),
            "the away swing did not touch a surface: {:?}",
            marks
                .marks
                .iter()
                .map(|m| (m.surface, m.frame.p, m.born))
                .collect::<Vec<_>>()
        );
        if index == 0 {
            evidence("miss", &frames, None);
        }
        // The combo sweeps up from below: it meets the tall dummy on its pole and the armoured one
        // under its plates.
        let expected = [Surface::Straw, Surface::Wood, Surface::Straw][index];
        let aim = along(49_152, 2_000);
        let press = mmorpg_core::FightInput::Basic;
        practice
            .submit(ZoneCommand::Fight { input: press, aim })
            .unwrap();
        let mut landed = false;
        for _ in 0..5 {
            let result = advance(&mut practice, &mut marks, &mut frames, 60);
            landed |= result.viewer.training.unwrap().log.iter().any(|entry| {
                use mmorpg_core::training::Outcome;
                matches!(
                    entry.outcome,
                    Outcome::Hit | Outcome::Critical | Outcome::Block
                )
            });
            if marks.marks.iter().any(|mark| {
                mark.attached
                    .is_some_and(|attached| attached.target == target)
                    && mark.surface == expected
            }) {
                break;
            }
        }
        assert!(landed, "{index} landed no basic strikes");
        let hit = marks
            .marks
            .iter()
            .find(|mark| {
                mark.attached
                    .is_some_and(|attached| attached.target == target)
                    && mark.surface == expected
            })
            .unwrap_or_else(|| panic!("no mark for {}", dummy.id.get()));
        assert_eq!(hit.attached.unwrap().target, target);
        assert!(length(hit.frame.p) < 1.4);
        let record = frames
            .last()
            .unwrap()
            .entities
            .iter()
            .find(|e| e.entity() == target)
            .unwrap();
        let world_normal = qr(qa(1, yaw(record.facing)), qr(hit.frame.q, [0., 0., 1.]));
        assert!(world_normal[1].abs() < 0.2, "{world_normal:?}");
        let y = hit.attached.unwrap().last_position[1] + hit.frame.p[1];
        // Where the zone says the blade first met each.
        assert!(
            ([0.55..0.7, 0.4..0.6, 0.7..0.95][index]).contains(&y),
            "{y}"
        );
        let normal = qr(hit.frame.q, [0., 0., 1.]);
        let tangent = qr(hit.frame.q, [1., 0., 0.]);
        assert!(dot(normal, tangent).abs() < 0.0001);
        assert!(tangent[1].abs() < 0.95);
        let captured = frames
            .iter()
            .take_while(|frame| frame.tick as f64 / 60. <= hit.born)
            .cloned()
            .collect::<Vec<_>>();
        evidence(
            ["dummy-short", "dummy-tall", "dummy-armored"][index],
            &captured,
            Some(hit),
        );
        practice
            .submit(ZoneCommand::Training(Control::ClearStats))
            .unwrap();
        advance(&mut practice, &mut marks, &mut frames, 1);
        assert!(marks.marks.is_empty());
    }
}
#[test]
fn authored_surfaces_receive_the_contact_of_a_real_swing() {
    let content = greyhaven_vale::content();
    let scenery = mmorpg_scenery::greyhaven_vale_scenery();
    for (name, origin, facing, aim, expected) in [
        ("wood", [2300, 475], 0, 0, Surface::Wood),
        // North of the well, which Greyhaven ground 4 (#1598) moves 7 m east and 4.5 m north to
        // the plaza's east edge, as before.
        ("stone", [1800, 2325], 0, 0, Surface::Stone),
        ("metal", [2450, -510], 0, 0, Surface::Metal),
        ("terrain", [100, 550], 0, -13_653, Surface::Earth),
    ] {
        let zone_id = ZoneId::new(1);
        let mut zone = ZoneSimulation::with_content(zone_id, content.clone()).unwrap();
        zone.create_character(
            1,
            mmorpg_core::ClassChoice {
                class: mmorpg_core::PlayerClass::Warden,
                sex: mmorpg_core::Sex::Female,
            },
        )
        .unwrap();
        let y = zone.stand_y(origin[0], origin[1], PLAYER_HALF_EXTENTS_UNITS);
        let mut state = zone.snapshot().unwrap();
        state.players[0].position = mmorpg_core::physics::from_units([origin[0], y, origin[1]]);
        state.players[0].facing = facing;
        let mut zone = ZoneSimulation::from_snapshot(state, content.clone()).unwrap();
        let start = zone.snapshot_for_player(1).unwrap();
        let mut marks = Marks::default();
        let mut equipment = start.equipment;
        let mut frames = vec![start];
        for (sequence, command) in (1..).zip(along(facing, aim).basic_attack()) {
            zone.apply_command(1, sequence, command).unwrap();
        }
        for _ in 0..45 {
            zone.advance_tick().unwrap();
            let snapshot = zone.snapshot_for_player(1).unwrap();
            equipment = snapshot.equipment.or(equipment);
            let begin = std::time::Instant::now();
            marks.observe(
                &snapshot,
                &content,
                &scenery,
                equipment,
                snapshot.tick as f64 / 60.,
            );
            frames.push(snapshot);
            if let Some(hit) = marks.marks.back() {
                assert_eq!(hit.surface, expected, "{name} at {:?}", hit.frame.p);
                assert!(hit.attached.is_none());
                println!("{name}: {:?} ({:?})", marks.work, begin.elapsed());
                evidence(name, &frames, Some(hit));
                break;
            }
        }
        assert_eq!(
            marks.marks.len(),
            1,
            "{name}: no contact; events {:?}",
            frames
                .iter()
                .flat_map(|frame| &frame.events)
                .filter(|e| matches!(
                    e,
                    ZoneEvent::StrikeBegan { .. } | ZoneEvent::AttackPerformed { .. }
                ))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn the_confirmed_wolf_contact_follows_its_root_and_expires() {
    let content = greyhaven_vale::content();
    let scenery = mmorpg_scenery::greyhaven_vale_scenery();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content.clone()).unwrap();
    zone.create_character(
        1,
        mmorpg_core::ClassChoice {
            class: mmorpg_core::PlayerClass::Warden,
            sex: mmorpg_core::Sex::Female,
        },
    )
    .unwrap();
    let mut state = zone.snapshot().unwrap();
    let wolf = state
        .creatures
        .iter()
        .find(|creature| creature.creature_id.get() == 108)
        .unwrap();
    let [x, _, z] = mmorpg_core::physics::to_units(wolf.position);
    let at = [x, z - 140];
    let y = zone.stand_y(at[0], at[1], PLAYER_HALF_EXTENTS_UNITS);
    state.players[0].position = mmorpg_core::physics::from_units([at[0], y, at[1]]);
    state.players[0].facing = 0;
    let mut zone = ZoneSimulation::from_snapshot(state, content.clone()).unwrap();
    let target = EntityRef::Creature(mmorpg_core::CreatureId::new(108));
    let mut frames = vec![zone.snapshot_for_player(1).unwrap()];
    let mut equipment = frames[0].equipment;
    let mut marks = Marks::default();
    let mut resources = Resources::default();
    let mut draws = Vec::new();
    for tick in 0..180 {
        if tick % 54 == 0 {
            let from = frames.last().unwrap().entities[0].position;
            let to = frames
                .last()
                .unwrap()
                .entities
                .iter()
                .find(|e| e.entity() == target)
                .unwrap()
                .position;
            let aim = mmorpg_core::FightAim::between(from, to).unwrap();
            let sequence = frames.last().unwrap().acknowledged_sequence + 1;
            for (sequence, command) in (sequence..).zip(aim.basic_attack()) {
                zone.apply_command(1, sequence, command).unwrap();
            }
        }
        zone.advance_tick().unwrap();
        let snapshot = zone.snapshot_for_player(1).unwrap();
        equipment = snapshot.equipment.or(equipment);
        marks.observe(
            &snapshot,
            &content,
            &scenery,
            equipment,
            snapshot.tick as f64 / 60.,
        );
        frames.push(snapshot);
        if marks
            .marks
            .iter()
            .any(|mark| mark.attached.is_some_and(|a| a.target == target))
        {
            break;
        }
    }
    let hit = marks.marks.back().expect("a confirmed wolf contact");
    assert_eq!(hit.surface, Surface::Hide);
    let born = hit.born;
    let root = hit.attached.unwrap().last_position;
    evidence("moving-wolf", &frames, Some(hit));
    let record = frames
        .last()
        .unwrap()
        .entities
        .iter()
        .find(|e| e.entity() == target)
        .unwrap();
    let orientation = qa(1, yaw(record.facing));
    // The leaning cut may also have scratched the ground, whose mark stays behind.
    marks.marks.retain(|mark| mark.attached.is_some());
    let mut paint = |marks: &mut Marks, position: V, at| {
        draws.clear();
        marks.draw(
            &mut resources,
            |id| {
                (id == target).then_some(Frame {
                    p: position,
                    q: orientation,
                })
            },
            None,
            at,
            true,
            &mut draws,
        );
        draws.first().map(|draw| {
            <[f32; 3]>::try_from(&draw.model[12..15])
                .unwrap()
                .map(f64::from)
        })
    };
    let before = paint(&mut marks, root, born).unwrap();
    // Advance the actual enemy and projector, then compare the draw to its new root.
    zone.apply_command(
        1,
        frames.last().unwrap().acknowledged_sequence + 1,
        ZoneCommand::Move {
            facing: 32768,
            forward: 1,
            strafe: 0,
        },
    )
    .unwrap();
    let mut moved = None;
    // Walking away makes the wolf's pending heavy bite miss, and it stands winded through the
    // punish window (#1770) before it follows: wait that out too.
    let winded = u32::from(mmorpg_core::combat_tuning::winded().heavy_ticks);
    for _ in 0..50 + winded {
        zone.advance_tick().unwrap();
        let snapshot = zone.snapshot_for_player(1).unwrap();
        let actual = snapshot
            .entities
            .iter()
            .find(|e| e.entity() == target)
            .unwrap();
        let next = super::super::rendered_on(&scenery, actual.position).map(f64::from);
        if length(sub(next, root)) > 0.06 {
            moved = Some(next);
            break;
        }
    }
    let moved = moved.expect("the fighting wolf follows the player");
    let after = paint(&mut marks, moved, born + 1.).unwrap();
    assert!(
        length(sub(sub(after, before), sub(moved, root))) < 0.0001,
        "{after:?} {before:?} {moved:?} {root:?}"
    );
    assert!(paint(&mut marks, moved, born + LIFETIME).is_none());
    assert!(marks.marks.is_empty());
}

#[test]
fn marks_reuse_names_and_leave_no_draw_after_removal_or_teleport() {
    let target = EntityRef::Creature(mmorpg_core::CreatureId::new(108));
    let contact = Contact {
        point: [0., 0.6, 0.],
        normal: [0., 0., 1.],
        motion: [1., 0.3, 0.],
        length: 0.3,
        gap: 0.,
    };
    let mut marks = Marks::default();
    let mut resources = Resources::default();
    let mut draws = Vec::new();
    for _ in 0..96 {
        marks.admit(contact, Surface::Hide, Some((target, [0.; 3], 0.)), 0.);
    }
    assert_eq!(marks.marks.len(), MAX_MARKS);
    let mut ids = marks.marks.iter().map(|mark| mark.id).collect::<Vec<_>>();
    ids.sort_unstable();
    assert!(ids.into_iter().eq(0..32));
    let root = |p| move |_| Some(Frame { p, q: qa(1, 0.) });
    marks.draw(
        &mut resources,
        root([0.; 3]),
        Some([30., 0., 0.]),
        0.05,
        false,
        &mut draws,
    );
    assert!(draws.is_empty());
    assert_eq!(marks.work.marks_visited, MAX_MARKS);
    assert_eq!(marks.marks.len(), MAX_MARKS);
    marks.draw(&mut resources, root([0.; 3]), None, 0.05, false, &mut draws);
    assert_eq!(marks.work.draws, 5 * MAX_MARKS);
    draws.clear();
    marks.draw(
        &mut resources,
        root([6., 0., 0.]),
        None,
        0.1,
        false,
        &mut draws,
    );
    assert!(marks.marks.is_empty());
    assert!(draws.is_empty());
    marks.admit(contact, Surface::Hide, Some((target, [0.; 3], 0.)), 0.2);
    marks.draw(&mut resources, |_| None, None, 0.3, false, &mut draws);
    assert!(marks.marks.is_empty());
    assert!(draws.is_empty());
}

fn evidence(name: &str, frames: &[ZoneSnapshot], hit: Option<&Mark>) {
    let Some(directory) = std::env::var_os("MMORPG_COMBAT_MARK_RECORDINGS") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory).join(name);
    std::fs::create_dir_all(&directory).unwrap();
    for (index, frame) in frames.iter().enumerate() {
        let mut frame = frame.clone();
        let receiver = EntityRef::Player(frame.viewer_id);
        let target = hit
            .and_then(|hit| hit.attached)
            .map(|attachment| attachment.target);
        frame
            .entities
            .retain(|record| record.entity() == receiver || Some(record.entity()) == target);
        frame.target_of_target = None;
        frame.projectiles.clear();
        frame.debris.clear();
        let packed = mmorpg_protocol::pack_snapshot(&frame).unwrap();
        let decoded = mmorpg_protocol::decode_complete_snapshot(&packed.payload).unwrap();
        assert_eq!(decoded.entities, frame.entities);
        assert!(frame.events.iter().filter(|event| matches!(event,
            ZoneEvent::StrikeBegan { source, .. } | ZoneEvent::AttackPerformed { source, .. }
            | ZoneEvent::DamageDealt { source, .. } | ZoneEvent::Blocked { source, .. } if *source == receiver
        )).filter(|event| !matches!(event, ZoneEvent::AttackPerformed { target: Some(unit), .. } if Some(*unit) != target))
            .all(|event| decoded.events.contains(event)), "{name} tick {}: {:?} -> {:?}", frame.tick, frame.events, decoded.events);
        std::fs::write(directory.join(format!("{index:03}.bin")), packed.payload).unwrap();
    }
    let view = frames.last().unwrap();
    let (point, normal) = match hit {
        Some(hit) => {
            if let Some(attachment) = hit.attached {
                let record = view
                    .entities
                    .iter()
                    .find(|e| e.entity() == attachment.target)
                    .unwrap();
                let frame = child(
                    Frame {
                        p: attachment.last_position,
                        q: qa(1, yaw(record.facing)),
                    },
                    hit.frame.p,
                    hit.frame.q,
                );
                (frame.p, qr(frame.q, [0., 0., 1.]))
            } else {
                (hit.frame.p, qr(hit.frame.q, [0., 0., 1.]))
            }
        }
        None => (metres(view.entities[0].position), [0., 0., 1.]),
    };
    let up = if normal[1] > 0.8 {
        [0., 0.5, 0.8]
    } else {
        [0., 0.55, 0.]
    };
    let eye = add(add(point, mul(normal, 2.4)), up);
    std::fs::write(
        directory.join("camera.json"),
        serde_json::to_string(&serde_json::json!({"eye":eye,"target":point})).unwrap(),
    )
    .unwrap();
}
