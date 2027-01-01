//! The shared unit presentation (`mmorpg-presentation::units`, #184) for the browser.
//!
//! The page pushes every projection it receives (by its id in the session's projection store,
//! decoded once, #1009). The adapter keeps them in the shared snapshot history
//! (`mmorpg-client-model`, #1058) and samples it itself, 2 ticks behind the newest, so the page
//! only says how far the frame lags the newest projection and, while it predicts, where its own
//! body stands. It runs the presenter the native client runs and lays the frame out as
//! typed-array records the page reads in place (#1057, [`crate::unit_layout`]): draws with their
//! model matrices, the geometry of every resource the page did not receive in the previous
//! frame, where each unit stands, and the imported models (with chosen clip and time) the page
//! skins itself.
//! Presentation only: the local zone host never reads it.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use mmorpg_client_model::{
    interpolation::{Pose, SnapshotHistory},
    prediction::OwnBodyPose,
    step_smoothing::StepSmoothing,
};
use mmorpg_core::{
    ClassChoice, CreatureId, EntityKind, EntityRef, EntitySnapshot, NpcId, ZoneSnapshot,
};
use mmorpg_presentation::{
    audio::{AudioCues, AudioOp},
    units::{
        FrameInput, SampledUnit, UnitFrame, UnitPresenter, Viewer, imported::Kind, player::Hat,
        traversal::Motions,
    },
};

use crate::{
    scenery::{hosted_scenery, presented_content},
    unit_layout::{BowDraws, LayoutWork, UnitLayout, bow_draws},
};

/// Where the page finds the last layout's buffers in WASM memory: `[pointer, capacity, length]`
/// of `words`, `numbers`, `models`, `vertices` and `indices`, in that order (#1057).
pub type Directory = [usize; 15];

pub struct Units {
    presenter: UnitPresenter,
    player_id: u32,
    latest: Option<Rc<ZoneSnapshot>>,
    /// The latest projection's records by entity, indexed once per push (#1057).
    records: HashMap<EntityRef, usize>,
    /// The received projections the frame samples (#1058).
    history: SnapshotHistory<Rc<ZoneSnapshot>>,
    /// Drawn heights smoothed over steps (#1640).
    steps: StepSmoothing,
    /// The last sample's poses, reused across frames.
    poses: Vec<Pose>,
    /// Entity records the interpolation visited so far.
    samples_visited: usize,
    /// This frame's sampled units, reused across frames.
    sampled: Vec<SampledUnit>,
    layout: UnitLayout,
    directory: Box<Directory>,
    /// Sound cues of the projections pushed since the page last took them (#447).
    audio: AudioCues,
    audio_ops: Vec<AudioOp>,
    /// The cue kinds and keys of the plays the page took last (#1084).
    audio_strings: String,
    /// What the last frame's spells show, until the page takes it.
    spells: Vec<f32>,
}

/// The unit a page names by its kind code (0 player, 1 creature, 2 npc, 3 minion) and id.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn entity_of(kind: f64, id: f64) -> Result<EntityRef, String> {
    let id = id as u32;
    Ok(match kind as u8 {
        0 => EntityRef::Player(id),
        1 => EntityRef::Creature(CreatureId::new(id)),
        2 => EntityRef::Npc(NpcId::new(id)),
        3 => EntityRef::Minion(mmorpg_core::MinionId::new(id)),
        _ => return Err("unknown unit kind".into()),
    })
}

/// What the presenters read of a model's `humanoid-clips` descriptor, parsed once and shared.
pub struct ModelMotions {
    motions: Arc<Motions>,
    bow_draws: BowDraws,
}

impl ModelMotions {
    /// # Errors
    ///
    /// For a malformed descriptor.
    pub fn parse(descriptor: &str) -> Result<Self, String> {
        let descriptor = serde_json::from_str(descriptor).map_err(|error| error.to_string())?;
        Ok(Self {
            motions: Arc::new(Motions::read(&descriptor)?),
            bow_draws: bow_draws(&descriptor),
        })
    }
}

impl Units {
    #[must_use]
    pub fn new(player_id: u32) -> Self {
        Self::with_content(player_id, presented_content(), Arc::clone(hosted_scenery()))
    }

