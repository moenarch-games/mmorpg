//! Account control uses the host's wire codec and the same slot selection as desktop.
use mmorpg_client_model::account::{Slots, choose};
use mmorpg_core::ClassChoice;
use mmorpg_protocol::account;
use tsify::{Ts, Tsify};
use wasm_bindgen::prelude::{JsError, wasm_bindgen};

#[wasm_bindgen(js_name = accountAuthentication)]
pub fn authenticate(token: &str) -> Result<Vec<u8>, JsError> {
    Ok(account::encode_authenticate(token)?)
}

#[derive(serde::Serialize, tsify::Tsify)]
pub struct AccountRosterView {
    entries: Vec<AccountEntry>,
    suggested: Option<String>,
    full: bool,
}

#[derive(serde::Serialize, tsify::Tsify)]
pub struct AccountEntry {
    id: String,
    class: crate::wire::ClassId,
    sex: crate::wire::Sex,
    label: String,
}

#[wasm_bindgen(js_name = accountRoster)]
pub fn roster_view(
    payload: &[u8],
    slots: &str,
    local_id: &str,
    appearance: u32,
) -> Result<Ts<AccountRosterView>, JsError> {
    let roster = account::decode_roster(payload)?;
    let slots: Slots = serde_json::from_str(slots)?;
    let matching = roster
        .iter()
        .filter(|e| u32::from(e.class.appearance()) == appearance)
        .map(|e| &e.character_id);
    let suggested = choose(&slots, local_id, matching).map(|id| id.as_str().to_owned());
    let full = roster.len() >= mmorpg_characters::accounts::MAX_ACCOUNT_CHARACTERS;
    let entries = roster
        .into_iter()
        .map(|e| AccountEntry {
            label: format!(
                "{} · {:?} {} · level {}",
                e.character_id.as_str(),
                e.class.sex,
                e.class.class.name(),
                e.level.unwrap_or(1)
            ),
            class: e.class.class.into(),
            sex: e.class.sex.into(),
            id: e.character_id.as_str().to_owned(),
        })
        .collect();
    Ok(AccountRosterView {
        entries,
        suggested,
        full,
    }
    .into_ts()?)
}

#[wasm_bindgen(js_name = accountCreate)]
pub fn create(appearance: u32) -> Result<Vec<u8>, JsError> {
    let class =
        ClassChoice::from_appearance(appearance).ok_or(JsError::new("Invalid character class."))?;
    Ok(account::encode_create(class)?)
}

#[wasm_bindgen(js_name = accountCreated)]
pub fn created(payload: &[u8]) -> Result<String, JsError> {
    Ok(account::decode_created(payload)?.as_str().to_owned())
}
