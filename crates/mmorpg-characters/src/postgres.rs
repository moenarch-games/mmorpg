//! The production character backend (TECH-002): entries in the shared
//! PostgreSQL deployment, in the `mmorpg_characters` schema.
//!
//! Each character is one row holding its encoded [`Entry`](crate::Entry)
//! bytes, so the lease rules and the strict entry format stay in
//! [`CharacterStore`](crate::CharacterStore). An update runs in one
//! transaction under a per-character advisory lock, so updates from several
//! hosts serialize — also for a character that has no row yet — and a failed
//! update leaves the row as it was. Every statement is bounded by the
//! connection's statement and lock timeouts and can be cancelled from another
//! thread through [`PostgresEntries::canceller`].
//!
//! The schema is versioned by [`MIGRATIONS`]; [`migrate`] applies them with a
//! privileged role, and [`PostgresEntries::connect`] refuses a database whose
//! schema is not exactly the version this build expects.
//!
//! [`PostgresEntries::transaction`] composes the same character transitions with
//! caller-owned journal/grant SQL in one PostgreSQL transaction (TECH-005).
//! [`CharacterStore::commit_at_revision`] checks the expected committed revision
//! under the same per-character lock as the lease/generation fence. The callback
//! returns only after commit; an error rolls back its character and journal work.
//! Failed SQL/entry updates poison the composition even when accidentally caught.
//! Characters announced with [`CharacterStore::prefetch`] are locked and read in two
//! statements and written in one, however many there are (#1359).
//! A commit transport failure is uncertain and must be resolved by the journal's
//! stable transaction identity before the host acknowledges a durable outcome.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::Duration;

use mmorpg_core::CharacterId;
use mmorpg_postgres::{Canceller, Target};
use postgres::{Client, GenericClient, Transaction};

use crate::{CharacterStore, EntryBackend, EntryChange, StoreError};

/// The schema migrations, in order; version `n` is `MIGRATIONS[n - 1]`.
pub const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_entries.sql"),
    include_str!("../migrations/0002_accounts.sql"),
];

/// The schema version this build reads and writes.
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
pub const SCHEMA_VERSION: i32 = MIGRATIONS.len() as i32;

/// Serializes migrators across hosts (`pg_advisory_xact_lock` key).
const MIGRATION_LOCK: i64 = 0x4d4d_4348_4d49_4752; // "MMCHMIGR"

pub struct PostgresEntries {
    client: RefCell<Client>,
    canceller: Canceller,
}

impl PostgresEntries {
    /// Connects to `url` (a libpq URL or key/value string), with TLS when its
    /// `sslmode` asks for it. `timeout` bounds connecting and every later
    /// statement and lock wait. Never migrates: a database whose schema is not
    /// this build's is refused.
    pub fn connect(url: &str, timeout: Duration) -> Result<Self, StoreError> {
        let mut target = Target::parse(url).map_err(backend)?;
        target.config_mut().connect_timeout(timeout);
        let mmorpg_postgres::Connection {
            mut client,
            canceller,
        } = target.connect().map_err(backend)?;
        let millis = timeout.as_millis().max(1);
        client
            .batch_execute(&format!(
                "SET statement_timeout = {millis}; SET lock_timeout = {millis}"
            ))
            .map_err(backend)?;
        mmorpg_postgres::require_schema(&mut client, "mmorpg_characters", SCHEMA_VERSION)
            .map_err(backend)?;
        Ok(Self {
            client: RefCell::new(client),
            canceller,
        })
    }

