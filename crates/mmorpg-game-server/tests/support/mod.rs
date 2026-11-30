//! A PostgreSQL database of a process-level test's own (#1139): durable hosts keep their
//! zones' journals in it, so a test never meets another run's zones. Migrated by the zone
//! host's own migration step and dropped afterwards.
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct Database {
    admin: String,
    name: String,
    pub url: String,
}

impl Database {
    /// `None` without `MMORPG_CHARACTERS_POSTGRES_URL` (a URL-form login that may create
    /// databases). Blocks on its own thread, so async tests may call it.
    pub fn create(prefix: &str) -> Option<Self> {
        let admin = std::env::var("MMORPG_CHARACTERS_POSTGRES_URL").ok()?;
        std::thread::scope(|scope| scope.spawn(|| Self::create_with(&admin, prefix)).join())
            .unwrap()
    }

    fn create_with(admin: &str, prefix: &str) -> Option<Self> {
        let admin = admin.to_owned();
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
        let mut client = postgres::Client::connect(&admin, postgres::NoTls).unwrap();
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
        let migrated = Command::new(env!("CARGO_BIN_EXE_mmorpg-zone-host"))
            .env("MMORPG_PERSISTENCE_MODE", "migrate")
            .env("MMORPG_MIGRATION_DATABASE_URL", &url)
            .output()
            .unwrap();
        assert!(
            migrated.status.success(),
            "migration failed: {}",
            String::from_utf8_lossy(&migrated.stderr)
        );
        client
            .batch_execute("SELECT pg_advisory_unlock(1139)")
            .unwrap();
        Some(Self { admin, name, url })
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
                if let Ok(mut client) = postgres::Client::connect(&self.admin, postgres::NoTls) {
                    let _ = client.batch_execute(&format!(
                        "DROP DATABASE IF EXISTS {} WITH (FORCE)",
                        self.name
                    ));
                }
            });
        });
    }
}
