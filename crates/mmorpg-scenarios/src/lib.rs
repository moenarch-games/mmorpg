#![forbid(unsafe_code)]
//! Deterministic headless scenario runners.
//!
//! The `bots` and `control-plane` tools compose the zone host, session runtime, protocol and control
//! plane deterministically; `load` drives real hosts over WebTransport for wall-clock
//! capacity evidence (#1359); `party_pve` is the client-coordinated party PvE experiment (#1512). None adds
//! gameplay, session or ownership rules of its own.

pub mod bots;
pub mod control_plane;
pub mod load;
pub mod party_pve;
mod report;

pub use report::Report;