    pub(crate) fn with_content(
        player_id: u32,
        content: Arc<mmorpg_core::ZoneContent>,
        scenery: Arc<mmorpg_scenery::Scenery>,
    ) -> Self {
        Self {
            presenter: UnitPresenter::new(player_id, content, scenery),
            player_id,
            latest: None,
            records: HashMap::new(),
            history: SnapshotHistory::default(),
            steps: StepSmoothing::default(),
            poses: Vec::new(),
            samples_visited: 0,
            sampled: Vec::new(),
            layout: UnitLayout::default(),
            directory: Box::new([0; 15]),
            audio: AudioCues::default(),
            audio_ops: Vec::new(),
            audio_strings: String::new(),
            spells: Vec::new(),
        }
    }

    /// An imported model finished loading; `clips` is its `[[name, seconds], …]` JSON.
    ///
    /// # Errors
    ///
    /// For an unknown kind or malformed clip list.
    pub fn model_ready(&mut self, kind: &str, clips: &str) -> Result<(), String> {
        let kind = Kind::from_name(kind).ok_or_else(|| format!("unknown model {kind}"))?;
        let clips: Vec<(String, f32)> =
            serde_json::from_str(clips).map_err(|error| error.to_string())?;
        self.presenter.model_ready(kind, clips);
        Ok(())
    }

    /// An imported model's motion data (#500).
    ///
    /// # Errors
    ///
    /// For an unknown kind.
    pub fn model_motions(&mut self, kind: &str, motions: &ModelMotions) -> Result<(), String> {
        let kind = Kind::from_name(kind).ok_or_else(|| format!("unknown model {kind}"))?;
        self.presenter
            .model_motions(kind, Arc::clone(&motions.motions));
        // The layout sends a bow shot's draw (#1089), so the page keeps no draw tables.
        self.layout.keep_bow_draws(&motions.bow_draws);
        Ok(())
    }

    /// The art the newest projection's units are drawn with that has not loaded (#1821): the
    /// imported kinds' names, then `residents` while their appearance presets are missing,
    /// comma-separated, empty when everything shown is drawable. A runtime spawn (the combat
    /// sandbox's) needs art its area's spawn list never named.
    #[must_use]
    pub fn unloaded_art(&self) -> String {
        let Some(snapshot) = self.latest.as_deref() else {
            return String::new();
        };
        let mut names: Vec<&str> = self
            .presenter
            .unloaded_kinds(snapshot)
            .into_iter()
            .map(Kind::name)
            .collect();
        if self.presenter.awaits_residents(snapshot) {
            names.push("residents");
        }
        names.join(",")
    }

    /// The shared presenter, for the local wind-up (Atlas 6.6.10).
    pub fn presenter_mut(&mut self) -> &mut UnitPresenter {
        &mut self.presenter
    }

    /// The residents' appearance presets loaded (#418).
    pub fn residents_ready(&mut self) {
        self.presenter.residents_ready();
    }

    /// Tunes the imported models' layered blend (#384).
    pub fn set_blend(&mut self, blend: mmorpg_presentation::units::imported::Blend) {
        self.presenter.set_blend(blend);
    }

    /// Shows or hides the development body overlay (#39).
    pub fn set_body_overlay(&mut self, shown: bool) {
        self.presenter.set_body_overlay(shown);
    }

    pub fn set_training_geometry(&mut self, shown: bool) {
        self.presenter.set_training_geometry(shown);
    }

    pub fn set_hit_marks(&mut self, kept: bool) {
        self.presenter.set_hit_marks(kept);
    }

    pub fn replace_hit_marks(&mut self, events: &[mmorpg_core::ZoneEvent]) {
        self.presenter.replace_hit_marks(events);
    }

    /// The graphics preset's level-of-detail bias, for the monsters' levels (#1704).
    pub fn set_lod_bias(&mut self, bias: f64) {
        self.presenter.set_lod_bias(bias);
    }

    /// What the page's windows are open toward this frame (#619): the loot window, and the NPC
    /// a dialogue, quest or vendor window faces.
    pub fn set_interaction(&mut self, loot_window: bool, npc: Option<u32>) {
        self.presenter
            .set_interaction(mmorpg_presentation::units::Interaction {
                loot_window,
                npc: npc.map(mmorpg_core::NpcId::new),
            });
    }

