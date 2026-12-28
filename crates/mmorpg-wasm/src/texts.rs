//! The browser's words for the zone's answers (#1278): the combat HUD's status and feedback lines,
//! the target's name and the unit frames' target heading, guard and experience lines (#1231),
//! read once per projection, and the panels' refusal lines, read once per refusal.
//! `mmorpg-client-model`'s `texts` and `frames` own every wording; the native client calls them
//! directly.
use mmorpg_client_model::{
    frames::{self, GuardState},
    texts,
};
use serde::{Deserialize, Serialize};
use tsify::{Ts, Tsify};
use wasm_bindgen::prelude::{JsError, JsValue, wasm_bindgen};

use crate::client_model::{ProjectionArg, core_snapshot, to_js};
use crate::wire::{ErrorCode, StrikeHeight};

/// The panel a refusal answers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "kebab-case")]
pub enum RefusalContext {
    Vendor,
    Loot,
    Bag,
    Equip,
    Unequip,
    Quest,
}

impl From<RefusalContext> for texts::RefusalContext {
    fn from(context: RefusalContext) -> Self {
        match context {
            RefusalContext::Vendor => Self::Vendor,
            RefusalContext::Loot => Self::Loot,
            RefusalContext::Bag => Self::Bag,
            RefusalContext::Equip => Self::Equip,
            RefusalContext::Unequip => Self::Unequip,
            RefusalContext::Quest => Self::Quest,
        }
    }
}

/// What one projection's combat HUD says.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[tsify(missing_as_null)]
#[serde(rename_all = "camelCase")]
pub struct HudTexts {
    /// The viewer's status line.
    pub status: String,
    /// The line of the projection's last event that has words, or `null` when none has (no
    /// events, or only ones that show on the body instead): the line shown before stays.
    pub feedback: Option<String>,
    /// The viewer's target's name, or `null` without one.
    pub target_name: Option<String>,
    /// The target frame's heading (#1231): name, level and claim; `null` without a target.
    pub target_title: Option<String>,
    /// `Out of sight` or `Dead` in place of the target's health bar; `null` while it shows.
    pub target_status: Option<String>,
    /// The held shield guard, or `null` while none is raised.
    pub guard: Option<GuardHud>,
    /// The experience line, `Level 3 · 120 / 400 XP`.
    pub experience: String,
}

/// What the held guard is doing.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "lowercase")]
pub enum GuardHudState {
    Protecting,
    Suspended,
    Broken,
}

/// The HUD's held shield guard (#156): its lane, state and words.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
pub struct GuardHud {
    pub lane: StrikeHeight,
    pub state: GuardHudState,
    pub label: String,
}

/// The content a projection of zone `zone` names its units from: the Battle Royale practice
/// arena's own (its training targets are template 1, Greyhaven's Timber Wolf, #1852), else that
/// zone's, so the depths' own creatures have their names.
pub(crate) fn names_content(zone: mmorpg_core::ZoneId) -> std::sync::Arc<mmorpg_core::ZoneContent> {
    if zone == crate::host::ARENA_ZONE_ID {
        mmorpg_local_host::arena::content()
    } else {
        mmorpg_greyhaven::content_for_zone(zone)
    }
}

/// The combat HUD's lines for one projection; the page reads it once per projection.
#[wasm_bindgen(js_name = hudTexts, unchecked_return_type = "HudTexts")]
pub fn hud_texts(snapshot: ProjectionArg) -> Result<JsValue, JsError> {
    let snapshot = core_snapshot(&snapshot)?;
    let content = names_content(snapshot.zone_id);
    let target = snapshot.viewer.target;
    let unit = target.and_then(|target| {
        snapshot
            .entities
            .iter()
            .find(|unit| unit.entity() == target)
    });
    let target_name = target.map(|target| texts::unit_name_in(target, &snapshot, &content));
    to_js(&HudTexts {
        status: texts::status_line(&snapshot, &content),
        // The tick's last event that has words: the silent ones (a wind-up, where a blow landed,
        // #1817) follow the damage they belong to and would otherwise blank its line (#1852).
        feedback: snapshot
            .events
            .iter()
            .rev()
            .find_map(|event| texts::event_line(event, &snapshot, &content))
            .map(|(_, text)| text),
        target_title: target_name
            .as_deref()
            .map(|name| frames::target_title(name, unit)),
        target_status: target
            .and_then(|_| frames::target_status(unit))
            .map(str::to_owned),
        target_name,
        guard: frames::guard_display(snapshot.viewer.guard).map(|guard| GuardHud {
            lane: guard.lane.into(),
            state: match guard.state {
                GuardState::Protecting => GuardHudState::Protecting,
                GuardState::Suspended => GuardHudState::Suspended,
                GuardState::Broken => GuardHudState::Broken,
            },
            label: guard.label,
        }),
        experience: frames::experience_text(&snapshot.viewer),
    })
}

/// What refusal `code` says in the `context` panel, or `null` when that panel ignores it.
#[wasm_bindgen(js_name = panelRefusal)]
pub fn panel_refusal(
    code: Ts<ErrorCode>,
    context: Ts<RefusalContext>,
) -> Result<Option<String>, JsError> {
    Ok(texts::panel_refusal(
        code.to_rust()?.into(),
        context.to_rust()?.into(),
    ))
}
