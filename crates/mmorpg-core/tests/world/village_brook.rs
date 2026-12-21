//! Greyhaven's inhabited brook crossing on authoritative physics terrain.
use mmorpg_core::{WaterMode, ZoneCommand, ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale;
use std::sync::Arc;
struct Walker {
    zone: ZoneSimulation,
    sequence: u32,
}
impl Walker {
    fn at(x: i32, z: i32) -> Self {
        let content = greyhaven_vale::content();
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content.clone()).unwrap();
        zone.add_player(1).unwrap();
        let mut state = zone.snapshot().unwrap();
        let y = content.definition().ground_at(x, z) + 95;
        state.players[0].position = mmorpg_core::physics::from_units([x, y, z]);
        // The walk is about the ground: no discovery experience levels the walker on the way
        // (#1063), which would change how the creatures beside the route react.
        state.players[0].discoveries = content.discoveries().iter().copied().collect();
        let zone = ZoneSimulation::from_snapshot(state, content).unwrap();
        let mut w = Self { zone, sequence: 0 };
        w.ticks(20);
        w
    }
    fn ticks(&mut self, n: usize) {
        for _ in 0..n {
            self.zone.advance_tick().unwrap();
        }
    }
    fn walk(&mut self, facing: u16) {
        self.sequence += 1;
        self.zone
            .apply_command(
                1,
                self.sequence,
                ZoneCommand::Move {
                    forward: 1,
                    strafe: 0,
                    facing,
                },
            )
            .unwrap();
    }
    fn go(&mut self, x: f32, z: f32) {
        for _ in 0..900 {
            let p = self.feet();
            let dx = x - p[0];
            let dz = z - p[2];
            // Road waypoints are approached, not stood on: a creature engaged on the waypoint
            // (the Wolfrun Trail's wolf 107, say) must not stall the walk.
            if dx.hypot(dz) < 60. {
                return;
            }
            let heading = (dx.atan2(dz) / std::f32::consts::TAU * 65536.).round() as i32;
            self.walk(heading.rem_euclid(65536) as u16);
            self.ticks(1);
        }
        panic!("route to {x},{z} stopped at {:?}", self.feet());
    }
    fn feet(&self) -> [f32; 3] {
        let [x, y, z] = self.zone.snapshot().unwrap().players[0].position;
        [x, y - 90., z]
    }
}

#[test]
fn the_village_river_has_wide_pools_and_shallow_access() {
    let content = greyhaven_vale::content();
    let river = content
        .waters()
        .iter()
        .find(|water| water.name == "Greyhaven Brook")
        .unwrap();
    let depth = |x, z| {
        assert!(river.contains(x, z));
        river.surface - content.definition().ground_at(x, z)
    };
    // Greyhaven ground 4 (#1598): the brook runs west to east along the plaza's south side
    // between walls, its bed 0.56 m deep (median) at 2.6–3.4 m wide. Both sides of the walled
    // reach before house 104 are wet 2.5 m apart.
    for z in [3150, 3400] {
        assert!(depth(-1100, z) > 30, "{z}: {}", depth(-1100, z));
    }
    // A pool below the mill, the riffle before the east palisade's sill, and the stair spot's
    // wadeable ford.
    let pool = depth(-2500, 2500);
    let riffle = depth(3230, 3330);
    let ford = depth(1750, 3330);
    assert!(pool >= 60, "pool {pool}");
    assert!((10..=55).contains(&riffle), "riffle {riffle}");
    assert!((10..=40).contains(&ford), "ford {ford}");
    assert!(depth(0, 3500) <= 0, "the bridge's south abutment stays dry");
}

