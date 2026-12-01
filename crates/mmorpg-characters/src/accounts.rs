//! Account rosters (#1354, ADR 0017): which durable characters an authenticated
//! account owns.
//!
//! An account is the OpenID Connect principal a host verified: the token's issuer and
//! subject. Its roster is server-owned: a character joins it only when the host creates
//! the character for that account, with a server-assigned ID, and it never moves to
//! another account. A host checks the roster before it acquires the character's
//! exclusive lease, so a client naming another account's character ID gets nothing.
//!
//! The account's status lets the operator refuse it: `blocked` refuses every
//! credential, `revoked_before` every credential issued at or before that instant.
//! Committed profile facts (the level) come from the [`CharacterStore`](crate::CharacterStore)'s
//! committed record, never from a live zone.

use std::collections::BTreeMap;
use std::fmt;

use mmorpg_core::{CharacterId, ClassChoice};

use crate::StoreError;

/// The most characters one account may own.
pub const MAX_ACCOUNT_CHARACTERS: usize = 8;
/// OpenID Connect issuer identifiers are HTTPS URLs; this bounds what a host stores.
pub const MAX_ISSUER_BYTES: usize = 256;
/// OpenID Connect limits `sub` to 255 ASCII characters.
pub const MAX_SUBJECT_BYTES: usize = 255;

/// A verified OpenID Connect principal: the issuer and the subject it names.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AccountId {
    issuer: String,
    subject: String,
}

impl AccountId {
    pub fn new(issuer: impl Into<String>, subject: impl Into<String>) -> Result<Self, RosterError> {
        let (issuer, subject) = (issuer.into(), subject.into());
        let printable = |value: &str| value.bytes().all(|byte| (0x21..0x7f).contains(&byte));
        if issuer.is_empty() || issuer.len() > MAX_ISSUER_BYTES || !printable(&issuer) {
            return Err(RosterError::Invalid("account issuer"));
        }
        if subject.is_empty() || subject.len() > MAX_SUBJECT_BYTES || !printable(&subject) {
            return Err(RosterError::Invalid("account subject"));
        }
        Ok(Self { issuer, subject })
    }

    #[must_use]
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.issuer, self.subject)
    }
}

/// The operator's standing for an account. The default admits every credential.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AccountStatus {
    /// Refuses every credential until unblocked.
    pub blocked: bool,
    /// Refuses credentials issued at or before this Unix second.
    pub revoked_before: Option<u64>,
}

impl AccountStatus {
    /// Whether a credential issued at `issued_at` (Unix seconds) may act for the account.
    #[must_use]
    pub fn admits(&self, issued_at: u64) -> bool {
        !self.blocked
            && self
                .revoked_before
                .is_none_or(|revoked| issued_at > revoked)
    }
}

