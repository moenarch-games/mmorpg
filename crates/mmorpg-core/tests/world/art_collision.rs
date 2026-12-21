//! The last hand-written structure boxes retired (#683, Atlas 2.2.i683-3): the docks, wells and
//! walk-in buildings collide as their art's generated collision, and still behave as built. The
//! footbridge's walk is `crossings`, the loading dock's ramps `ramps` and the inn's doorway
//! `doors`.
use std::sync::Arc;

use mmorpg_core::{ZoneCommand, ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale::{self, ids};

const NORTH: u16 = 32_768;
const EAST: u16 = 16_384;
const SOUTH: u16 = 0;

struct Walker {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Walker {
    /// A player standing at `feet` (units).
    fn at(feet: [i32; 3]) -> Self {
        let content = greyhaven_vale::content();
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
        zone.add_player(1).unwrap();
        let mut state = zone.snapshot().unwrap();
        state.players[0].position =
            mmorpg_core::physics::from_units([feet[0], feet[1] + 90, feet[2]]);
        state.players[0].velocity = [0.0; 3];
        Self {
            zone: ZoneSimulation::from_snapshot(state, content).unwrap(),
            sequence: 0,
        }
    }

    /// A player standing on the ground at `[x, z]`.
    fn on_ground([x, z]: [i32; 2]) -> Self {
        let ground = greyhaven_vale::content().definition().ground_at(x, z);
        Self::at([x, ground, z])
    }

    /// Walks `facing` for `seconds`; each tick's feet (units).
    fn walk(&mut self, facing: u16, seconds: u32) -> Vec<[f32; 3]> {
        self.walk_until(facing, seconds, |_| false)
    }

    /// Walks `facing` for at most `seconds`, halting once the feet satisfy `there` and settling
    /// a second; each tick's feet (units).
    fn walk_until(
        &mut self,
        facing: u16,
        seconds: u32,
        there: impl Fn([f32; 3]) -> bool,
    ) -> Vec<[f32; 3]> {
        self.command(facing, 1);
        let mut path = Vec::new();
        for _ in 0..mmorpg_core::golden::t30(30 * u64::from(seconds)) {
            path.push(self.tick());
            if there(*path.last().unwrap()) {
                self.command(facing, 0);
                for _ in 0..mmorpg_core::golden::t30(30) {
                    path.push(self.tick());
                }
                break;
            }
        }
        path
    }

    fn command(&mut self, facing: u16, forward: i8) {
        self.sequence += 1;
        self.zone
            .apply_command(
                1,
                self.sequence,
                ZoneCommand::Move {
                    forward,
                    strafe: 0,
                    facing,
                },
            )
            .unwrap();
    }

    fn tick(&mut self) -> [f32; 3] {
        self.zone.advance_tick().unwrap();
        let [x, y, z] = self.zone.snapshot().unwrap().players[0].position;
        [x, y - 90.0, z]
    }
}

/// The top of collider `id`'s generated collision, units.
fn top(id: u32) -> f32 {
    let mesh = greyhaven_vale::content()
        .definition()
        .static_meshes()
        .iter()
        .find(|mesh| mesh.id == id)
        .cloned()
        .unwrap_or_else(|| panic!("{id} collides as its art"));
    #[allow(clippy::cast_precision_loss)]
    let top = (mesh.position[1] + mesh.vertices.iter().map(|v| v[1]).max().unwrap()) as f32;
    top
}

#[test]
fn a_player_walks_up_onto_the_lakeshore_dock_and_out_along_its_planks() {
    let dock = greyhaven_vale::dressing::dock();
    assert_eq!(dock.id, 7_009);
    // The deck's planks top out 0.39 m over its feet, as drawn; its mooring posts stand above
    // them at its edges.
    #[allow(clippy::cast_precision_loss)]
    let deck = (dock.feet() + 39) as f32;
    // From the Lakeshore Path, east up the plank step onto the deck's west edge ...
    let mut walker = Walker::on_ground([-9_150, -7_600]);
    let up = walker.walk_until(EAST, 3, |[x, _, _]| x > -8_720.0);
    let [x, y, _] = *up.last().unwrap();
    assert!(
        x > -8_760.0 && (y - deck).abs() < 2.0,
        "onto the deck: {x} {y}"
    );
    // ... and south along its planks to the shore talus (`fort::SHORE_ROCKS`) lying over its
    // last two metres, on the planks all the way.
    let along = walker.walk_until(SOUTH, 4, |[_, _, z]| z > -7_150.0);
    let [_, _, z] = *along.last().unwrap();
    assert!(z > -7_200.0, "out along the dock to {z}");
    assert!(
        along.iter().all(|[_, y, _]| (y - deck).abs() < 2.0),
        "left the planks"
    );
    // Its drawn collision is what it stands on: the deck and the posts above it.
    assert!(top(dock.id) > deck);
}
#[test]
fn nobody_walks_through_a_farm_well() {
    // Well 6005, in the western hamlet: its curb and windlass posts, as the kit draws them.
    let well = greyhaven_vale::structure_footprints()
        .into_iter()
        .chain(
            greyhaven_vale::base_definition()
                .colliders()
                .iter()
                .cloned(),
        )
        .find(|collider| collider.id == 6_005)
        .unwrap();
    let [x, _, z] = well.position;
    let mut walker = Walker::on_ground([x - 400, z]);
    let path = walker.walk(EAST, 3);
    let [stopped, _, _] = *path.last().unwrap();
    #[allow(clippy::cast_precision_loss)]
    let curb = (x - 78) as f32;
    assert!(stopped < curb, "walked into the well to {stopped}");
    assert!(stopped > curb - 100.0, "stopped short at {stopped}");
}

#[test]
fn the_inn_and_eldens_house_walls_stop_a_walker() {
    // The inn's west wall (frame x -6.8 to -6.5 m) from the square's side, east.
    let [ox, _, oz] = greyhaven_vale::inn::ORIGIN;
    let mut walker = Walker::on_ground([ox - 1_100, oz]);
    let [x, _, _] = *walker.walk(EAST, 3).last().unwrap();
    #[allow(clippy::cast_precision_loss)]
    let wall = (ox - 680) as f32;
    assert!(
        x < wall && x > wall - 100.0,
        "the inn's wall let through to {x}"
    );
    // Elden's house's back wall, which faces south (+Z): from behind it, north.
    let [ex, _, ez] = greyhaven_vale::marshal_house::ORIGIN;
    let mut walker = Walker::on_ground([ex, ez + 800]);
    let [_, _, z] = *walker.walk(NORTH, 3).last().unwrap();
    #[allow(clippy::cast_precision_loss)]
    let wall = (ez + 300) as f32;
    assert!(
        z > wall && z < wall + 100.0,
        "Elden's wall let through to {z}"
    );
    // Both are their descriptors' boxes, generated from the art.
    let meshes = greyhaven_vale::base_definition();
    for parts in [ids::INN_PARTS, ids::MARSHAL_HOUSE_PARTS] {
        for id in parts {
            assert!(
                meshes.static_meshes().iter().any(|mesh| mesh.id == id),
                "{id} is not its art's collision"
            );
        }
    }
}