#[test]
fn brook_bridge_ford_gate_culvert_and_recovery() {
    let content = greyhaven_vale::content();
    // The Outpost's 21, then the region's people (#819) and the smith (#917).
    // ... the Core Vale's wounded watchman and courier, Millbrook's farmfolk, the farmland
    // tower's watchman, Lise's four ewes, the Tollys, the granary hands, Barrowdown's grave
    // robber, the Downs road's lookout, Fenford's watchman, boatman and carter, Netter Ilsa's
    // sister on the Marsh Lake, Westmere's angler, pedlar and two lodge hands (#1019),
    // and the courtyard instructor and wounded patrol guard (#1251).
    assert_eq!(content.npcs().len(), 71);
    for id in 60000..=60002 {
        assert!(content.definition().colliders().iter().any(|c| c.id == id));
    }
    let lake = content
        .waters()
        .iter()
        .find(|w| w.name == "Stillwater Lake")
        .unwrap();
    let inflow = content
        .waters()
        .iter()
        .find(|w| w.name == "Stillwater Inflow")
        .unwrap();
    let outlet = content
        .waters()
        .iter()
        .find(|w| w.name == "Stillwater Outlet")
        .unwrap();
    let upstream_end = *inflow.channel.as_ref().unwrap().points.last().unwrap();
    let downstream_start = outlet.channel.as_ref().unwrap().points[0];
    assert!(lake.contains(upstream_end[0], upstream_end[1]));
    assert!(lake.contains(downstream_start[0], downstream_start[1]));
    assert_eq!(
        (inflow.surface, outlet.surface),
        (lake.surface, lake.surface)
    );
    assert_eq!(
        outlet.channel.as_ref().unwrap().points.last(),
        Some(&[-4800, 2400])
    );
    // The rim outlet goes around the Hollow's rock mass rather than through its walls: the
    // quarry's wall segments (#1195), by their bounds.
    let walls: Vec<_> = content
        .definition()
        .static_meshes()
        .iter()
        .filter(|mesh| greyhaven_vale::ids::CLIFFS.contains(&mesh.id))
        .map(|mesh| mesh.bounds().unwrap())
        .collect();
    assert_eq!(walls.len(), greyhaven_vale::ids::CLIFFS.count());
    for pair in greyhaven_vale::brook::outlet().windows(2) {
        for step in 0..=20 {
            let p = [0, 1].map(|axis| pair[0][axis] + (pair[1][axis] - pair[0][axis]) * step / 20);
            for wall in &walls {
                assert!(
                    (p[0] - wall.position[0]).abs() > wall.half_extents[0] + 130
                        || (p[1] - wall.position[2]).abs() > wall.half_extents[2] + 130,
                    "outlet intersects Hollow wall {} at {:?}",
                    wall.id,
                    p
                );
            }
        }
    }
    let mut upper_ford = Walker::at(-7100, -3000);
    assert_eq!(
        WaterMode::of_feet(
            content.waters(),
            upper_ford.feet().map(|v| v.round() as i32)
        ),
        WaterMode::Wading
    );
    upper_ford.go(-7700., -3000.);
    let mut bridge = Walker::at(0, 2700);
    bridge.walk(0);
    let mut highest = f32::MIN;
    for _ in 0..100 {
        bridge.ticks(1);
        highest = highest.max(bridge.feet()[1]);
    }
    assert!(
        bridge.feet()[2] > 3700.,
        "bridge route: {:?}",
        bridge.feet()
    );
    assert!(highest >= 11., "walked on the deck: {highest}");
    // The stair spot (#1598, Greyhaven ground 4): a 0.3 m ford between two facing flights, the
    // one place inside the palisade but the bridge to cross the walled brook.
    let mut ford = Walker::at(1750, 3330);
    assert_eq!(
        WaterMode::of_feet(
            ford.zone.content().waters(),
            ford.feet().map(|v| v.round() as i32)
        ),
        WaterMode::Wading
    );
    ford.walk(32768);
    ford.ticks(60);
    // Out of the water up the north flight onto the plaza's edge, by the well.
    assert!(
        ford.feet()[2] < 3000.
            && WaterMode::of_feet(
                ford.zone.content().waters(),
                ford.feet().map(|v| v.round() as i32)
            ) == WaterMode::Dry,
        "leave the shallow brook: {:?}",
        ford.feet()
    );
    let mut gate = Walker::at(-3500, 2000);
    gate.walk(16384);
    gate.ticks(90);
    assert!(
        gate.feet()[0] < -3400.,
        "the mill closes the former gate: {:?}",
        gate.feet()
    );
    for (x, z) in [
        // Out from the mill's wall south-west first (#1598): where the mill stops the walker on
        // Greyhaven ground 4's mill race, at (-3593, 2070), it touches the mill's wall, and a
        // walker heading along a wall it grazes does not slide.
        (-3650., 2200.),
        (-3600., 2450.),
        (-3400., 2450.),
        (-3400., 2135.),
        (-2900., 2135.),
    ] {
        gate.go(x, z);
    }
    assert!(
        gate.feet()[0] > -3000.,
        "the mill bank crossing stays accessible: {:?}",
        gate.feet()
    );
    let roads = greyhaven_vale::roads();
    let bank = roads.iter().find(|r| r.name == "Mill Bank Walk").unwrap();
    for &[x, z] in bank.points {
        gate.go(x as f32, z as f32);
    }
    assert_eq!(
        WaterMode::of_feet(content.waters(), gate.feet().map(|v| v.round() as i32)),
        WaterMode::Dry,
        "the mill path reaches a dry bank beside the pool"
    );
    // The new lintels and faceted walls leave the remaining road gates usable.
    for (start, target) in [
        ([0, -1400], [0., -600.]),
        ([0, 5500], [0., 4700.]),
        ([3500, 2000], [2900., 2000.]),
    ] {
        let mut walker = Walker::at(start[0], start[1]);
        walker.go(target[0], target[1]);
    }
    let mut wall = Walker::at(-2900, 3100);
    wall.walk(49152);
    wall.ticks(90);
    assert!(
        wall.feet()[0] > -3400.,
        "the faceted timber wall is solid: {:?}",
        wall.feet()
    );
    assert_eq!(
        greyhaven_vale::fort::meshes(),
        greyhaven_vale::fort::meshes()
    );
    // The established west-gate switchback remains a real route to the wooded rim.
    let mut climb = Walker::at(-3500, 2000);
    for (x, z) in [
        (-4200., 2000.),
        (-4200., -1800.),
        (-5400., -1800.),
        (-5400., 1200.),
    ] {
        climb.go(x, z);
    }
    assert!(
        (climb.feet()[1] - 1100.).abs() < 30.,
        "wooded rim: {:?}",
        climb.feet()
    );
    for (x, z) in [
        (-5400., -1800.),
        (-4200., -1800.),
        (-4200., 2000.),
        (-3500., 2000.),
    ] {
        climb.go(x, z);
    }
    let mut alley = Walker::at(-2100, 900);
    // Down the alley to the brook's north bank, where Greyhaven ground 4's (#1598) fence stands
    // on the wall over the water; the old course's bank beyond it is now across the brook.
    for (x, z) in [(-1800., 900.), (-1800., 2000.), (-2100., 2450.)] {
        alley.go(x, z);
    }
    let mut drain = Walker::at(-500, 4700);
    drain.walk(0);
    drain.ticks(90);
    assert!(
        drain.feet()[2] < 4970.,
        "the low culvert is not a person-sized gate: {:?}",
        drain.feet()
    );
    let state = bridge.zone.snapshot().unwrap();
    let mut restored =
        ZoneSimulation::from_snapshot(state, Arc::clone(bridge.zone.content())).unwrap();
    for _ in 0..20 {
        bridge.zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
    }
    assert_eq!(
        bridge.zone.snapshot().unwrap(),
        restored.snapshot().unwrap()
    );
}