    /// Composes character transitions and caller-owned journal/grant SQL in one
    /// database transaction. Every entry operation uses the existing store rules.
    /// Failed entry updates and SQL operations abort the composition even if caught.
    /// Run on a blocking worker; configured statement/lock bounds still apply.
    pub fn transaction<R>(
        &mut self,
        apply: impl FnOnce(&mut CharacterStore<PostgresTransactionEntries<'_>>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let mut client = self.client.borrow_mut();
        let transaction = client.transaction().map_err(backend)?;
        let mut store = CharacterStore::new(PostgresTransactionEntries {
            transaction: RefCell::new(transaction),
            failure: RefCell::new(None),
            prefetched: RefCell::new(BTreeMap::new()),
            pending: RefCell::new(BTreeMap::new()),
            statements: Cell::new(0),
        });
        let result = apply(&mut store)?;
        if let Some(error) = store.backend.failure.borrow_mut().take() {
            return Err(error);
        }
        // PostgreSQL COMMIT on an aborted transaction can report a successful
        // ROLLBACK. Detect SQL errors swallowed inside a caller's SQL callback.
        store.backend.with_sql(|transaction| {
            transaction.simple_query("SELECT 1").map_err(backend)?;
            Ok(())
        })?;
        store
            .backend
            .transaction
            .into_inner()
            .commit()
            .map_err(backend)?;
        Ok(result)
    }

    /// Cancels the statement this backend is running, from any thread.
    #[must_use]
    pub fn canceller(&self) -> Canceller {
        self.canceller.clone()
    }
}

/// Applies every migration `client`'s database lacks, in one transaction
/// that concurrent migrators wait for. Fails on a database newer than this
/// build.
pub fn migrate(client: &mut Client) -> Result<(), StoreError> {
    let mut transaction = client.transaction().map_err(backend)?;
    transaction
        .execute("SELECT pg_advisory_xact_lock($1)", &[&MIGRATION_LOCK])
        .map_err(backend)?;
    transaction
        .batch_execute(
            "CREATE SCHEMA IF NOT EXISTS mmorpg_characters;
             CREATE TABLE IF NOT EXISTS mmorpg_characters.migrations (
               version integer PRIMARY KEY,
               applied_at timestamptz NOT NULL DEFAULT now()
             )",
        )
        .map_err(backend)?;
    let newest: Option<i32> = transaction
        .query_one("SELECT max(version) FROM mmorpg_characters.migrations", &[])
        .map_err(backend)?
        .get(0);
    let newest = newest.unwrap_or(0);
    if newest > SCHEMA_VERSION {
        return Err(StoreError::Backend(format!(
            "character schema is at version {newest}, newer than this build's {SCHEMA_VERSION}"
        )));
    }
    for (version, migration) in (1..)
        .zip(MIGRATIONS)
        .skip(usize::try_from(newest).map_err(backend)?)
    {
        transaction.batch_execute(migration).map_err(backend)?;
        transaction
            .execute(
                "INSERT INTO mmorpg_characters.migrations (version) VALUES ($1)",
                &[&version],
            )
            .map_err(backend)?;
    }
    transaction.commit().map_err(backend)
}

impl EntryBackend for PostgresEntries {
    fn read(&self, id: &CharacterId) -> Result<Option<Vec<u8>>, StoreError> {
        read_entry(&mut *self.client.borrow_mut(), id)
    }

    fn update(&mut self, id: &CharacterId, change: &mut EntryChange<'_>) -> Result<(), StoreError> {
        let mut client = self.client.borrow_mut();
        let mut transaction = client.transaction().map_err(backend)?;
        update_entry(&mut transaction, id, change)?;
        transaction.commit().map_err(backend)
    }
}

/// Entry backend scoped to a single caller-composed PostgreSQL transaction.
/// It cannot outlive or independently commit the enclosing composition.
///
/// Characters announced with [`EntryBackend::prefetch`] are locked and read in two statements,
/// whatever their number, and their updates are buffered and written in one statement before
/// any other SQL of the transaction runs and before it commits. A durable commit of `n`
/// characters then costs a constant number of round trips instead of three statements each
/// (#1359: with the database 5 ms away a 16-player zone spent ~0.7 s per commit).
pub struct PostgresTransactionEntries<'a> {
    transaction: RefCell<Transaction<'a>>,
    failure: RefCell<Option<StoreError>>,
    /// Prefetched characters' entries as this transaction sees them (`None`: no row yet).
    prefetched: RefCell<BTreeMap<String, Option<Vec<u8>>>>,
    /// Updates of prefetched characters not yet sent.
    pending: RefCell<BTreeMap<String, Vec<u8>>>,
    statements: Cell<u64>,
}

