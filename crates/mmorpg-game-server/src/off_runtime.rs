//! Dropping blocking PostgreSQL clients off the async runtime (#1430).
//!
//! A blocking `postgres::Client` closes its connection on its own runtime when dropped,
//! which panics ("Cannot start a runtime from within a runtime") on a thread that drives
//! async tasks. The handoff host's services own such clients and are shared with tasks
//! that the runtime cancels at shutdown, so whichever task drops the last reference may
//! run on a runtime thread: their clients drop on a plain thread instead.

use std::ops::{Deref, DerefMut};

/// Owns `T` and drops it on a plain thread, never on the calling runtime thread.
pub(crate) struct OffRuntime<T: Send + 'static>(Option<T>);

impl<T: Send + 'static> OffRuntime<T> {
    pub(crate) fn new(value: T) -> Self {
        Self(Some(value))
    }
}

impl<T: Send + 'static> Deref for OffRuntime<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.as_ref().expect("present until dropped")
    }
}

impl<T: Send + 'static> DerefMut for OffRuntime<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.as_mut().expect("present until dropped")
    }
}

impl<T: Send + 'static> Drop for OffRuntime<T> {
    fn drop(&mut self) {
        if let Some(value) = self.0.take() {
            let _ = std::thread::spawn(move || drop(value)).join();
        }
    }
}

/// Spawns `future`, dropping it (and the PostgreSQL clients it owns) off the runtime when
/// it is aborted or the runtime shuts down.
pub(crate) fn spawn_dropping_off_runtime<F>(future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    let mut owned = OffRuntime::new(Box::pin(future));
    tokio::spawn(async move { owned.as_mut().await })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Panics like a blocking PostgreSQL client when dropped on a runtime thread.
    struct BlockingClient(std::sync::mpsc::Sender<()>);
    impl Drop for BlockingClient {
        fn drop(&mut self) {
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(async {});
            let _ = self.0.send(());
        }
    }

    #[test]
    fn a_task_cancelled_at_runtime_shutdown_drops_its_client_off_the_runtime() {
        let (closed, receiver) = std::sync::mpsc::channel();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let client = OffRuntime::new(BlockingClient(closed));
            spawn_dropping_off_runtime(async move {
                let _client = client;
                std::future::pending::<()>().await;
            });
            tokio::task::yield_now().await;
        });
        drop(runtime);
        receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the client closed without panicking");
    }
}
