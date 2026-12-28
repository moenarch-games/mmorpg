//! The browser's overhead nameplates (#1651): `mmorpg-client-model`'s `nameplates` rules, which the
//! native client calls directly. Per projection the page asks which units carry a plate and what it
//! says; per frame it hands the plates' projected anchors over in one typed array and gets their
//! arranged places back in another, so a crowd costs one crossing a frame.
use mmorpg_client_model::nameplates::{
    self as rules, Candidate, Emphasis, NameplateMode, NameplateOptions, PlateView,
};
use serde::{Deserialize, Serialize};
use tsify::Tsify;
use wasm_bindgen::prelude::{JsError, JsValue, wasm_bindgen};

use crate::client_model::{ProjectionArg, core_snapshot, to_js};
use crate::texts::names_content;
use crate::wire::EntityRef;

/// A plate's loudness, as `mmorpg-client-model` orders them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "snake_case")]
pub enum NameplateEmphasis {
    Quiet,
    Notable,
    Party,
    Selected,
}

/// Whose side a plate's unit is on.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "snake_case")]
pub enum NameplateTone {
    Hostile,
    Npc,
    Player,
    Neutral,
}

/// One unit's plate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct NameplateView {
    pub entity: EntityRef,
    pub name: String,
    /// The projected level, for creatures, minions and players.
    pub level: Option<u8>,
    pub tone: NameplateTone,
    pub emphasis: NameplateEmphasis,
    pub tapped: bool,
    /// The projected health share, 0–100; `null` for a plate without a bar.
    pub health: Option<u8>,
}

impl From<&PlateView> for NameplateView {
    fn from(view: &PlateView) -> Self {
        Self {
            entity: view.entity.into(),
            name: view.name.clone(),
            level: view.level,
            tone: match view.tone {
                rules::Tone::Hostile => NameplateTone::Hostile,
                rules::Tone::Npc => NameplateTone::Npc,
                rules::Tone::Player => NameplateTone::Player,
                rules::Tone::Neutral => NameplateTone::Neutral,
            },
            emphasis: match view.emphasis {
                Emphasis::Quiet => NameplateEmphasis::Quiet,
                Emphasis::Notable => NameplateEmphasis::Notable,
                Emphasis::Party => NameplateEmphasis::Party,
                Emphasis::Selected => NameplateEmphasis::Selected,
            },
            tapped: view.tapped,
            health: view.health,
        }
    }
}

/// The plates of the latest projection and their arrangement each frame.
#[wasm_bindgen]
#[derive(Default)]
pub struct Nameplates {
    options: NameplateOptions,
    views: Vec<PlateView>,
    candidates: Vec<Candidate>,
    /// Each candidate's view index.
    of: Vec<usize>,
    /// Each candidate's name line and bar height, under its quest marker.
    bodies: Vec<f32>,
    overlap_tests: usize,
}

/// Floats per arranged plate in [`Nameplates::arrange`]'s answer.
pub const PLACED_STRIDE: usize = 6;

#[wasm_bindgen]
impl Nameplates {
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The `hud.nameplates` choice (`all`, `relevant`, `selected`) and `hud.nameplate_scale`.
    #[wasm_bindgen(js_name = setOptions)]
    pub fn set_options(&mut self, mode: &str, scale: f32) {
        self.options = NameplateOptions {
            mode: NameplateMode::from_id(mode).unwrap_or_default(),
            scale: rules::SCALE.clamp(scale, 1.0),
        };
    }

    /// The plates `snapshot` shows, in projection order; `quest_npcs` carry a quest marker.
    ///
    /// # Errors
    /// The projection is not a valid page view.
    #[wasm_bindgen(unchecked_return_type = "NameplateView[]")]
    pub fn observe(
        &mut self,
        snapshot: ProjectionArg,
        #[wasm_bindgen(js_name = questNpcs)] quest_npcs: &[u32],
    ) -> Result<JsValue, JsError> {
        let snapshot = core_snapshot(&snapshot)?;
        let content = names_content(snapshot.zone_id);
        self.views = snapshot
            .entities
            .iter()
            .filter_map(|unit| {
                let entity = unit.entity();
                let quest = matches!(entity, mmorpg_core::EntityRef::Npc(npc) if quest_npcs.contains(&npc.get()));
                let name = mmorpg_client_model::texts::unit_name(
                    entity,
                    snapshot.viewer_id,
                    Some(unit),
                    &content,
                );
                rules::plate(&snapshot, unit, &name, quest, self.options)
            })
            .collect();
        let views: Vec<NameplateView> = self.views.iter().map(Into::into).collect();
        to_js(&views)
    }

    /// Arranges the observed plates. `points` holds `x, y, distance` per plate in
    /// [`Self::observe`]'s order (logical pixels and metres; a non-finite `x` for a plate whose
    /// unit is not drawn). Answers `index, x, y, alpha, scale, body` per arranged plate: its
    /// bottom centre, opacity, size factor and the height of its name line and bar, over which a
    /// quest marker hangs.
    #[must_use]
    pub fn arrange(&mut self, points: &[f32], width: f32, height: f32) -> Vec<f32> {
        self.candidates.clear();
        self.of.clear();
        self.bodies.clear();
        for (index, view) in self.views.iter().enumerate() {
            let Some([x, y, distance]) = points
                .get(index * 3..index * 3 + 3)
                .and_then(|point| <[f32; 3]>::try_from(point).ok())
            else {
                break;
            };
            if !(x.is_finite() && y.is_finite() && distance.is_finite()) {
                continue;
            }
            let scale = self.options.scale * rules::distance_scale(distance);
            let size = rules::plate_size(view, scale);
            self.candidates.push(Candidate {
                x,
                y,
                distance,
                emphasis: view.emphasis,
                width: size.width,
                height: size.height,
            });
            self.of.push(index);
            self.bodies.push(size.body);
        }
        let (placed, work) = rules::arrange(&self.candidates, [width, height]);
        self.overlap_tests = work.overlap_tests;
        let mut out = Vec::with_capacity(placed.len() * PLACED_STRIDE);
        for plate in placed {
            let candidate = &self.candidates[plate.index];
            out.extend([
                self.of[plate.index] as f32,
                plate.x,
                plate.y,
                plate.alpha,
                self.options.scale * rules::distance_scale(candidate.distance),
                self.bodies[plate.index],
            ]);
        }
        out
    }

    /// The last arrangement's rectangle tests (the `nameplate-arrange` work counter).
    #[wasm_bindgen(js_name = overlapTests)]
    #[must_use]
    pub fn overlap_tests(&self) -> usize {
        self.overlap_tests
    }
}