    /// The object the Interact prompt names (#1649), as its cue words; empty hides the ring.
    pub fn set_interaction_cue(&mut self, words: &[i32]) {
        self.presenter
            .set_interaction_cue(mmorpg_client_model::interaction::Cue::from_words(words));
    }

    /// Whether the page draws the spell effects' bundle (#894).
    pub fn set_effect_kits(&mut self, drawn: bool) {
        self.presenter.set_effect_kits(drawn);
    }

    /// Whether the page draws the `greyhaven-workings` kit's moving pieces.
    pub fn set_workings(&mut self, drawn: bool) {
        self.presenter.set_workings(drawn);
    }

    /// The platforms the page's kit draws instead of their procedural pillar (#591).
    pub fn set_kit_platforms(&mut self, platforms: &[u32]) {
        self.presenter.set_kit_platforms(
            platforms
                .iter()
                .map(|&id| mmorpg_core::PlatformId::new(id))
                .collect(),
        );
    }

    /// Where each caster's spell starts in the world (#612): `[kind, id, x, y, z]` per unit,
    /// metres, its imported `channel` point posed this frame.
    ///
    /// # Errors
    ///
    /// For a malformed list.
    pub fn set_channel_origins(&mut self, origins: &[f64]) -> Result<(), String> {
        if !origins.len().is_multiple_of(5) {
            return Err("channel origins must be five numbers each".into());
        }
        let origins = origins
            .as_chunks::<5>()
            .0
            .iter()
            .map(|o| Ok((entity_of(o[0], o[1])?, [o[2], o[3], o[4]])))
            .collect::<Result<Vec<_>, String>>()?;
        self.presenter.set_channel_origins(origins);
        Ok(())
    }

    /// Observes one received projection, decoded once by the session's projection store
    /// (#1009) and shared with it. A projection newer than the history's newest joins it.
    pub fn set_combat_marks(&mut self, drawn: bool) {
        self.presenter.set_combat_marks(drawn);
    }

    pub fn push(&mut self, snapshot: Rc<ZoneSnapshot>, seconds: f64) {
        self.push_after_prediction(snapshot, seconds, Default::default());
    }

    pub fn push_after_prediction(
        &mut self,
        snapshot: Rc<ZoneSnapshot>,
        seconds: f64,
        events: mmorpg_client_model::solo_combat::PresentedCombatEvents,
    ) {
        self.presenter
            .push_after_prediction(&snapshot, seconds, events);
        let presenter = &self.presenter;
        self.audio_ops.extend(
            self.audio
                .push(&snapshot, |unit| presenter.rendered(unit.position)),
        );
        self.records.clear();
        self.records.extend(
            snapshot
                .entities
                .iter()
                .enumerate()
                .map(|(position, record)| (record.entity(), position)),
        );
        // The page pushes projections in order (its sources drop stale ones), so an older tick
        // is a restarted world, such as a scenario started again: never held as stale.
        if self
            .history
            .latest()
            .is_some_and(|newest| snapshot.tick < newest.tick)
        {
            self.history.reset();
            self.steps.reset();
        }
        self.history.push(Rc::clone(&snapshot));
        self.latest = Some(snapshot);
    }

    pub fn predict_combat(
        &mut self,
        overlay: mmorpg_client_model::solo_combat::CombatOverlay,
        seconds: f64,
    ) {
        if let Some(snapshot) = &self.latest {
            self.presenter.predict_combat(snapshot, overlay, seconds);
        }
    }

    pub fn reset(&mut self) {
        self.presenter.reset();
        self.audio_ops.extend(self.audio.reset());
        self.latest = None;
        self.records.clear();
        self.history.reset();
        self.steps.reset();
        self.spells.clear();
        self.layout.reset();
    }

