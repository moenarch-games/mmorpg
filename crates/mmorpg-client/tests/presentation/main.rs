//! mmorpg-client integration tests: what the native client draws, its world and units against
//! the browser's, the resources it uploads and its camera.
//!
//! One test binary per theme instead of one per file (#1326, as mmorpg-core's #1087): each
//! former `tests/<name>.rs` is the module `<name>`, so its tests are `<name>::<test>`.

#[path = "../support/draw_comparison.rs"]
mod comparison;
#[path = "../support/world_reference.rs"]
mod reference;

mod native_presentation_parity;
mod native_presentation_resources;
mod native_session_camera;
mod native_world_frame_parity;
mod native_world_reference;
mod presentation;
mod streamed_art;
mod unit_models;
mod world;
