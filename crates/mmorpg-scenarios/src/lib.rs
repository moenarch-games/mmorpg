#![forbid(unsafe_code)]
//! Deterministic headless scenario runners.
//!
//! The `bots` and `control-plane` tools compose the zone host, session runtime, protocol and control
//! plane deterministically; `load` drives real hosts over WebTransport for wall-clock
//! capacity evidence (#1359); `balance` is the
//! class-against-creature balance sheet (#1765); `fight_lab` is the bot fight lab of the fresh
//! fighting rules (#1906). None adds gameplay, session or ownership rules of its own.

pub mod balance;
pub mod bots;
pub mod control_plane;
pub mod fight_lab;
pub mod load;
mod report;

pub use report::Report;
