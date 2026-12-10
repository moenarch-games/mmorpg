// Unsafe code is denied: the one exception is the persistent pipeline cache (#1837), whose bytes
// wgpu can only take from the caller's word that they are its own (`graphics::pipeline_cache`).
#![deny(unsafe_code)]
//! On `wasm32` only the presentation, rendering and picking modules build (#1291, #1382): what
//! `graphics::SceneRenderer` needs to draw a zone from its projections, without the window,
//! input, interface, audio, network or settings of the desktop application. The browser page
//! keeps those and draws its world through `graphics::page`.

#[cfg(not(target_arch = "wasm32"))]
pub mod account_characters;
#[cfg(not(target_arch = "wasm32"))]
mod account_signin;
#[cfg(not(target_arch = "wasm32"))]
pub mod audio;
#[cfg(not(target_arch = "wasm32"))]
pub mod autopilot;
#[cfg(not(target_arch = "wasm32"))]
pub mod bindings;
pub mod bundled;
pub mod camera;
#[cfg(not(target_arch = "wasm32"))]
pub mod controls;
pub mod environment;
#[cfg(not(target_arch = "wasm32"))]
pub mod gamepad;
pub mod graphics;
pub mod ground;
#[cfg(not(target_arch = "wasm32"))]
pub mod guest_identity;
#[cfg(not(target_arch = "wasm32"))]
pub mod hosting;
pub mod hud;
#[cfg(not(target_arch = "wasm32"))]
pub mod interaction;
pub mod load_graph;
pub mod nature;
#[cfg(not(target_arch = "wasm32"))]
pub mod network;
#[cfg(not(target_arch = "wasm32"))]
pub mod online_identity;
pub mod picking;
pub mod presentation;
#[cfg(not(target_arch = "wasm32"))]
pub mod roster;
#[cfg(not(target_arch = "wasm32"))]
pub mod session;
#[cfg(not(target_arch = "wasm32"))]
pub mod settings;
#[cfg(not(target_arch = "wasm32"))]
pub mod shared_assets;
mod srgb;
pub mod stage;
#[cfg(not(target_arch = "wasm32"))]
pub mod ui;
pub mod world;
#[cfg(not(target_arch = "wasm32"))]
pub mod world_controls;

/// The unit labels the presentation lays out; the rest of the interface is the desktop's.
#[cfg(target_arch = "wasm32")]
pub mod ui {
    pub mod world_labels;
}

pub type ClientError = Box<dyn std::error::Error + Send + Sync>;
