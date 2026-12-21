//! The PostgreSQL backend against a real server. Runs only with the
//! `postgres` feature and `MMORPG_CHARACTERS_POSTGRES_URL` set to a
//! disposable database (it is migrated and its entries are rewritten), e.g.
//! `docker run --rm -e POSTGRES_PASSWORD=pw -p 5432:5432 postgres:17` and
//! `postgres://postgres:pw@localhost/postgres`.
#![cfg(feature = "postgres")]

use std::sync::{Arc, Barrier};
use std::time::Duration;

use mmorpg_characters::postgres::migrate;
use mmorpg_characters::{CharacterStore, LeaseHolder, PostgresEntries, StoreError};
use mmorpg_core::{CharacterId, ClassChoice, PlayerClass, Sex, ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale;

const TIMEOUT: Duration = Duration::from_secs(5);

fn url() -> Option<String> {
    let url = std::env::var("MMORPG_CHARACTERS_POSTGRES_URL").ok()?;
    let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    migrate(&mut client).unwrap();
    // Twice: an applied migration is skipped.
    migrate(&mut client).unwrap();
    Some(url)
}

fn holder(zone: u32, epoch: u64) -> LeaseHolder {
    LeaseHolder {
        zone_id: ZoneId::new(zone),
        zone_epoch: epoch,
    }
}

/// A fresh character ID per run, so reruns against one database start clean.
fn fresh(name: &str) -> CharacterId {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    CharacterId::new(format!("{name}-{nanos}")).unwrap()
}

fn record(character: &CharacterId) -> mmorpg_core::CharacterRecord {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    zone.create_character(
        7,
        ClassChoice {
            class: PlayerClass::Warden,
            sex: Sex::Male,
        },
    )
    .unwrap();
    zone.capture_character(7, character.clone()).unwrap()
}

#[test]
fn leases_commits_and_fencing_hold_in_postgres() {
    let Some(url) = url() else { return };
    let mut store = CharacterStore::new(PostgresEntries::connect(&url, TIMEOUT).unwrap());
    let character = fresh("pg-lease");
    let first = store.acquire(&character, holder(1, 5)).unwrap();
    assert_eq!((first.revision, first.record.clone()), (0, None));
    assert_eq!(
        store.acquire(&character, holder(2, 9)),
        Err(StoreError::Leased(holder(1, 5)))
    );
    let saved = record(&character);
    assert_eq!(store.commit(&first.lease, &saved).unwrap(), 1);

    // Another host reads the committed record without the zone.
    let other = CharacterStore::new(PostgresEntries::connect(&url, TIMEOUT).unwrap());
    let committed = other.committed(&character).unwrap().unwrap();
    assert_eq!(
        (committed.record, committed.leased_by),
        (saved.clone(), Some(holder(1, 5)))
    );

    // A restarted epoch of the same zone fences its predecessor.
    let current = store.acquire(&character, holder(1, 6)).unwrap();
    assert_eq!(
        store.commit(&first.lease, &saved),
        Err(StoreError::StaleLease)
    );
    store.release(&current.lease, None).unwrap();
    assert_eq!(
        store.acquire(&character, holder(1, 5)),
        Err(StoreError::FencedEpoch(holder(1, 6)))
    );
}

#[test]
fn racing_hosts_never_both_acquire_in_postgres() {
    let Some(url) = url() else { return };
    let character = fresh("pg-race");
    let barrier = Arc::new(Barrier::new(8));
    let winners: usize = (0..8_u32)
        .map(|zone| {
            let (url, character, barrier) = (url.clone(), character.clone(), Arc::clone(&barrier));
            std::thread::spawn(move || {
                let mut store =
                    CharacterStore::new(PostgresEntries::connect(&url, TIMEOUT).unwrap());
                barrier.wait();
                usize::from(store.acquire(&character, holder(zone + 1, 1)).is_ok())
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .sum();
    assert_eq!(winners, 1);
}

#[test]
fn corrupt_rows_fail_closed() {
    let Some(url) = url() else { return };
    let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    let character = fresh("pg-corrupt");
    client
        .execute(
            "INSERT INTO mmorpg_characters.entries (character_id, entry) VALUES ($1, $2)",
            &[&character.to_string(), &b"MMCH\x09".to_vec()],
        )
        .unwrap();
    let mut store = CharacterStore::new(PostgresEntries::connect(&url, TIMEOUT).unwrap());
    assert!(matches!(
        store.committed(&character),
        Err(StoreError::Corrupt(_))
    ));
    assert!(matches!(
        store.acquire(&character, holder(1, 1)),
        Err(StoreError::Corrupt(_))
    ));
}

#[test]
fn character_and_journal_updates_commit_or_roll_back_together() {
    let Some(url) = url() else { return };
    let mut entries = PostgresEntries::connect(&url, TIMEOUT).unwrap();
    entries
        .transaction(|store| {
            store.backend().with_sql(|transaction| {
                transaction
                    .batch_execute(
                        "CREATE TEMP TABLE character_test_journal (id integer PRIMARY KEY)",
                    )
                    .map_err(|error| StoreError::Backend(error.to_string()))
            })
        })
        .unwrap();
    let character = fresh("pg-journal");
    let acquired = entries
        .transaction(|store| store.acquire(&character, holder(1, 1)))
        .unwrap();
    let saved = record(&character);
    let insert_journal =
        |store: &CharacterStore<mmorpg_characters::postgres::PostgresTransactionEntries<'_>>,
         id: i32| {
            store.backend().with_sql(|transaction| {
                transaction
                    .execute(
                        "INSERT INTO character_test_journal (id) VALUES ($1)",
                        &[&id],
                    )
                    .map_err(|error| StoreError::Backend(error.to_string()))?;
                Ok(())
            })
        };
    let aborted: Result<(), StoreError> = entries.transaction(|store| {
        insert_journal(store, 1)?;
        store.commit_at_revision(&acquired.lease, 0, &saved)?;
        Err(StoreError::Backend("abort after both writes".into()))
    });
    assert!(aborted.is_err());
    let observer = CharacterStore::new(PostgresEntries::connect(&url, TIMEOUT).unwrap());
    assert_eq!(observer.committed(&character).unwrap(), None);
    entries
        .transaction(|store| {
            store.backend().with_sql(|transaction| {
                let count: i64 = transaction
                    .query_one("SELECT count(*) FROM character_test_journal", &[])
                    .map_err(|error| StoreError::Backend(error.to_string()))?
                    .get(0);
                assert_eq!(count, 0);
                Ok(())
            })?;
            insert_journal(store, 1)?;
            store.commit_at_revision(&acquired.lease, 0, &saved)
        })
        .unwrap();
    assert_eq!(observer.committed(&character).unwrap().unwrap().revision, 1);

    // A caller cannot accidentally commit the journal after ignoring a failed
    // character compare-and-set in the same transaction.
    let error = entries
        .transaction(|store| {
            insert_journal(store, 2)?;
            let stale = store.commit_at_revision(&acquired.lease, 0, &saved);
            assert_eq!(
                stale,
                Err(StoreError::RevisionConflict {
                    expected: 0,
                    actual: 1
                })
            );
            Ok(())
        })
        .unwrap_err();
    assert_eq!(
        error,
        StoreError::RevisionConflict {
            expected: 0,
            actual: 1
        }
    );
    entries
        .transaction(|store| {
            store.backend().with_sql(|transaction| {
                let ids: Vec<i32> = transaction
                    .query("SELECT id FROM character_test_journal ORDER BY id", &[])
                    .map_err(|error| StoreError::Backend(error.to_string()))?
                    .into_iter()
                    .map(|row| row.get(0))
                    .collect();
                assert_eq!(ids, [1]);
                Ok(())
            })
        })
        .unwrap();
    assert_eq!(observer.committed(&character).unwrap().unwrap().revision, 1);

    // PostgreSQL's COMMIT command can otherwise silently roll back an aborted
    // transaction when SQL errors have been swallowed inside an application callback.
    let swallowed = entries.transaction(|store| {
        insert_journal(store, 3)?;
        store.backend().with_sql(|transaction| {
            assert!(transaction.simple_query("SELECT 1 / 0").is_err());
            Ok(())
        })
    });
    assert!(swallowed.is_err());
    entries
        .transaction(|store| {
            store.backend().with_sql(|transaction| {
                let count: i64 = transaction
                    .query_one("SELECT count(*) FROM character_test_journal", &[])
                    .map_err(|error| StoreError::Backend(error.to_string()))?
                    .get(0);
                assert_eq!(count, 1);
                Ok(())
            })
        })
        .unwrap();
}

#[test]
fn account_rosters_are_exclusive_bounded_and_list_committed_levels() {
    use mmorpg_characters::{
        AccountId, AccountRoster, AccountStatus, MAX_ACCOUNT_CHARACTERS, PostgresRoster,
        RosterError,
    };
    let Some(url) = url() else { return };
    let mut roster = PostgresRoster::connect(&url, TIMEOUT).unwrap();
    let nonce = fresh("account");
    let alice = AccountId::new("https://id.example", format!("alice-{nonce}")).unwrap();
    let mallory = AccountId::new("https://id.example", format!("mallory-{nonce}")).unwrap();
    let warden = ClassChoice {
        class: PlayerClass::Warden,
        sex: Sex::Male,
    };
    let first = fresh("roster-first");
    roster.create(&alice, &first, warden).unwrap();
    assert_eq!(
        roster.create(&mallory, &first, warden),
        Err(RosterError::Taken)
    );
    // A character stored before (a development claim) never joins a roster.
    let stored = fresh("roster-stored");
    let mut store = CharacterStore::new(PostgresEntries::connect(&url, TIMEOUT).unwrap());
    let lease = store.acquire(&stored, holder(1, 1)).unwrap().lease;
    store.release(&lease, None).unwrap();
    assert_eq!(
        roster.create(&alice, &stored, warden),
        Err(RosterError::Taken)
    );
    for index in 1..MAX_ACCOUNT_CHARACTERS {
        roster
            .create(&alice, &fresh(&format!("roster-{index}")), warden)
            .unwrap();
    }
    assert_eq!(
        roster.create(&alice, &fresh("roster-extra"), warden),
        Err(RosterError::Full)
    );
    // The committed level comes from the character store.
    let lease = store.acquire(&first, holder(1, 1)).unwrap().lease;
    let mut saved = record(&first);
    saved.level = 3;
    store.commit(&lease, &saved).unwrap();
    let listed = roster.characters(&alice).unwrap();
    assert_eq!(listed.len(), MAX_ACCOUNT_CHARACTERS);
    assert_eq!(
        (listed[0].character_id.clone(), listed[0].level),
        (first.clone(), Some(3))
    );
    assert_eq!(listed[1].level, None);
    assert_eq!(roster.owner(&first).unwrap(), Some((alice.clone(), warden)));
    assert!(roster.characters(&mallory).unwrap().is_empty());

    assert_eq!(roster.status(&alice).unwrap(), AccountStatus::default());
    let revoked = AccountStatus {
        blocked: true,
        revoked_before: Some(1_800_000_000),
    };
    roster.set_status(&alice, revoked).unwrap();
    assert_eq!(roster.status(&alice).unwrap(), revoked);
}

/// The records of `characters`, captured from one zone (building a zone per record is slow).
fn records(characters: &[CharacterId]) -> Vec<mmorpg_core::CharacterRecord> {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    let choice = ClassChoice {
        class: PlayerClass::Warden,
        sex: Sex::Male,
    };
    (0_u32..)
        .zip(characters)
        .map(|(player, character)| {
            zone.create_character(player, choice).unwrap();
            zone.capture_character(player, character.clone()).unwrap()
        })
        .collect()
}

/// The character statements one transaction issues to commit `count` characters (and
/// release the first), with or without announcing them first (#1359): a durable commit's
/// round trips must not grow with its characters, which a database a few milliseconds away
/// turns into seconds.
fn commit_statements(url: &str, count: usize, prefetch: bool) -> u64 {
    let mut entries = PostgresEntries::connect(url, TIMEOUT).unwrap();
    let characters: Vec<CharacterId> = (0..count)
        .map(|index| fresh(&format!("pg-batch-{index}")))
        .collect();
    let saved = records(&characters);
    let leases: Vec<_> = characters
        .iter()
        .map(|character| {
            entries
                .transaction(|store| store.acquire(character, holder(3, 1)))
                .unwrap()
                .lease
        })
        .collect();
    let statements = entries
        .transaction(|store| {
            if prefetch {
                store.prefetch(&characters)?;
            }
            for (lease, record) in leases.iter().zip(&saved) {
                assert_eq!(store.commit_at_revision(lease, 0, record)?, 1);
            }
            store.release(&leases[0], None)?;
            // Caller SQL sees the buffered writes: they are sent before it runs.
            let stored: i64 = store.backend().with_sql(|transaction| {
                Ok(transaction
                    .query_one(
                        "SELECT count(*) FROM mmorpg_characters.entries WHERE character_id = ANY($1)",
                        &[&characters.iter().map(ToString::to_string).collect::<Vec<_>>()],
                    )
                    .map_err(|error| StoreError::Backend(error.to_string()))?
                    .get(0))
            })?;
            assert_eq!(usize::try_from(stored).unwrap(), count);
            Ok(store.backend().statements())
        })
        .unwrap();
    let observer = CharacterStore::new(PostgresEntries::connect(url, TIMEOUT).unwrap());
    for (index, (character, record)) in characters.iter().zip(&saved).enumerate() {
        let committed = observer.committed(character).unwrap().unwrap();
        let held = (index > 0).then(|| holder(3, 1));
        assert_eq!(
            (committed.revision, &committed.record, committed.leased_by),
            (1, record, held)
        );
    }
    statements
}

#[test]
fn a_prefetched_commit_costs_the_same_statements_for_any_number_of_characters() {
    let Some(url) = url() else { return };
    // Lock, read and one write for every announced character.
    assert_eq!(commit_statements(&url, 1, true), 3);
    assert_eq!(commit_statements(&url, 16, true), 3);
    // One by one: a lock, a read and a write each, also for the release.
    assert_eq!(commit_statements(&url, 16, false), 3 * 17);
}

#[test]
fn a_prefetched_commit_rolls_back_and_fences_like_single_writes() {
    let Some(url) = url() else { return };
    let mut entries = PostgresEntries::connect(&url, TIMEOUT).unwrap();
    let characters = [fresh("pg-batch-abort"), fresh("pg-batch-stale")];
    let saved = records(&characters);
    let leases: Vec<_> = characters
        .iter()
        .map(|character| {
            entries
                .transaction(|store| store.acquire(character, holder(4, 1)))
                .unwrap()
                .lease
        })
        .collect();
    let observer = CharacterStore::new(PostgresEntries::connect(&url, TIMEOUT).unwrap());
    // An error after buffered writes rolls them back with the transaction.
    let aborted: Result<(), StoreError> = entries.transaction(|store| {
        store.prefetch(&characters)?;
        store.commit_at_revision(&leases[0], 0, &saved[0])?;
        Err(StoreError::Backend("abort after a buffered write".into()))
    });
    assert!(aborted.is_err());
    assert_eq!(observer.committed(&characters[0]).unwrap(), None);
    // A stale revision on a prefetched character fails the whole transaction even if the
    // caller ignores it, like a failed single write.
    let error = entries
        .transaction(|store| {
            store.prefetch(&characters)?;
            store.commit_at_revision(&leases[0], 0, &saved[0])?;
            let stale = store.commit_at_revision(&leases[1], 5, &saved[1]);
            assert_eq!(
                stale,
                Err(StoreError::RevisionConflict {
                    expected: 5,
                    actual: 0
                })
            );
            Ok(())
        })
        .unwrap_err();
    assert_eq!(
        error,
        StoreError::RevisionConflict {
            expected: 5,
            actual: 0
        }
    );
    assert_eq!(observer.committed(&characters[0]).unwrap(), None);
    // A lease taken over by a later epoch fences a prefetched write.
    entries
        .transaction(|store| store.acquire(&characters[1], holder(4, 2)))
        .unwrap();
    let fenced = entries.transaction(|store| {
        store.prefetch(&characters)?;
        store.commit_at_revision(&leases[1], 0, &saved[1])
    });
    assert_eq!(fenced, Err(StoreError::StaleLease));
}
