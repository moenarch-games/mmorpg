//! A limit on failed authentication per client address (ADR 0021): after
//! [`MAX_FAILURES`] refused credentials within [`WINDOW_SECS`], that client's API requests answer
//! 429 until the window ends. Credentials are random secrets, so this only keeps guessing and
//! account-service load bounded; it never locks out other clients.
use std::collections::HashMap;
use std::sync::Mutex;

pub const MAX_FAILURES: u32 = 20;
pub const WINDOW_SECS: u64 = 60;
const MAX_CLIENTS: usize = 16_384;

#[derive(Default)]
pub struct FailureLimit {
    /// Per client: when its window started and how many failures it has seen in it.
    clients: Mutex<HashMap<String, (u64, u32)>>,
}

impl FailureLimit {
    /// Whether `client` has used up its failures at `now` (Unix seconds).
    pub fn blocked(&self, client: &str, now: u64) -> bool {
        self.lock()
            .get(client)
            .is_some_and(|&(start, failures)| now < start + WINDOW_SECS && failures >= MAX_FAILURES)
    }

    /// Records one refused credential of `client` at `now`.
    pub fn fail(&self, client: &str, now: u64) {
        let mut clients = self.lock();
        if clients.len() >= MAX_CLIENTS && !clients.contains_key(client) {
            clients.retain(|_, &mut (start, _)| now < start + WINDOW_SECS);
            if clients.len() >= MAX_CLIENTS {
                clients.clear();
            }
        }
        let entry = clients.entry(client.to_owned()).or_insert((now, 0));
        if now >= entry.0 + WINDOW_SECS {
            *entry = (now, 0);
        }
        entry.1 = entry.1.saturating_add(1);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, (u64, u32)>> {
        self.clients
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