impl<'a> PostgresTransactionEntries<'a> {
    /// Executes caller-owned journal/grant operations on the same transaction.
    /// Character entry transitions must go through `CharacterStore`. Buffered character
    /// updates are written first, so caller SQL sees them.
    pub fn with_sql<R>(
        &self,
        apply: impl FnOnce(&mut Transaction<'a>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let result = self
            .flush()
            .and_then(|()| apply(&mut self.transaction.borrow_mut()));
        self.poison(result)
    }

    /// SQL statements the character entries issued in this transaction (not caller SQL): the
    /// round trips a prefetched batch saves are counted here.
    #[must_use]
    pub fn statements(&self) -> u64 {
        self.statements.get()
    }

    fn poison<R>(&self, result: Result<R, StoreError>) -> Result<R, StoreError> {
        if let Err(error) = &result {
            self.failure
                .borrow_mut()
                .get_or_insert_with(|| error.clone());
        }
        result
    }

    /// Writes the buffered updates of prefetched characters in one statement.
    fn flush(&self) -> Result<(), StoreError> {
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        if pending.is_empty() {
            return Ok(());
        }
        let (ids, entries): (Vec<String>, Vec<Vec<u8>>) = pending.into_iter().unzip();
        self.statements.set(self.statements.get() + 1);
        let result = self
            .transaction
            .borrow_mut()
            .execute(
                "INSERT INTO mmorpg_characters.entries (character_id, entry)
                 SELECT * FROM unnest($1::text[], $2::bytea[])
                 ON CONFLICT (character_id) DO UPDATE SET entry = EXCLUDED.entry",
                &[&ids, &entries],
            )
            .map(drop)
            .map_err(backend);
        self.poison(result)
    }
}

impl EntryBackend for PostgresTransactionEntries<'_> {
    fn read(&self, id: &CharacterId) -> Result<Option<Vec<u8>>, StoreError> {
        if let Some(entry) = self.prefetched.borrow().get(id.as_str()) {
            return Ok(entry.clone());
        }
        self.statements.set(self.statements.get() + 1);
        self.with_sql(|transaction| read_entry(transaction, id))
    }

    fn update(&mut self, id: &CharacterId, change: &mut EntryChange<'_>) -> Result<(), StoreError> {
        let current = self.prefetched.borrow().get(id.as_str()).cloned();
        let Some(current) = current else {
            self.statements.set(self.statements.get() + 3);
            return self.with_sql(|transaction| update_entry(transaction, id, change));
        };
        // Already locked and read in this transaction: derive the next entry now, send it
        // with the batch. A failed change poisons the transaction as a failed statement would.
        let next = self.poison(change(current.as_deref()))?;
        self.prefetched
            .borrow_mut()
            .insert(id.to_string(), Some(next.clone()));
        self.pending.borrow_mut().insert(id.to_string(), next);
        Ok(())
    }

    fn prefetch(&mut self, ids: &[CharacterId]) -> Result<(), StoreError> {
        let mut keys: Vec<String> = ids
            .iter()
            .map(ToString::to_string)
            .filter(|key| !self.prefetched.borrow().contains_key(key))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        if keys.is_empty() {
            return Ok(());
        }
        self.statements.set(self.statements.get() + 2);
        let rows = self.with_sql(|transaction| {
            // The same per-character advisory locks `update_entry` takes, in key order, then
            // one read under all of them (a later statement: it sees what committed first).
            transaction
                .query(
                    "SELECT pg_advisory_xact_lock(hashtextextended(key, 0))
                     FROM unnest($1::text[]) WITH ORDINALITY AS locks(key, position)
                     ORDER BY position",
                    &[&keys],
                )
                .map_err(backend)?;
            transaction
                .query(
                    "SELECT character_id, entry FROM mmorpg_characters.entries
                     WHERE character_id = ANY($1)",
                    &[&keys],
                )
                .map_err(backend)
        })?;
        let mut found: BTreeMap<String, Vec<u8>> = rows
            .into_iter()
            .map(|row| (row.get(0), row.get(1)))
            .collect();
        let mut prefetched = self.prefetched.borrow_mut();
        for key in keys {
            let entry = found.remove(&key);
            prefetched.insert(key, entry);
        }
        Ok(())
    }
}

fn read_entry(
    client: &mut impl GenericClient,
    id: &CharacterId,
) -> Result<Option<Vec<u8>>, StoreError> {
    Ok(client
        .query_opt(
            "SELECT entry FROM mmorpg_characters.entries WHERE character_id = $1",
            &[&id.to_string()],
        )
        .map_err(backend)?
        .map(|row| row.get(0)))
}