    /// Takes the sound operations since the last call as one number stream (#1084), in order:
    /// `[0, entity, x, y, z]` to play a cue (position in metres) and `[1, entity]` to fade an
    /// entity's voices. The plays' cue kinds and keys wait in [`Self::take_audio_strings`].
    pub fn take_audio(&mut self) -> Vec<f64> {
        let mut words = Vec::new();
        self.audio_strings.clear();
        for op in self.audio_ops.drain(..) {
            #[allow(clippy::cast_precision_loss)]
            match op {
                AudioOp::Play(cue) => {
                    let [x, y, z] = cue.position;
                    words.extend([
                        0.,
                        cue.entity as f64,
                        f64::from(x),
                        f64::from(y),
                        f64::from(z),
                    ]);
                    for text in [cue.kind, cue.key.as_str()] {
                        self.audio_strings.push_str(text);
                        self.audio_strings.push('\n');
                    }
                }
                AudioOp::Stop(entity) => words.extend([1., entity as f64]),
            }
        }
        words
    }

    /// The cue kind and key of each play the last [`Self::take_audio`] took, each line ended by
    /// `\n`; empty when it took no play.
    pub fn take_audio_strings(&mut self) -> String {
        std::mem::take(&mut self.audio_strings)
    }

    /// Takes what the last frame's spells show beside their modelled pieces, as one number
    /// stream: how many bursts, glow vertices, glow indices and lights; per burst its kind, its
    /// count and its column-major model (16); the vertices' positions (3 each), then their
    /// linear colours with alpha (4 each); the indices; and per light its position, sRGB colour,
    /// lumens and range, as `staticScenePointLights`. Empty when nothing shows.
    pub fn take_spells(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.spells)
    }

    /// Where the viewer's held placed spell points and its radius, `[x, y, z, radius]` in zone
    /// units; empty once it is let go.
    pub fn set_placing(&mut self, placing: &[i32]) {
        self.presenter.set_placing(match *placing {
            [x, y, z, radius] => Some(([x, y, z], radius)),
            _ => None,
        });
    }

    #[allow(clippy::cast_precision_loss)]
    fn keep_spells(&mut self, frame: &UnitFrame) {
        let UnitFrame {
            bursts,
            glow,
            lights,
            ..
        } = frame;
        self.spells.clear();
        if bursts.is_empty() && glow.indices.is_empty() && lights.is_empty() {
            return;
        }
        let out = &mut self.spells;
        let counts = [
            bursts.len(),
            glow.positions.len(),
            glow.indices.len(),
            lights.len(),
        ];
        out.extend(counts.map(|count| count as f32));
        for burst in bursts {
            out.extend([burst.kind.index() as f32, burst.count as f32]);
            out.extend(burst.model);
        }
        out.extend(glow.positions.iter().flatten());
        out.extend(glow.colors.iter().flatten());
        out.extend(glow.indices.iter().map(|&index| index as f32));
        for light in lights {
            out.extend(light.position);
            out.extend(light.color.map(mmorpg_presentation::colour::encode));
            out.extend([light.lumens, light.range]);
        }
    }

    /// One interpolated frame, laid out for the page (#1057, #1058, [`crate::unit_layout`]):
    /// `elapsed_ticks` is how far past the newest projection the frame is (see
    /// [`SnapshotHistory::sample`]); `own_body` is empty or the predicted viewer's
    /// `[x, y, z, facing, vx, vy, vz]` in units, yaw steps and units per tick, and optionally an
    /// eighth, non-zero while the prediction holds it off the ground (#1527). `choice` is the
    /// viewer's appearance code (0 for none), `headwear` a headwear style or empty,
    /// `preview_yaw` NaN without preview.
    ///
    /// # Errors
    ///
    /// Before the first projection, or for a malformed own body or headwear style.
    pub fn frame(
        &mut self,
        elapsed_ticks: f64,
        own_body: &[f64],
        seconds: f64,
        dt: f64,
        reduced_motion: bool,
        choice: u32,
        headwear: &str,
        preview_yaw: f32,
    ) -> Result<(), String> {
        let viewer = viewer(choice, headwear, preview_yaw)?;
        self.interpolate(elapsed_ticks, own_body, seconds)?;
        let frame = self.present(viewer, seconds, dt, reduced_motion)?;
        self.write(&frame);
        Ok(())
    }

    /// Where each unit stands in one interpolated frame (see [`Self::frame`]), laid out like it
    /// but without draws, imported models, platforms or effects ([`UnitPresenter::stand`]): the
    /// page's frame while the WebGPU world draws the units (#1450).
    ///
    /// # Errors
    ///
    /// Before the first projection, or for a malformed own body.
    pub fn stand(
        &mut self,
        elapsed_ticks: f64,
        own_body: &[f64],
        seconds: f64,
        reduced_motion: bool,
    ) -> Result<(), String> {
        self.interpolate(elapsed_ticks, own_body, seconds)?;
        let snapshot = self.latest.as_ref().ok_or("no projection yet")?;
        let frame = self.presenter.stand(&FrameInput {
            snapshot,
            units: &self.sampled,
            viewer: Viewer::default(),
            seconds,
            dt: 0.,
            reduced_motion,
        });
        self.write(&frame);
        Ok(())
    }

    /// One frame of exactly the page's units (a scrubbed recording), laid out like
    /// [`Self::frame`]. `units` holds `[kind (0 player, 1 creature, 2 npc, 3 minion), id, x, y,
    /// z, facing]` per unit in units and yaw steps.
    ///
    /// # Errors
    ///
    /// Before the first projection, or for a malformed unit list or headwear style.
    pub fn frame_at(
        &mut self,
        units: &[f64],
        seconds: f64,
        dt: f64,
        reduced_motion: bool,
        choice: u32,
        headwear: &str,
        preview_yaw: f32,
    ) -> Result<(), String> {
        let viewer = viewer(choice, headwear, preview_yaw)?;
        self.sample(units)?;
        let frame = self.present(viewer, seconds, dt, reduced_motion)?;
        self.write(&frame);
        Ok(())
    }

    /// Samples the history for this frame (see [`Self::frame`]): one merge walk over the two
    /// bracketing projections, without allocating once warm. Heights are smoothed over steps
    /// at the page's clock `seconds` (#1640).
    ///
    /// # Errors
    ///
    /// Before the first projection, or for a malformed own body.
    pub fn interpolate(
        &mut self,
        elapsed_ticks: f64,
        own_body: &[f64],
        seconds: f64,
    ) -> Result<(), String> {
        let own = match own_body.len() {
            0 => None,
            7 | 8 => OwnBodyPose::from_components(own_body),
            _ => return Err("the own body must be seven or eight numbers".into()),
        };
        let sample = self
            .history
            .sample(elapsed_ticks, &mut self.poses)
            .ok_or("no projection yet")?;
        self.samples_visited += sample.visited;
        self.sampled.clear();
        for (record, pose) in sample.snapshot.entities.iter().zip(&self.poses) {
            let mut record = record.clone();
            let (position, facing) = match own {
                Some(own) if record.kind == EntityKind::Player && record.id == self.player_id => {
                    own.apply(&mut record);
                    (own.pose.position, own.pose.facing)
                }
                _ => (pose.position, pose.facing),
            };
            let position =
                self.steps
                    .smooth(record.entity(), position, record.flags.airborne, seconds);
            self.sampled.push(sampled_unit(record, position, facing));
        }
        Ok(())
    }

    /// Samples exactly the page's units against the latest projection's records, one indexed
    /// lookup each.
    ///
    /// # Errors
    ///
    /// Before the first projection, or for a malformed unit list.
    pub fn sample(&mut self, units: &[f64]) -> Result<(), String> {
        let snapshot = self.latest.as_ref().ok_or("no projection yet")?;
        if !units.len().is_multiple_of(6) {
            return Err("units must be six numbers each".into());
        }
        self.sampled.clear();
        self.layout.count_lookups(units.len() / 6);
        for unit in units.as_chunks::<6>().0 {
            let entity = entity_of(unit[0], unit[1])?;
            let Some(&position) = self.records.get(&entity) else {
                continue;
            };
            self.sampled.push(sampled_unit(
                snapshot.entities[position].clone(),
                [unit[2], unit[3], unit[4]],
                unit[5],
            ));
        }
        Ok(())
    }

    /// The livestock among the last sampled units (#1019), laid out like the ambient animals' frame:
    /// per sheep its 16 column-major model floats, the clip index and the clip time.
    #[must_use]
    pub fn livestock_frame(&self, seconds: f64, animate: bool) -> Vec<f32> {
        self.presenter
            .livestock(&self.sampled, seconds, animate)
            .iter()
            .flat_map(|pose| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
                let tail = [pose.clip as f32, pose.time as f32];
                pose.model.into_iter().chain(tail)
            })
            .collect()
    }

    /// Entity records the interpolation visited so far (`client-interpolate`, #1058).
    #[must_use]
    pub const fn samples_visited(&self) -> usize {
        self.samples_visited
    }

    /// Units the step smoothing holds a drawn height for (`client-interpolate`, #1640).
    #[must_use]
    pub fn step_tracks(&self) -> usize {
        self.steps.tracked()
    }

    /// The shared presenter's frame of the last [`Self::sample`].
    ///
    /// # Errors
    ///
    /// Before the first projection.
    pub fn present(
        &mut self,
        viewer: Viewer,
        seconds: f64,
        dt: f64,
        reduced_motion: bool,
    ) -> Result<UnitFrame, String> {
        let snapshot = self.latest.as_ref().ok_or("no projection yet")?;
        Ok(self.presenter.frame(&FrameInput {
            snapshot,
            units: &self.sampled,
            viewer,
            seconds,
            dt,
            reduced_motion,
        }))
    }

    /// Lays `frame` out for the page and points the directory at its buffers.
    pub fn write(&mut self, frame: &UnitFrame) {
        self.keep_spells(frame);
        self.layout.write(frame);
        let layout = &self.layout;
        let parts = [
            (
                layout.words.as_ptr() as usize,
                layout.words.capacity(),
                layout.words.len(),
            ),
            (
                layout.numbers.as_ptr() as usize,
                layout.numbers.capacity(),
                layout.numbers.len(),
            ),
            (
                layout.models.as_ptr() as usize,
                layout.models.capacity(),
                layout.models.len(),
            ),
            (
                layout.vertices.as_ptr() as usize,
                layout.vertices.capacity(),
                layout.vertices.len(),
            ),
            (
                layout.indices.as_ptr() as usize,
                layout.indices.capacity(),
                layout.indices.len(),
            ),
        ];
        for (slot, (pointer, capacity, length)) in parts.into_iter().enumerate() {
            self.directory[slot * 3..slot * 3 + 3].copy_from_slice(&[pointer, capacity, length]);
        }
    }

    /// The last layout's buffers, for views over WASM memory.
    #[must_use]
    pub fn directory(&self) -> &Directory {
        &self.directory
    }

    /// The last layout, read in place by native tests.
    #[must_use]
    pub fn layout(&self) -> &UnitLayout {
        &self.layout
    }

    /// The layout's deterministic work so far.
    #[must_use]
    pub fn layout_work(&self) -> LayoutWork {
        self.layout.work()
    }
}

