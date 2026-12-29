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

/// `work` of every index below `count` on `threads` threads, in index order whatever the thread
/// count.
fn parallel_map<T: Send>(threads: usize, count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots = std::sync::Mutex::new(
        std::iter::repeat_with(|| None)
            .take(count)
            .collect::<Vec<_>>(),
    );
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if index >= count {
                        break;
                    }
                    let result = work(index);
                    slots.lock().expect("no worker panicked")[index] = Some(result);
                }
            });
        }
    });
    let slots = slots.into_inner().expect("no worker panicked");
    slots
        .into_iter()
        .map(|slot| slot.expect("every index ran"))
        .collect()
}