fn update_entry(
    transaction: &mut impl GenericClient,
    id: &CharacterId,
    change: &mut EntryChange<'_>,
) -> Result<(), StoreError> {
    let key = id.to_string();
    transaction
        .execute(
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
            &[&key],
        )
        .map_err(backend)?;
    let current = read_entry(transaction, id)?;
    let next = change(current.as_deref())?;
    transaction
        .execute(
            "INSERT INTO mmorpg_characters.entries (character_id, entry) VALUES ($1, $2)
         ON CONFLICT (character_id) DO UPDATE SET entry = EXCLUDED.entry",
            &[&key, &next],
        )
        .map_err(backend)?;
    Ok(())
}

fn backend(error: impl Into<Failure>) -> StoreError {
    StoreError::Backend(error.into().0)
}

/// A backend failure's message, with the server's reason for database errors.
struct Failure(String);

impl From<postgres::Error> for Failure {
    fn from(error: postgres::Error) -> Self {
        Self(match error.as_db_error() {
            Some(db) => format!("{error}: {}", db.message()),
            None => error.to_string(),
        })
    }
}

impl From<mmorpg_postgres::ConnectError> for Failure {
    fn from(error: mmorpg_postgres::ConnectError) -> Self {
        Self(error.to_string())
    }
}

impl From<std::num::TryFromIntError> for Failure {
    fn from(error: std::num::TryFromIntError) -> Self {
        Self(error.to_string())
    }
}

/// The production account rosters (#1354, ADR 0017), in the same database and
/// schema as the character entries. Roster changes serialize per account under a
/// row lock; a character ID belongs to one roster row, so ownership is exclusive.
pub struct PostgresRoster {
    store: crate::CharacterStore<PostgresEntries>,
}

impl PostgresRoster {
    /// Connects like [`PostgresEntries::connect`], refusing a database whose schema
    /// is not this build's.
    pub fn connect(url: &str, timeout: Duration) -> Result<Self, StoreError> {
        Ok(Self {
            store: crate::CharacterStore::new(PostgresEntries::connect(url, timeout)?),
        })
    }

    fn sql<R>(
        &self,
        apply: impl FnOnce(&mut Client) -> Result<R, postgres::Error>,
    ) -> Result<R, crate::RosterError> {
        apply(&mut self.store.backend().client.borrow_mut()).map_err(|error| backend(error).into())
    }
}

fn appearance_class(appearance: i16) -> Result<mmorpg_core::ClassChoice, crate::RosterError> {
    u32::try_from(appearance)
        .ok()
        .and_then(mmorpg_core::ClassChoice::from_appearance)
        .ok_or_else(|| StoreError::Corrupt("roster class".into()).into())
}

impl crate::AccountRoster for PostgresRoster {
    fn status(
        &mut self,
        account: &crate::AccountId,
    ) -> Result<crate::AccountStatus, crate::RosterError> {
        let row = self.sql(|client| {
            client.query_opt(
                "SELECT blocked, revoked_before FROM mmorpg_characters.accounts
                 WHERE issuer = $1 AND subject = $2",
                &[&account.issuer(), &account.subject()],
            )
        })?;
        Ok(match row {
            None => crate::AccountStatus::default(),
            Some(row) => crate::AccountStatus {
                blocked: row.get(0),
                revoked_before: row
                    .get::<_, Option<i64>>(1)
                    .map(|seconds| u64::try_from(seconds).unwrap_or(0)),
            },
        })
    }

    fn set_status(
        &mut self,
        account: &crate::AccountId,
        status: crate::AccountStatus,
    ) -> Result<(), crate::RosterError> {
        let revoked = status
            .revoked_before
            .map(|seconds| i64::try_from(seconds).unwrap_or(i64::MAX));
        self.sql(|client| {
            client.execute(
                "INSERT INTO mmorpg_characters.accounts (issuer, subject, blocked, revoked_before)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (issuer, subject)
                 DO UPDATE SET blocked = EXCLUDED.blocked, revoked_before = EXCLUDED.revoked_before",
                &[&account.issuer(), &account.subject(), &status.blocked, &revoked],
            )
        })?;
        Ok(())
    }

