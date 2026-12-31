//! Player-facing readout of the zone's practice journal and its hit-geometry overlay.
use mmorpg_core::training::Outcome;
use mmorpg_core::{
    AbilityId, EntityKind, EntityRef, FightInput, TICK_HZ, ZoneContent, ZoneSnapshot, ability_by_id,
};
use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Readout {
    pub current: String,
    pub average: String,
    pub total: String,
    pub elapsed: String,
    pub hits: String,
    pub critical: String,
    pub target: String,
    pub resource: String,
    pub log: Vec<String>,
}

fn clock(ticks: u64) -> String {
    let seconds = ticks / u64::from(TICK_HZ);
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn rate(value: u64, ticks: u64) -> String {
    let tenths = value.saturating_mul(10 * u64::from(TICK_HZ)) / ticks.max(1);
    format!("{}.{:01}", tenths / 10, tenths % 10)
}

#[must_use]
pub fn readout(snapshot: &ZoneSnapshot, content: &ZoneContent) -> Option<Readout> {
    let view = snapshot.viewer.training.as_ref()?;
    let elapsed = snapshot.tick.saturating_sub(view.started);
    let yard = content.training_yard();
    let name = |index: usize| {
        yard.and_then(|yard| yard.dummies.get(index).copied())
            .and_then(|d| content.creature_template(d.template))
            .map_or("Practice dummy", |t| t.name.as_str())
    };
    Some(Readout {
        current: rate(view.rolling.into(), mmorpg_core::training::WINDOW),
        average: rate(view.total, elapsed),
        total: view.total.to_string(),
        elapsed: clock(elapsed),
        hits: view.hits.to_string(),
        critical: format!(
            "{} ({}%)",
            view.crits,
            u64::from(view.crits) * 100 / u64::from(view.hits.max(1))
        ),
        target: yard
            .zip(snapshot.viewer.target)
            .and_then(|(yard, target)| yard.dummy_index(target))
            .map_or("None", name)
            .to_owned(),
        resource: snapshot
            .viewer
            .resource
            .map_or(String::new(), |r| format!("{:?}", r.kind)),
        log: view
            .log
            .iter()
            .rev()
            .map(|attack| {
                let ability = ability_by_id(AbilityId::new(attack.ability))
                    .map_or("Basic strike", |a| a.name);
                let result = match attack.outcome {
                    Outcome::Hit => attack.damage.to_string(),
                    Outcome::Critical => format!("{} crit", attack.damage),
                    Outcome::Miss => "Miss".into(),
                    Outcome::Block => "Blocked".into(),
                };
                format!(
                    "{}  {} → {} · {}",
                    clock(attack.tick.saturating_sub(view.started)),
                    ability,
                    name(usize::from(attack.dummy)),
                    result
                )
            })
            .collect(),
    })
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Geometry {
    pub targets: Vec<[[f32; 3]; 2]>,
    pub selected: Vec<[[f32; 3]; 2]>,
    pub strikes: Vec<[[f32; 3]; 2]>,
}

fn metres(p: [i32; 3]) -> [f32; 3] {
    p.map(|a| a as f32 / 100.)
}

/// The three projected bodies and the viewer's winding basic attack, in world metres.
#[must_use]
pub fn geometry(snapshot: &ZoneSnapshot, content: &ZoneContent) -> Geometry {
    let mut g = Geometry {
        targets: Vec::new(),
        selected: Vec::new(),
        strikes: Vec::new(),
    };
    let (Some(view), Some(yard)) = (&snapshot.viewer.training, content.training_yard()) else {
        return g;
    };
    for e in &snapshot.entities {
        if e.kind != EntityKind::Creature || !yard.targets().iter().any(|id| id.get() == e.id) {
            continue;
        }
        let Some(t) = content.creature_template(mmorpg_core::CreatureTemplateId::new(e.appearance))
        else {
            continue;
        };
        let half = t.body_half_extents(e.facing);
        let corner = |n: u8| {
            metres(std::array::from_fn(|i| {
                e.position[i] + if n & (1 << i) == 0 { -half[i] } else { half[i] }
            }))
        };
        let out = if snapshot.viewer.target == Some(e.entity()) {
            &mut g.selected
        } else {
            &mut g.targets
        };
        for n in 0..8 {
            for bit in [1, 2, 4] {
                if n & bit == 0 {
                    out.push([corner(n), corner(n | bit)]);
                }
            }
        }
    }
    let Some(strike) = view.strike else {
        return g;
    };
    let Some(viewer) = snapshot.entities.first() else {
        return g;
    };
    let [x, y, z] = viewer.position;
    let feet = [x, y - mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1], z];
    let slash = strike.slash(feet, viewer.facing);
    if slash.segments.is_empty() {
        let Some(family) = mmorpg_core::WeaponFamily::from_code(strike.family) else {
            return g;
        };
        let [lo, hi] = mmorpg_core::FamilyMelee::of(family).band;
        let half = i32::from(strike.half_width);
        for h in [lo, hi] {
            let start = metres([feet[0], feet[1] + h, feet[2]]);
            let mut last = start;
            for step in 0..=24 {
                let yaw = (i32::from(viewer.facing) - half + 2 * half * step / 24) as u16;
                let (dx, dz) = mmorpg_core::trig::direction(yaw);
                let offset = |v: i32| {
                    (i64::from(v) * i64::from(strike.reach)
                        / i64::from(mmorpg_core::trig::TRIG_ONE)) as i32
                };
                let end = metres([feet[0] + offset(dx), feet[1] + h, feet[2] + offset(dz)]);
                g.strikes.push([last, end]);
                last = end;
            }
            g.strikes.push([last, start]);
        }
    } else {
        let mut previous: Option<[[f32; 3]; 3]> = None;
        for [grip, tip] in slash.segments {
            let [grip, tip] = [metres(grip), metres(tip)];
            let d: [f32; 3] = std::array::from_fn(|i| tip[i] - grip[i]);
            let length = d
                .iter()
                .map(|a| a * a)
                .sum::<f32>()
                .sqrt()
                .max(f32::EPSILON);
            let edge =
                std::array::from_fn(|i| tip[i] + d[i] * slash.radius as f32 / (100. * length));
            let points = [grip, tip, edge];
            g.strikes.push([grip, tip]);
            if let Some(old) = previous {
                for (a, b) in old.into_iter().zip(points) {
                    g.strikes.push([a, b]);
                }
            }
            previous = Some(points);
        }
    }
    g
}

/// One client connection's practice. Consumed commands must stop here before
/// the caller takes a transport sequence or submits to a local/remote host.
#[derive(Default)]
pub struct Practice {
    range: Option<mmorpg_core::training::Range>,
    link: Option<(mmorpg_core::ZoneId, mmorpg_core::PlayerId, u64)>,
    /// The zone's practice yard, when its content matches the projection.
    yard: Option<mmorpg_core::training::Yard>,
    host_target: Option<EntityRef>,
    latest_tick: Option<u64>,
    held_abilities: std::collections::BTreeSet<u32>,
}

fn reserves_regular_combat(target: Option<EntityRef>) -> bool {
    // NPCs can be selected for interactions, but a practice swing does not attack them.
    matches!(
        target,
        Some(EntityRef::Player(_) | EntityRef::Creature(_) | EntityRef::Minion(_))
    )
}

impl Practice {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn receive(&mut self, snapshot: &mut ZoneSnapshot) -> Result<(), mmorpg_core::ZoneError> {
        let link = (
            snapshot.zone_id,
            snapshot.viewer_id,
            snapshot.content_revision,
        );
        if self.link != Some(link) {
            self.reset();
            let content = mmorpg_greyhaven::content_for_zone(snapshot.zone_id);
            self.yard = content
                .training_yard()
                .filter(|_| content.revision() == snapshot.content_revision);
        }
        if self
            .latest_tick
            .is_some_and(|latest| snapshot.tick <= latest)
        {
            return Ok(());
        }
        self.link = Some(link);
        self.latest_tick = Some(snapshot.tick);
        if self.yard.is_none() || snapshot.viewer.training.is_none() {
            self.range = None;
            return Ok(());
        }
        self.host_target = snapshot.viewer.target;
        let range = match &mut self.range {
            Some(range) => range,
            None => self.range.insert(mmorpg_core::training::Range::new(
                snapshot,
                mmorpg_greyhaven::content_for_zone(snapshot.zone_id),
            )?),
        };
        range.present(
            snapshot,
            range.target().is_some() || !reserves_regular_combat(self.host_target),
        )?;
        Ok(())
    }

    pub fn consume(
        &mut self,
        command: mmorpg_core::ZoneCommand,
    ) -> Result<bool, mmorpg_core::ZoneError> {
        use mmorpg_core::ZoneCommand as C;
        use mmorpg_core::training::exercise_ability;
        let yard = self.yard;
        let dummy_target = move |target| yard.is_some_and(|yard| yard.holds(target));

        if let C::ReleaseAbility { ability, .. } = command {
            return Ok(self.held_abilities.remove(&ability));
        }
        // The host answers the sandbox moves, and every control inside a sandbox (#1783).
        if let C::Training(control) = command
            && (control.moves_to_sandbox()
                || self
                    .link
                    .is_some_and(|(zone, ..)| zone == mmorpg_core::sandbox::ZONE_ID))
        {
            return Ok(false);
        }
        let Some(range) = &mut self.range else {
            // Targets and resets for this client-only feature never take a wire sequence,
            // even when a stale control is pressed after the host closed the yard.
            return Ok(match command {
                C::Training(_) => true,
                C::SelectTarget(Some(target))
                | C::UseAbility {
                    target: Some(target),
                    ..
                } => dummy_target(target),
                _ => false,
            });
        };
        let local = range.target().is_some() || !reserves_regular_combat(self.host_target);
        let consume = match command {
            // The aim is for whichever of the two is fighting (#2098).
            C::Fight {
                input: FightInput::Aim,
                ..
            } => {
                range.submit(command)?;
                return Ok(false);
            }
            C::Fight { input, .. } => local && range.exercise_input(input),
            C::Training(_) => true,
            C::SelectTarget(Some(target)) if dummy_target(target) => true,
            C::SelectTarget(target) => {
                range.submit(C::SelectTarget(None))?;
                if target.is_some() {
                    self.host_target = target;
                }
                return Ok(target.is_none() && self.host_target.is_none());
            }
            C::Swing { .. } | C::CancelCast => local,
            C::DirectedStrike { ability, .. } => local && exercise_ability(ability),
            C::UseAbility {
                ability, target, ..
            } => {
                if target.is_some_and(dummy_target) && !exercise_ability(ability) {
                    return Ok(true);
                }
                exercise_ability(ability) && target.map_or(local, dummy_target)
            }
            C::Guard { .. } | C::SetWeaponDrawn(_) => {
                range.submit(command)?;
                return Ok(false);
            }
            _ => false,
        };
        if consume {
            range.submit(command)?;
            if let C::UseAbility { ability, .. } | C::DirectedStrike { ability, .. } = command {
                self.held_abilities.insert(ability);
            }
        } else if let C::UseAbility { ability, .. } | C::DirectedStrike { ability, .. } = command {
            self.held_abilities.remove(&ability);
        }
        Ok(consume)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{NpcId, ZoneCommand, ZoneId, ZoneSimulation};
    use mmorpg_greyhaven::greyhaven_vale;

    #[test]
    fn a_selected_guard_does_not_send_a_practice_swing_to_the_host() {
        let content = greyhaven_vale::content();
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content.clone()).unwrap();
        zone.add_player(1).unwrap();
        zone.apply_command(
            1,
            1,
            ZoneCommand::ChooseClass {
                class: mmorpg_core::PlayerClass::Druid.code(),
                sex: 0,
            },
        )
        .unwrap();
        zone.advance_tick().unwrap();
        let mut state = zone.snapshot().unwrap();
        state.players[0].position = [-465., 90., 200.];
        state.players[0].combat.weapon_drawn = true;
        let mut zone = ZoneSimulation::from_snapshot(state, content).unwrap();
        let guard = EntityRef::Npc(NpcId::new(6));
        zone.apply_command(1, 2, ZoneCommand::SelectTarget(Some(guard)))
            .unwrap();
        zone.advance_tick().unwrap();
        let mut practice = Practice::default();
        let mut snapshot = zone.snapshot_for_player(1).unwrap();
        practice.receive(&mut snapshot).unwrap();
        assert_eq!(snapshot.viewer.target, Some(guard));
        let aim = mmorpg_core::FightAim {
            yaw: 49_152,
            pitch: 0,
        };
        for command in aim.basic_attack() {
            assert!(practice.consume(command).unwrap());
        }
        let slot = |index| ZoneCommand::Fight {
            input: mmorpg_core::FightInput::Ability(index),
            aim,
        };
        // Wrath is an exercise. Rejuvenation and Call Companion need the real world.
        assert!(!practice.consume(slot(1)).unwrap());
        assert!(!practice.consume(slot(3)).unwrap());
        let mut posed = false;
        for _ in 0..40 {
            zone.advance_tick().unwrap();
            snapshot = zone.snapshot_for_player(1).unwrap();
            practice.receive(&mut snapshot).unwrap();
            posed |= snapshot
                .fight_poses
                .iter()
                .any(|pose| pose.player == 1 && !pose.at_rest);
            assert_eq!(
                zone.snapshot_for_player(1)
                    .unwrap()
                    .viewer
                    .training
                    .unwrap()
                    .hits,
                0
            );
        }
        assert!(posed);
        assert_eq!(snapshot.viewer.target, Some(guard));
        let training = snapshot.viewer.training.unwrap();
        assert!(training.total > 0);
        assert!(practice.consume(slot(0)).unwrap());
    }

    #[test]
    fn both_presenters_get_the_selected_physics_box_and_the_actual_winding_slash() {
        // The earlier combat's winding slash; a fresh fighter is drawn by its own skeleton.
        let content =
            std::sync::Arc::new((*greyhaven_vale::content()).clone().without_fight_rules());
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content.clone()).unwrap();
        zone.add_player(1).unwrap();
        let mut state = zone.snapshot().unwrap();
        state.players[0].position = [-465., 90., 200.];
        let mut zone = ZoneSimulation::from_snapshot(state, content.clone()).unwrap();
        let selected = EntityRef::Creature(content.training_yard().unwrap().dummies[1].id);
        let mut range = mmorpg_core::training::Range::new(
            &zone.snapshot_for_player(1).unwrap(),
            content.clone(),
        )
        .unwrap();
        range
            .submit(ZoneCommand::SelectTarget(Some(selected)))
            .unwrap();
        range
            .submit(ZoneCommand::Swing {
                facing: 49_152,
                aim: Some(0),
            })
            .unwrap();
        zone.advance_tick().unwrap();

        let mut view = zone.snapshot_for_player(1).unwrap();
        range.present(&mut view, true).unwrap();
        let lines = geometry(&view, &content);
        let debug = range.hitbox_debug();
        let body = debug.bodies.iter().find(|b| b.entity == selected).unwrap();
        let corner =
            |axis: usize, side: i32| (body.centre[axis] + body.half[axis] * side) as f32 / 100.;
        assert_eq!(lines.targets.len(), 24);
        assert_eq!(lines.selected.len(), 12);
        for line in &lines.selected {
            for p in line {
                for (axis, &value) in p.iter().enumerate() {
                    assert!(value == corner(axis, -1) || value == corner(axis, 1));
                }
            }
        }
        let slash = &debug.strikes[0].slash;
        assert!(!slash.segments.is_empty());
        for &[grip, tip] in &slash.segments {
            assert!(lines.strikes.contains(&[metres(grip), metres(tip)]));
        }
    }
}
