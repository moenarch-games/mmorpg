//! Named points where a debug build of a zone host can be made to die
//! (#1139): `MMORPG_CRASH_AT=<point>` aborts the process the first time it
//! reaches that point, as a crash would, without unwinding or saving. The
//! process-level handoff crash tests kill a host this way at each transfer
//! phase. Release builds never read the variable.
//!
//! Points, in a transfer's order: `source-frozen`, `source-begun`,
//! `source-prepared`, `destination-staged`, `destination-accepted`,
//! `destination-lease-moved`, `source-accepted`, `destination-activated`.

/// Aborts the process when `MMORPG_CRASH_AT` names `point` (debug builds only).
pub fn reached(point: &str) {
    #[cfg(debug_assertions)]
    {
        static TARGET: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        let target = TARGET.get_or_init(|| std::env::var(crate::settings::hooks::CRASH_AT).ok());
        if target.as_deref() == Some(point) {
            eprintln!("crash point {point} reached: aborting");
            std::process::abort();
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = point;
}