/// One roster character, with its committed level once it has been saved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RosterCharacter {
    pub character_id: CharacterId,
    /// Class and sex chosen at creation.
    pub class: ClassChoice,
    /// The committed record's level; `None` before its first commit.
    pub level: Option<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RosterError {
    /// A malformed account or character field.
    Invalid(&'static str),
    /// The account already owns [`MAX_ACCOUNT_CHARACTERS`].
    Full,
    /// The character ID is already in use (by any account or stored character).
    Taken,
    /// The character store or its backend failed.
    Store(StoreError),
}

impl fmt::Display for RosterError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(field) => write!(formatter, "invalid {field}"),
            Self::Full => write!(
                formatter,
                "the account already has {MAX_ACCOUNT_CHARACTERS} characters"
            ),
            Self::Taken => formatter.write_str("the character ID is already in use"),
            Self::Store(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for RosterError {}

impl From<StoreError> for RosterError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// The server-owned account rosters and account standing.
pub trait AccountRoster {
    /// The account's standing; the default for an account never seen.
    fn status(&mut self, account: &AccountId) -> Result<AccountStatus, RosterError>;

    /// Replaces the account's standing.
    fn set_status(&mut self, account: &AccountId, status: AccountStatus)
    -> Result<(), RosterError>;

    /// The account's characters, oldest first.
    fn characters(&mut self, account: &AccountId) -> Result<Vec<RosterCharacter>, RosterError>;

    /// Adds `character` to the account's roster. Fails with [`RosterError::Full`] at
    /// [`MAX_ACCOUNT_CHARACTERS`] and with [`RosterError::Taken`] when any roster or stored
    /// character already uses the ID.
    fn create(
        &mut self,
        account: &AccountId,
        character: &CharacterId,
        class: ClassChoice,
    ) -> Result<(), RosterError>;

    /// The account that owns `character` and its class, if any account does.
    fn owner(
        &mut self,
        character: &CharacterId,
    ) -> Result<Option<(AccountId, ClassChoice)>, RosterError>;
}

/// Rosters held in memory: tests and single-process tools. Levels are unknown.
#[derive(Debug, Default)]
pub struct MemoryRoster {
    statuses: BTreeMap<AccountId, AccountStatus>,
    owners: BTreeMap<CharacterId, (AccountId, ClassChoice)>,
    rosters: BTreeMap<AccountId, Vec<CharacterId>>,
}

impl AccountRoster for MemoryRoster {
    fn status(&mut self, account: &AccountId) -> Result<AccountStatus, RosterError> {
        Ok(self.statuses.get(account).copied().unwrap_or_default())
    }

    fn set_status(
        &mut self,
        account: &AccountId,
        status: AccountStatus,
    ) -> Result<(), RosterError> {
        self.statuses.insert(account.clone(), status);
        Ok(())
    }

    fn characters(&mut self, account: &AccountId) -> Result<Vec<RosterCharacter>, RosterError> {
        Ok(self
            .rosters
            .get(account)
            .into_iter()
            .flatten()
            .map(|id| RosterCharacter {
                character_id: id.clone(),
                class: self.owners[id].1,
                level: None,
            })
            .collect())
    }

    fn create(
        &mut self,
        account: &AccountId,
        character: &CharacterId,
        class: ClassChoice,
    ) -> Result<(), RosterError> {
        if self.owners.contains_key(character) {
            return Err(RosterError::Taken);
        }
        let roster = self.rosters.entry(account.clone()).or_default();
        if roster.len() >= MAX_ACCOUNT_CHARACTERS {
            return Err(RosterError::Full);
        }
        roster.push(character.clone());
        self.owners
            .insert(character.clone(), (account.clone(), class));
        Ok(())
    }

    fn owner(
        &mut self,
        character: &CharacterId,
    ) -> Result<Option<(AccountId, ClassChoice)>, RosterError> {
        Ok(self.owners.get(character).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{PlayerClass, Sex};

    fn warden() -> ClassChoice {
        ClassChoice {
            class: PlayerClass::Warden,
            sex: Sex::Female,
        }
    }

    #[test]
    fn rosters_are_exclusive_bounded_and_ordered() {
        let mut roster = MemoryRoster::default();
        let alice = AccountId::new("https://id.example", "alice").unwrap();
        let mallory = AccountId::new("https://id.example", "mallory").unwrap();
        let first = CharacterId::new("first").unwrap();
        roster.create(&alice, &first, warden()).unwrap();
        assert_eq!(
            roster.create(&mallory, &first, warden()),
            Err(RosterError::Taken)
        );
        for index in 1..MAX_ACCOUNT_CHARACTERS {
            let id = CharacterId::new(format!("more-{index}")).unwrap();
            roster.create(&alice, &id, warden()).unwrap();
        }
        let extra = CharacterId::new("extra").unwrap();
        assert_eq!(
            roster.create(&alice, &extra, warden()),
            Err(RosterError::Full)
        );
        let listed = roster.characters(&alice).unwrap();
        assert_eq!(listed.len(), MAX_ACCOUNT_CHARACTERS);
        assert_eq!(listed[0].character_id, first);
        assert_eq!(roster.owner(&first).unwrap().unwrap().0, alice);
        assert!(roster.characters(&mallory).unwrap().is_empty());
    }

    #[test]
    fn standing_refuses_blocked_accounts_and_revoked_credentials() {
        assert!(AccountStatus::default().admits(0));
        let revoked = AccountStatus {
            blocked: false,
            revoked_before: Some(100),
        };
        assert!(!revoked.admits(99));
        assert!(!revoked.admits(100));
        assert!(revoked.admits(101));
        let blocked = AccountStatus {
            blocked: true,
            revoked_before: None,
        };
        assert!(!blocked.admits(u64::MAX));
        assert!(AccountId::new("", "x").is_err());
        assert!(AccountId::new("https://id.example", "with space").is_err());
    }
}