    fn characters(
        &mut self,
        account: &crate::AccountId,
    ) -> Result<Vec<crate::RosterCharacter>, crate::RosterError> {
        let rows = self.sql(|client| {
            client.query(
                "SELECT character_id, appearance FROM mmorpg_characters.account_characters
                 WHERE issuer = $1 AND subject = $2 ORDER BY slot",
                &[&account.issuer(), &account.subject()],
            )
        })?;
        rows.into_iter()
            .map(|row| {
                let character_id = CharacterId::new(row.get::<_, String>(0))
                    .map_err(|_| StoreError::Corrupt("roster character ID".into()))?;
                // The committed profile, read through the store's own rules (TECH-002).
                let level = self
                    .store
                    .committed(&character_id)?
                    .map(|committed| committed.record.level);
                Ok(crate::RosterCharacter {
                    character_id,
                    class: appearance_class(row.get(1))?,
                    level,
                })
            })
            .collect()
    }

    fn create(
        &mut self,
        account: &crate::AccountId,
        character: &CharacterId,
        class: mmorpg_core::ClassChoice,
    ) -> Result<(), crate::RosterError> {
        let appearance = i16::try_from(class.appearance())
            .map_err(|_| crate::RosterError::Invalid("character class"))?;
        let mut client = self.store.backend().client.borrow_mut();
        let mut transaction = client.transaction().map_err(backend)?;
        let created = (|| -> Result<Result<(), crate::RosterError>, postgres::Error> {
            transaction.execute(
                "INSERT INTO mmorpg_characters.accounts (issuer, subject) VALUES ($1, $2)
                 ON CONFLICT DO NOTHING",
                &[&account.issuer(), &account.subject()],
            )?;
            // Serializes this account's creations.
            transaction.execute(
                "SELECT 1 FROM mmorpg_characters.accounts
                 WHERE issuer = $1 AND subject = $2 FOR UPDATE",
                &[&account.issuer(), &account.subject()],
            )?;
            let count: i64 = transaction
                .query_one(
                    "SELECT count(*) FROM mmorpg_characters.account_characters
                     WHERE issuer = $1 AND subject = $2",
                    &[&account.issuer(), &account.subject()],
                )?
                .get(0);
            if usize::try_from(count).unwrap_or(usize::MAX) >= crate::MAX_ACCOUNT_CHARACTERS {
                return Ok(Err(crate::RosterError::Full));
            }
            // Never adopt a character stored before (a development or guest claim).
            let taken = transaction
                .query_opt(
                    "SELECT 1 FROM mmorpg_characters.entries WHERE character_id = $1
                     UNION ALL
                     SELECT 1 FROM mmorpg_characters.account_characters WHERE character_id = $1",
                    &[&character.as_str()],
                )?
                .is_some();
            if taken {
                return Ok(Err(crate::RosterError::Taken));
            }
            let slot = i32::try_from(count).unwrap_or(i32::MAX);
            transaction.execute(
                "INSERT INTO mmorpg_characters.account_characters
                   (character_id, issuer, subject, appearance, slot)
                 VALUES ($1, $2, $3, $4, $5)",
                &[
                    &character.as_str(),
                    &account.issuer(),
                    &account.subject(),
                    &appearance,
                    &slot,
                ],
            )?;
            Ok(Ok(()))
        })()
        .map_err(backend)?;
        created?;
        transaction.commit().map_err(backend)?;
        Ok(())
    }

    fn owner(
        &mut self,
        character: &CharacterId,
    ) -> Result<Option<(crate::AccountId, mmorpg_core::ClassChoice)>, crate::RosterError> {
        let row = self.sql(|client| {
            client.query_opt(
                "SELECT issuer, subject, appearance FROM mmorpg_characters.account_characters
                 WHERE character_id = $1",
                &[&character.as_str()],
            )
        })?;
        row.map(|row| {
            let account = crate::AccountId::new(row.get::<_, String>(0), row.get::<_, String>(1))
                .map_err(|_| StoreError::Corrupt("roster account".into()))?;
            Ok((account, appearance_class(row.get(2))?))
        })
        .transpose()
    }
}
