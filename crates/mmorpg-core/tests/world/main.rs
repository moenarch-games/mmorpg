//! mmorpg-core integration tests: physics, movement, collision, terrain, water and props.
//!
//! One test binary per theme instead of one per file (#1087): each former
//! `tests/<name>.rs` is the module `<name>`, so its tests are `<name>::<test>`.

#[path = "../support/mod.rs"]
mod support;

mod appearance;
mod art_collision;
mod authored_collision;
mod boulders;
mod breakables;
mod cave;
mod climbing;
mod crossings;
mod delving_heights;
mod doors;
mod environmental_damage;
mod feel;
mod hills;
mod large_creatures;
mod line_of_sight;
mod movable_props;
mod movement;
mod physical_world;
mod physics_backend;
mod physique;
mod platforms;
mod posture;
mod ramps;
mod reset_character;
mod roll;
mod soft_locks;
mod structure_pathing;
mod structures;
mod stuck_sweep;
mod summoned_terrain;
mod traps;
mod vale_basin;
mod village_brook;
mod water;
mod water_current;
