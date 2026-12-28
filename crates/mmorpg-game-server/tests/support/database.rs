//! A PostgreSQL database of a test's own (#1139): durable hosts keep their zones' journals
//! in it, so a test never meets another run's zones. Dropped afterwards, kept when the test
//! fails. The library's unit tests include this file too.
use mmorpg_postgres::connect;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct Database {
    admin: String,
    name: String,
    pub url: String,
}

impl Database {
    /// A database set up by `migrate`, which is given its URL. `None` without
    /// `MMORPG_CHARACTERS_POSTGRES_URL` (a URL-form login that may create databases). Blocks
    /// on its own thread, so async tests may call it.
    pub fn create(prefix: &str, migrate: impl FnOnce(&str) + Send) -> Option<Self> {
        let admin = std::env::var("MMORPG_CHARACTERS_POSTGRES_URL").ok()?;
        let created = std::thread::scope(|scope| {
            scope
                .spawn(|| Self::create_with(admin, prefix, migrate))
                .join()
        });
        Some(created.unwrap())
    }

    fn create_with(admin: String, prefix: &str, migrate: impl FnOnce(&str)) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let name = format!(
            "{prefix}_{}_{}_{nanos}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mut client = connect(&admin).unwrap();
        // Migrations create cluster-wide roles: one test database at a time.
        client
            .batch_execute("SELECT pg_advisory_lock(1139)")
            .unwrap();
        client
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .unwrap();
        let (base, query) = admin.split_once('?').unwrap_or((&admin, ""));
        let (server, _) = base.rsplit_once('/').unwrap();
        let url = if query.is_empty() {
            format!("{server}/{name}")
        } else {
            format!("{server}/{name}?{query}")
        };
        migrate(&url);
        client
            .batch_execute("SELECT pg_advisory_unlock(1139)")
            .unwrap();
        Self { admin, name, url }
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("test database kept: {}", self.name);
            return;
        }
        std::thread::scope(|scope| {
            scope.spawn(|| {
                if let Ok(mut client) = connect(&self.admin) {
                    let _ = client.batch_execute(&format!(
                        "DROP DATABASE IF EXISTS {} WITH (FORCE)",
                        self.name
                    ));
                }
            });
        });
    }
}
