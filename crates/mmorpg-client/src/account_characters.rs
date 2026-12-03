//! Which account character a local roster slot plays on an account world (#1354).
//!
//! The world owns the account's roster; this file only remembers, per local slot, the
//! account characters it has played, so the slot resumes the same one. A slot that has
//! none adopts the account's oldest character of its class that no other local slot
//! plays (one created on another device), else the world creates a new one.
use mmorpg_client_model::account::Slots;
use mmorpg_core::{CharacterId, ClassChoice};
use mmorpg_protocol::account::RosterEntry;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
};

const FILE: &str = "account-characters.json";
const MAX_BYTES: usize = 131_072;

/// The ID token file the native client signs in with: a current OpenID Connect ID token
/// from the world's identity provider, kept fresh by the player's sign-in helper.
pub const TOKEN_FILE_VARIABLE: &str = "MMORPG_ACCOUNT_TOKEN_FILE";

pub(crate) fn load(directory: &Path) -> Result<Slots, String> {
    let bytes = match fs::read(directory.join(FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Slots::new()),
        Err(error) => return Err(error.to_string()),
    };
    if bytes.len() > MAX_BYTES {
        return Err("account character file is too large".into());
    }
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

/// The character `local_id` plays from `roster`, if it has or may adopt one.
#[must_use]
pub fn choose(
    slots: &Slots,
    local_id: &str,
    class: ClassChoice,
    roster: &[RosterEntry],
) -> Option<CharacterId> {
    mmorpg_client_model::account::choose(
        slots,
        local_id,
        roster
            .iter()
            .filter(|entry| entry.class == class)
            .map(|entry| &entry.character_id),
    )
}

/// [`choose`] over the remembered slots in `directory`.
pub fn chosen(
    directory: &Path,
    local_id: &str,
    class: ClassChoice,
    roster: &[RosterEntry],
) -> Result<Option<CharacterId>, String> {
    Ok(choose(&load(directory)?, local_id, class, roster))
}

/// Remembers that `local_id` plays `id`.
pub fn remember(directory: &Path, local_id: &str, id: &CharacterId) -> Result<(), String> {
    fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join("account-characters.lock"))
        .map_err(|error| error.to_string())?;
    lock.lock().map_err(|error| error.to_string())?;
    let mut slots = load(directory)?;
    let ids = slots.entry(local_id.to_owned()).or_default();
    if ids.last().is_some_and(|known| known == id.as_str()) {
        return Ok(());
    }
    ids.retain(|known| known != id.as_str());
    ids.push(id.as_str().to_owned());
    let bytes = serde_json::to_vec(&slots).map_err(|error| error.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err("account character file is full".into());
    }
    let temporary = directory.join("account-characters.tmp");
    let mut file = File::create(&temporary).map_err(|error| error.to_string())?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| error.to_string())?;
    fs::rename(temporary, directory.join(FILE)).map_err(|error| error.to_string())
}

/// The current ID token from [`TOKEN_FILE_VARIABLE`]'s file, read anew for every session.
pub fn id_token() -> Result<String, String> {
    let path = std::env::var_os(TOKEN_FILE_VARIABLE).ok_or_else(|| {
        format!(
            "This world requires an account sign-in. Set {TOKEN_FILE_VARIABLE} to a file holding a current ID token from the world's identity provider."
        )
    })?;
    let token = fs::read_to_string(&path)
        .map_err(|error| format!("Could not read the account token file: {error}"))?;
    let token = token.trim();
    if token.is_empty() || token.len() > mmorpg_protocol::account::MAX_ID_TOKEN_BYTES {
        return Err("The account token file holds no usable ID token.".into());
    }
    Ok(token.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{PlayerClass, Sex};

    fn entry(id: &str, class: PlayerClass) -> RosterEntry {
        RosterEntry {
            character_id: CharacterId::new(id).unwrap(),
            class: ClassChoice {
                class,
                sex: Sex::Female,
            },
            level: None,
        }
    }

    #[test]
    fn slots_resume_their_character_and_adopt_one_from_another_device() {
        let warden = ClassChoice {
            class: PlayerClass::Warden,
            sex: Sex::Female,
        };
        let roster = vec![
            entry("a-old", PlayerClass::Warden),
            entry("a-ranger", PlayerClass::Ranger),
            entry("a-new", PlayerClass::Warden),
        ];
        // A new device adopts the oldest Warden.
        let mut slots = Slots::new();
        assert_eq!(
            choose(&slots, "local-1", warden, &roster).unwrap().as_str(),
            "a-old"
        );
        // Two identical class/body slots on a fresh device can play both distinct records.
        slots.insert("local-1".into(), vec!["a-old".into()]);
        assert_eq!(
            choose(&slots, "local-2", warden, &roster).unwrap().as_str(),
            "a-new"
        );
        // An explicit choice on this slot takes precedence over its older selection.
        slots.insert("local-1".into(), vec!["a-old".into(), "a-new".into()]);
        assert_eq!(
            choose(&slots, "local-1", warden, &roster).unwrap().as_str(),
            "a-new"
        );
        slots.insert("local-1".into(), vec!["a-new".into()]);
        // A slot keeps its own character; another slot never takes it.
        assert_eq!(
            choose(&slots, "local-1", warden, &roster).unwrap().as_str(),
            "a-new"
        );
        assert_eq!(
            choose(&slots, "local-2", warden, &roster).unwrap().as_str(),
            "a-old"
        );
        slots.insert("local-2".into(), vec!["a-old".into()]);
        assert!(choose(&slots, "local-3", warden, &roster).is_none());

        let directory = tempfile::tempdir().unwrap();
        let id = CharacterId::new("a-new").unwrap();
        remember(directory.path(), "local-1", &id).unwrap();
        remember(directory.path(), "local-1", &id).unwrap();
        assert_eq!(
            chosen(directory.path(), "local-1", warden, &roster).unwrap(),
            Some(id)
        );
    }
}
