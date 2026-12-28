//! mmorpg-client integration tests: input and ability controls, the action bar and a client
//! connected to a real zone host.
//!
//! One test binary per theme instead of one per file (#1326, as mmorpg-core's #1087): each
//! former `tests/<name>.rs` is the module `<name>`, so its tests are `<name>::<test>`.

mod ability_slot;
mod connected_world;
mod native_ability_controls;
mod solo_combat;