#[test]
fn basin_buttress_is_solid_beside_the_open_hollow_approach() {
    let mut walker = Walker::at(0, -1400);
    for [x, z] in [[-1200., -2000.], [-2600., -3000.], [-3150., -4000.]] {
        walker.go(x, z);
    }
    // The slab projects into the approach beside the relocated lake's shore apron.
    // Its eastern face must stop a westward walk while the feet stay on the terrain.
    walker.walk(49152);
    walker.ticks(45);
    let stopped = walker.feet();
    assert!(
        stopped[0] > -3430. && stopped[0] < -3200. && stopped[1] < 100.,
        "the buttress stops the walker on the raised shore approach at {stopped:?}"
    );
    walker.go(-3000., -4000.);
    walker.go(-2500., -4800.);
    // The grassy rise is real terrain: walk onto its crown, then back to the level road.
    walker.go(-2200., -4000.);
    assert!(
        (180.0..270.0).contains(&walker.feet()[1]),
        "walked onto the knoll: {:?}",
        walker.feet()
    );
    walker.go(-1000., -4000.);
    walker.go(0., -4000.);
    assert!(walker.feet()[1].abs() < 10., "the Hollow Road stays level");
}

#[test]
fn the_northwestern_lake_is_reached_from_greyhaven_on_foot() {
    let mut walker = Walker::at(0, 2000);
    let roads = greyhaven_vale::roads();
    for name in ["Wolfrun Trail", "Lakeshore Path"] {
        let road = roads.iter().find(|road| road.name == name).unwrap();
        for &[x, z] in road.points {
            walker.go(x as f32, z as f32);
        }
    }
    let dock = greyhaven_vale::dressing::dock();
    walker.go(dock.at[0] as f32, dock.at[1] as f32);
    let feet = walker.feet();
    assert!(
        feet[0] < 0. && feet[2] < 0.,
        "lake is northwest of the village"
    );
    assert!(
        feet[1] >= greyhaven_vale::lake::SHORE_Y as f32,
        "walked onto dock: {feet:?}"
    );
    assert!(
        greyhaven_vale::brook::outlet().iter().all(|p| p[0] < 0),
        "outlet stays on the western side"
    );
}