/// The viewer's look from the page's appearance code, headwear style and preview yaw.
///
/// # Errors
///
/// For an unknown headwear style.
pub fn viewer(choice: u32, headwear: &str, preview_yaw: f32) -> Result<Viewer, String> {
    let headwear = match headwear {
        "" => None,
        name => Some(Hat::of_name(name).ok_or_else(|| format!("unknown headwear style {name}"))?),
    };
    Ok(Viewer {
        choice: ClassChoice::from_appearance(choice),
        headwear,
        preview_yaw: preview_yaw.is_finite().then_some(preview_yaw),
        look: None,
    })
}

/// A unit drawn at `position` (units) facing `facing` (yaw steps), on the relief under it.
#[allow(clippy::cast_possible_truncation)]
fn sampled_unit(record: EntitySnapshot, position: [f64; 3], facing: f64) -> SampledUnit {
    let relief = hosted_scenery().height_at(position[0].round() as i32, position[2].round() as i32);
    let metres = |value: f64| (value / f64::from(mmorpg_core::UNITS_PER_METRE)) as f32;
    SampledUnit {
        record,
        centre: [
            metres(position[0]),
            metres(position[1] + f64::from(relief)),
            metres(position[2]),
        ],
        yaw: Pose { position, facing }.yaw_radians() as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A presenter's own copy of the scenery derived every terrain grid again, over a second on
    /// the page's main thread (#1919).
    #[test]
    fn unit_presenters_share_the_hosted_scenery_and_its_grids() {
        let units = Units::new(1);
        assert!(Arc::ptr_eq(units.presenter.scenery(), hosted_scenery()));
    }
}
