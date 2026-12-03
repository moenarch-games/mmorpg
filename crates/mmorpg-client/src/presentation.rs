//! Snapshot-only presentation. Local input never changes authoritative positions.
//! Units stand on the shared presentation relief: a rendered position is the
//! physics position plus `Scenery::height_at` at its XZ, never fed back.
//!
//! Units are low-poly models (`unit_models`) fitted to their collision box:
//! humanoid players and NPCs, quadruped or humanoid creatures by template
//! family, and a box with a nose for unknown templates. Creatures are coloured
//! by disposition (hostile red-ish, neutral yellow-ish) and shaded by family,
//! NPCs green-ish; corpses lie flat, and the viewer's target stands on a
//! marker. Names come from the zone content.
use strum::VariantArray;
mod keyframes;
mod pose_view;
use pose_view::{HeldUnit, PoseView};
mod kit_effects;
mod skinned;

/// Skeleton walks so far in this process: a figure's joint transforms computed from its local
/// transforms, the work a posed figure costs (cumulative; subtract two readings). The crowd
/// frame's work counts read it (#1421, `examples/crowd_frame_work.rs`).
#[must_use]
pub fn skeleton_walks() -> u64 {
    skinned::skeleton_walks()
}

#[cfg(target_arch = "wasm32")]
pub(crate) use skinned::garments::ViewerPiece;
#[cfg(target_arch = "wasm32")]
pub use skinned::ktx2_png;

/// Ask for the viewer's figure and worn entries while the page is fetching its static world.
#[cfg(target_arch = "wasm32")]
pub(crate) fn request_viewer_art(
    snapshot: &ZoneSnapshot,
    hat: Option<&str>,
) -> VecDeque<ViewerPiece> {
    let mut pieces = VecDeque::new();
    use mmorpg_presentation::units::{
        appearance::PlayerLook,
        imported::{Loadout, Outfit},
    };
    let Some(choice) = snapshot.viewer.class else {
        return pieces;
    };
    let look = PlayerLook::resolve(
        choice.sex,
        snapshot
            .looks
            .iter()
            .find(|row| row.player == snapshot.viewer_id)
            .map(|row| &row.look),
    );
    let hat = hat.and_then(player::Hat::of_name);
    let loadout = snapshot.entities.first().map(|viewer| {
        Loadout::of_class(choice.class).holding(
            viewer.flags.weapon,
            viewer.flags.named_weapon,
            viewer.flags.great_weapon,
        )
    });
    let outfit = Outfit::new(choice.class, snapshot.equipment.as_ref());
    let _ = skinned::asset_ready(Kind::Ranger);
    let _ = skinned::figure_ready(look.figure);
    let _ = skinned::attachments_ready(loadout, hat, None);
    skinned::garments::request(&outfit, hat, &look, &mut pieces);
    pieces
}

/// The published `humanoid-appearance` descriptor of the body `sex` chooses: its face features,
/// controls, presets, complexion and cosmetic morphs, which the appearance editor offers (#1374).
#[must_use]
pub fn body_descriptor(sex: mmorpg_core::Sex) -> &'static serde_json::Value {
    skinned::garments::descriptor(match sex {
        mmorpg_core::Sex::Male => mmorpg_presentation::units::imported::Figure::Male,
        mmorpg_core::Sex::Female => mmorpg_presentation::units::imported::Figure::Female,
    })
}

/// The ambient cat the host may serve as optional world detail (`shared_assets`).
#[cfg(not(target_arch = "wasm32"))]
const SHARED_CAT: &str = mmorpg_game_server::shared_assets::CAT;
/// The browser build has no host to serve it.
#[cfg(target_arch = "wasm32")]
const SHARED_CAT: &str = "greyhaven.ambient.cat";

// std's on native targets; in a browser the page's clock (#1291).
use web_time::Instant;

use crate::{
    ClientError,
    camera::CameraView,
    unit_models::{Gait, MODEL_BOX_BUDGET, Placement, UnitModel, append_unit},
};
use mmorpg_client_model::{
    impact::impact_cues,
    interpolation::{Pose, SnapshotHistory},
};
use mmorpg_core::{
    CreatureFamily, CreatureTemplateId, EntityKind, EntityRef, EntitySnapshot, NpcRole,
    PLAYER_HALF_EXTENTS_UNITS, TICK_HZ, UNITS_PER_METRE, ZoneContent, ZoneSnapshot,
};
use mmorpg_presentation::geometry::{metres_f32, metres_of, position_f32};
use mmorpg_presentation::units::{
    FrameInput, SampledUnit, UnitPresenter, Viewer, imported::Kind, player,
};
use mmorpg_scenery::Scenery;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::Duration,
};

/// Longest frame gap the walk cycle advances over.
const MAX_GAIT_STEP_SECONDS: f32 = 0.25;
/// The armour socket headwear and helms sit on.
const HEAD_ARMOR: &str = "head.armor";
const SELF_COLOR: [f32; 3] = [0.95, 0.75, 0.25];
const PLAYER_COLOR: [f32; 3] = [0.3, 0.6, 0.95];
const FRIENDLY_COLOR: [f32; 3] = [0.3, 0.62, 0.36];
const GUARD_COLOR: [f32; 3] = [0.22, 0.52, 0.3];
const TAPPED_COLOR: [f32; 3] = [0.5, 0.5, 0.5];
/// Summoned skeletons (#295): bone white.
const MINION_COLOR: [f32; 3] = [0.85, 0.82, 0.7];
/// A Druid's companion (#296): leaf green.
const COMPANION_COLOR: [f32; 3] = [0.5, 0.77, 0.42];
const TARGET_MARKER_COLOR: [f32; 3] = [0.95, 0.82, 0.35];
const HEALTH_BAR_WIDTH: f32 = 1.0;
const HEALTH_BAR_BACKGROUND: [f32; 3] = [0.12, 0.12, 0.14];
const HEALTH_BAR_FILL: [f32; 3] = [0.18, 0.9, 0.25];

/// Bound on confirmed impacts awaiting a frame; the oldest are dropped first.
const MAX_PENDING_IMPACTS: usize = 32;

/// One model (at most [`MODEL_BOX_BUDGET`] boxes) and two health-bar boxes per
/// projected unit, plus one target marker.
pub const MAX_SCENE_BOXES: usize = (MODEL_BOX_BUDGET + 2) * mmorpg_core::MAX_VISIBLE_ENTITIES + 1;

/// A box rotated by `yaw` radians about +Y (0 keeps local +Z on world +Z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneBox {
    pub position: [f32; 3],
    pub size: [f32; 3],
    pub color: [f32; 3],
    pub yaw: f32,
}

/// Interpolated presentation pose of one unit, in metres and radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerPose {
    /// Physics position lifted by the relief height at its XZ.
    pub position: [f32; 3],
    /// World yaw convention (0 faces +Z, increasing toward +X), within one turn.
    pub yaw: f32,
}

/// An interpolated unit with the record it was sampled from.
#[derive(Clone, Debug, PartialEq)]
pub struct UnitPose {
    pub pose: PlayerPose,
    pub record: EntitySnapshot,
}

pub struct Presentation {
    pose_view: Option<PoseView>,
    pose_frame: u64,
    offscreen_art:
        BTreeMap<EntityRef, (mmorpg_presentation::units::ImportedUnit, Option<usize>, u64)>,
    held_animals: BTreeMap<(Option<u32>, usize), pose_view::HeldAnimal>,
    held_units: BTreeMap<EntityRef, HeldUnit>,
    player_id: u32,
    shared_cat: Option<skinned::AmbientModel>,
    scenery: Scenery,
    content: Arc<ZoneContent>,
    /// Received projections, sampled 2 ticks behind the newest (`mmorpg-client-model`, #1058).
    history: SnapshotHistory<ZoneSnapshot>,
    latest_received: Instant,
    /// Walk-cycle phase and eased swing per visible unit.
    gaits: BTreeMap<EntityRef, Gait>,
    /// Time of the previous `scene` call.
    last_scene: Instant,
    picked_bodies: Vec<(EntityRef, SceneBox)>,
    picked_draws: Vec<(EntityRef, crate::world::SceneDraw)>,
    /// Shared procedural units, poses, spell visuals and imported-model clip choice (#184).
    units_presenter: UnitPresenter,
    /// Sound cues of the presented projections until the client plays them (#447).
    audio: mmorpg_presentation::audio::AudioCues,
    audio_ops: Vec<mmorpg_presentation::audio::AudioOp>,
    /// Confirmed hits and blocks of newly accepted projections, until a frame places their GPU
    /// particle bursts (#769): `(kind, striking unit, struck unit)`.
    impacts: VecDeque<(crate::world::ImpactKind, EntityRef, EntityRef)>,
    /// Each presented unit's body centre from the last draw, where impacts burst.
    unit_centres: Vec<(EntityRef, [f32; 3])>,
    /// Native meshes of the shared draws, uploaded once per resource.
    lowering: crate::world::Lowering,
    headwear: Option<player::Hat>,
    /// Character-selection preview of the viewer: class, sex and turntable yaw.
    preview: Option<(mmorpg_core::ClassChoice, f32)>,
    /// The look being edited on the selection stage (#1374), drawn on the previewed viewer.
    preview_look: Option<mmorpg_core::AppearanceView>,
    /// Nameplate anchors above each presented unit's head, from the last draw.
    labels: Vec<crate::ui::world_labels::UnitLabel>,
    reduced_motion: bool,
    /// Whether the ambient cat, dog and rodent are drawn: the graphics preset's world detail
    /// (#1383) leaves them out at `low`. The zone's livestock always is.
    ambient: bool,
    origin: Instant,
    last_draw: Instant,
    camera_framed: bool,
    /// The camera kick of the last presented frame's blow (#900), in metres.
    camera_kick: [f32; 3],
    /// The walk-in buildings' door swings and interior looks (#158).
    buildings: mmorpg_presentation::buildings::WalkInSet,
    last_buildings: Instant,
    last_camera: Instant,
    /// The Outpost kit buildings' modules (#420), placed once, as picking tests them.
    outpost: Vec<crate::world::DrawBatch>,
    outpost_pending: Vec<mmorpg_presentation::outpost_kit::Part>,
    /// The same modules drawn with their textures (#753).
    /// The same modules drawn with their textures (#753), each with the walk-in cottage (#843)
    /// whose roof part it is: hidden while the viewer is inside it.
    outpost_textured: Vec<(crate::world::NatureDraw, Option<u32>)>,
    /// The imported kinds whose models are not decoded yet (#1470): none in a build that holds
    /// its files; on a page each is decoded when a projection shows it and its files arrived.
    unloaded: Vec<Kind>,
    /// The units not drawn because a file of their own look had not
    /// arrived (#1470), each with the record its look is tried again from.
    awaited: BTreeMap<EntityRef, mmorpg_presentation::units::ImportedUnit>,
    /// How many art files had arrived when the awaited units were last tried.
    tried_at: usize,
    /// The units the projection showed (a hash of who they are) and the art files arrived when
    /// the unloaded kinds were last asked for.
    kinds_seen: Option<(u64, usize)>,
    /// The last frame drew nothing for the viewer's own unit: its art was still to come.
    viewer_awaited: bool,
}

impl Presentation {
    /// Presents snapshots of the content revision the scenery was built from;
    /// `content` names and sizes the units of that revision.
    pub fn new(
        player_id: u32,
        scenery: Scenery,
        content: Arc<ZoneContent>,
        now: Instant,
    ) -> Result<Self, ClientError> {
        if content.revision() != scenery.content_revision {
            return Err("scenery and zone content revisions differ".into());
        }
        mmorpg_presentation::units::archer::validate()?;
        let buildings = mmorpg_presentation::buildings::WalkInSet::all(&scenery);
        let outpost_parts = mmorpg_presentation::outpost_kit::parts(&scenery);
        let roofs: std::collections::BTreeMap<usize, u32> =
            mmorpg_presentation::outpost_kit::cottage_roofs(&scenery)
                .into_iter()
                .collect();
        let outpost_textured = outpost_parts
            .iter()
            .enumerate()
            .filter_map(|(index, part)| {
                Some((
                    crate::world::NatureDraw {
                        entry: crate::nature::kit_entry(part.entry)?,
                        level: 0,
                        fade: 1.,
                        model: part.model,
                    },
                    roofs.get(&index).copied(),
                ))
            })
            .collect();
        let mut units_presenter =
            UnitPresenter::new(player_id, Arc::clone(&content), Arc::new(scenery.clone()));
        // The native build embeds the strike and spell effects (#894) too.
        units_presenter.set_effect_kits(true);
        // A unit is drawn in its own art or not at all (#1470, owner decision 2026-12-02): on a
        // page, whose art arrives piece by piece, no procedural model stands in meanwhile.
        units_presenter.set_awaits_art(true);
        let mut presentation = Self {
            viewer_awaited: false,
            unloaded: Kind::VARIANTS.to_vec(),
            awaited: BTreeMap::new(),
            pose_view: None,
            pose_frame: 0,
            held_units: BTreeMap::new(),
            held_animals: BTreeMap::new(),
            offscreen_art: BTreeMap::new(),
            tried_at: 0,
            kinds_seen: None,
            shared_cat: None,
            player_id,
            scenery,
            content,
            history: SnapshotHistory::default(),
            latest_received: now,
            gaits: BTreeMap::new(),
            last_scene: now,
            picked_bodies: Vec::new(),
            picked_draws: Vec::new(),
            units_presenter,
            audio: mmorpg_presentation::audio::AudioCues::default(),
            audio_ops: Vec::new(),
            impacts: VecDeque::new(),
            unit_centres: Vec::new(),
            lowering: crate::world::Lowering::default(),
            headwear: None,
            preview: None,
            preview_look: None,
            labels: Vec::new(),
            reduced_motion: false,
            ambient: true,
            origin: now,
            last_draw: now,
            camera_framed: false,
            camera_kick: [0.0; 3],
            buildings,
            last_buildings: now,
            last_camera: now,
            outpost: Vec::new(),
            outpost_pending: outpost_parts,
            outpost_textured,
        };
        // A build that holds its files has every model from the start; a page's arrive as its
        // projections show their units (`Self::load_art`).
        if crate::bundled::holds_all() {
            for &kind in Kind::VARIANTS {
                presentation.kind_loaded(kind);
            }
        }
        Ok(presentation)
    }

    /// The imported model of `kind` is decoded: its units leave their procedural models.
    fn kind_loaded(&mut self, kind: Kind) {
        if kind == Kind::Ranger
            && !crate::bundled::holds_all()
            && let Some(clips) = skinned::ranger_durations()
        {
            self.units_presenter.model_ready(kind, clips);
        } else {
            self.units_presenter
                .model_ready(kind, skinned::asset(kind).model.clip_durations());
        }
        if kind == Kind::Ranger {
            // The Ranger's traversal clips' speeds and authored root paths (#500).
            self.units_presenter
                .model_motions(Kind::Ranger, skinned::ranger_motions());
            // The residents and humanoid enemies wear their presets on the Ranger (#418, #39).
            if !crate::bundled::holds_all() || skinned::residents_drawable() {
                self.units_presenter.residents_ready();
            }
        }
        self.unloaded.retain(|unloaded| *unloaded != kind);
    }

    /// Takes up the art that arrived since the last frame (#1470). A page hands its unit art
    /// over piece by piece: a kind `snapshot` shows is asked for and decoded once it is at hand,
    /// one a frame, since decoding one blocks for a moment; and each unit left undrawn
    /// because its own look was incomplete is tried again when files arrived. Nothing to do in
    /// a build that holds its files.
    fn load_art(&mut self, snapshot: &ZoneSnapshot) {
        let arrived = crate::bundled::arrivals();
        if !self.unloaded.is_empty() {
            // Which kinds the projection shows changes only with who is in it, and whether one
            // can be decoded only with what arrived: a frame that saw neither change asks nothing.
            let mut shown = rustc_hash::FxHasher::default();
            for record in &snapshot.entities {
                std::hash::Hash::hash(
                    &(
                        record.kind,
                        record.id,
                        record.appearance,
                        record.flags.shapeshifted,
                    ),
                    &mut shown,
                );
            }
            let seen = (std::hash::Hasher::finish(&shown), arrived);
            if self.kinds_seen != Some(seen) {
                self.kinds_seen = Some(seen);
                let wanted = self.units_presenter.unloaded_kinds(snapshot);
                // Every wanted kind is asked for, not only the first that is at hand.
                let at_hand: Vec<Kind> = self
                    .unloaded
                    .iter()
                    .copied()
                    .filter(|kind| wanted.contains(kind))
                    .filter(|&kind| skinned::asset_ready(kind))
                    .collect();
                if let Some(&kind) = at_hand.first() {
                    self.kind_loaded(kind);
                }
                // Another kind is at hand too: the next frame decodes it.
                if at_hand.len() > 1 {
                    self.kinds_seen = None;
                }
            }
        }
        if self.awaited.is_empty() {
            return;
        }
        self.awaited.retain(|entity, _| {
            snapshot
                .entities
                .iter()
                .any(|record| record.entity() == *entity)
        });
        if arrived != self.tried_at {
            // One look a frame, as one kind: the first that is whole decodes its art, which
            // blocks for a moment, and the others are tried on the next frames.
            let mut taken = false;
            self.awaited.retain(|_, imported| {
                // Retry a hidden unit through its ordinary look preparation, without posing it.
                if self
                    .pose_view
                    .as_ref()
                    .is_some_and(|view| view.unit_interval(imported).is_none())
                {
                    return false;
                }
                if taken {
                    return true;
                }
                taken = matches!(
                    crate::bundled::attempt(|| unit_body(imported)),
                    (Some(_), true)
                );
                !taken
            });
            if !taken {
                self.tried_at = arrived;
            }
        }
        self.units_presenter
            .set_awaited(self.awaited.keys().copied().collect());
    }

    /// Whether the last frame drew nothing for the viewer's own unit because its art was still
    /// to come (#1470): a page holds its entry for that figure.
    #[must_use]
    pub const fn viewer_awaits_art(&self) -> bool {
        self.viewer_awaited
    }

    /// How many pieces of unit art the last frames still waited for (#1470): the kinds the
    /// projection shows and that are not decoded, and the units not drawn yet.
    #[must_use]
    pub fn pending_art(&self) -> usize {
        self.latest().map_or(0, |snapshot| {
            self.units_presenter.unloaded_kinds(snapshot).len()
        }) + self.awaited.len()
    }

    /// Installs optional verified world detail without changing simulation or blocking play.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn install_shared_detail(
        &mut self,
        bundle: &crate::shared_assets::VerifiedBundle,
    ) -> Result<(), String> {
        if bundle.manifest.content_revision != self.content.revision() {
            return Err("World detail belongs to another content revision.".into());
        }
        self.shared_cat = Some(skinned::shared_cat(bundle)?);
        Ok(())
    }

    /// Actual optional animal placement, also used by the native offscreen journey's camera.
    pub fn shared_detail_target(&self, now: Instant) -> Option<[f32; 3]> {
        self.shared_cat.as_ref()?;
        let seconds = now.saturating_duration_since(self.origin).as_secs_f64();
        mmorpg_presentation::ambient::poses(&self.scenery, seconds, !self.reduced_motion)
            .into_iter()
            .find(|pose| pose.key == SHARED_CAT)
            .map(|pose| [pose.model[12], pose.model[13] + 0.25, pose.model[14]])
    }

    #[must_use]
    pub fn shared_detail_ready(&self) -> bool {
        self.shared_cat.is_some()
    }

    /// Presents another zone (#145) as `player_id` from its first projection on, keeping the
    /// viewer's local presentation choices (headwear, reduced motion).
    pub fn enter_zone(
        &mut self,
        player_id: u32,
        scenery: Scenery,
        content: Arc<ZoneContent>,
        now: Instant,
    ) -> Result<(), ClientError> {
        let mut next = Self::new(player_id, scenery, content, now)?;
        next.headwear = self.headwear;
        next.reduced_motion = self.reduced_motion;
        next.ambient = self.ambient;
        *self = next;
        Ok(())
    }

    /// The scenery this presentation draws.
    #[must_use]
    pub const fn scenery(&self) -> &Scenery {
        &self.scenery
    }

    /// Start a new connection epoch without blending with obsolete samples.
    pub fn reset(&mut self, now: Instant) {
        self.camera_framed = false;
        self.picked_bodies.clear();
        self.picked_draws.clear();
        self.held_units.clear();
        self.held_animals.clear();
        self.offscreen_art.clear();
        self.labels.clear();
        self.gaits.clear();
        self.units_presenter.reset();
        self.audio_ops.extend(self.audio.reset());
        self.impacts.clear();
        self.unit_centres.clear();
        self.lowering = crate::world::Lowering::default();
        self.last_draw = now;
        self.last_scene = now;
        self.history.reset();
        self.latest_received = now;
    }

    pub fn push(&mut self, snapshot: ZoneSnapshot, now: Instant) -> Result<bool, ClientError> {
        if snapshot.content_revision != self.scenery.content_revision {
            return Err("snapshot content revision mismatch".into());
        }
        if snapshot.viewer_id != self.player_id {
            return Err("snapshot is addressed to another player".into());
        }
        if snapshot.entities.len() > mmorpg_core::MAX_VISIBLE_ENTITIES {
            return Err("snapshot exceeds visible entity capacity".into());
        }
        let mut entities = std::collections::BTreeSet::new();
        if snapshot
            .entities
            .iter()
            .any(|entity| !entities.insert((entity.kind, entity.id)))
        {
            return Err("duplicate entity in snapshot".into());
        }
        if let Some(latest) = self.history.latest() {
            if snapshot.zone_id != latest.zone_id {
                return Err("zone changed without resetting presentation".into());
            }
            if snapshot.tick <= latest.tick {
                return Ok(false);
            }
        }
        self.units_presenter.push(
            &snapshot,
            now.saturating_duration_since(self.origin).as_secs_f64(),
        );
        let presenter = &self.units_presenter;
        self.audio_ops.extend(
            self.audio
                .push(&snapshot, |unit| presenter.rendered(unit.position)),
        );
        // Each accepted (strictly newer) projection admits its impacts exactly once.
        self.impacts
            .extend(impact_cues(&snapshot).map(|cue| (cue.kind, cue.source, cue.target)));
        while self.impacts.len() > MAX_PENDING_IMPACTS {
            self.impacts.pop_front();
        }
        self.latest_received = now;
        // The history restarts itself after a stall of more than 30 s.
        self.history.push(snapshot);
        Ok(true)
    }

    /// Takes the sound cues and fades of the projections pushed since the last call.
    pub fn take_audio(&mut self) -> Vec<mmorpg_presentation::audio::AudioOp> {
        std::mem::take(&mut self.audio_ops)
    }

    /// The newest projection, for input decisions and status text.
    #[must_use]
    pub fn latest(&self) -> Option<&ZoneSnapshot> {
        self.history.latest()
    }

    /// The units drawn now, sampled 2 ticks behind the newest projection and closing the gap
    /// while it stalls (`mmorpg-client-model`'s [`SnapshotHistory::sample`], #1058); packet
    /// loss holds the latest pose.
    #[must_use]
    pub fn units(&self, now: Instant) -> BTreeMap<EntityRef, UnitPose> {
        let elapsed = now
            .saturating_duration_since(self.latest_received)
            .as_secs_f64()
            * f64::from(TICK_HZ);
        let mut poses = Vec::new();
        let Some(sample) = self.history.sample(elapsed, &mut poses) else {
            return BTreeMap::new();
        };
        sample
            .snapshot
            .entities
            .iter()
            .zip(&poses)
            .map(|(record, pose)| {
                (
                    record.entity(),
                    UnitPose {
                        pose: self.placed(pose),
                        record: record.clone(),
                    },
                )
            })
            .collect()
    }

    /// A sampled pose in metres, lifted by the relief under it.
    fn placed(&self, pose: &Pose) -> PlayerPose {
        let [x, y, z] = pose.position;
        let relief = self.scenery.height_at(x.round() as i32, z.round() as i32);
        let metres = |value: f64| metres_of(value) as f32;
        PlayerPose {
            position: [metres(x), metres(y + f64::from(relief)), metres(z)],
            yaw: pose.yaw_radians() as f32,
        }
    }

    /// Interpolated poses of the visible players.
    #[must_use]
    pub fn players(&self, now: Instant) -> BTreeMap<u32, PlayerPose> {
        self.units(now)
            .into_iter()
            .filter_map(|(entity, unit)| match entity {
                EntityRef::Player(id) => Some((id, unit.pose)),
                EntityRef::Creature(_) | EntityRef::Npc(_) | EntityRef::Minion(_) => None,
            })
            .collect()
    }

    /// Per-frame unit models, living-unit health bars, plus a marker under
    /// the viewer's target. Static scenery is uploaded once (`world::WorldScene`).
    #[must_use]
    pub fn scene(&mut self, now: Instant, view: CameraView) -> Vec<SceneBox> {
        let target = self.latest().and_then(|latest| latest.viewer.target);
        let bar_yaw = (view.target[0] - view.eye[0]).atan2(view.target[2] - view.eye[2]);
        // A stall must not fast-forward the limbs.
        let dt = now
            .saturating_duration_since(self.last_scene)
            .as_secs_f32()
            .min(MAX_GAIT_STEP_SECONDS);
        self.last_scene = self.last_scene.max(now);
        let units = self.units(now);
        self.gaits.retain(|entity, _| units.contains_key(entity));
        let mut boxes = Vec::new();
        self.picked_bodies.clear();
        for (entity, unit) in units {
            let (color, half) = self.unit_look(entity, &unit.record);
            let size = half.map(|value| value * 2.0);
            let pose = unit.pose;
            // Rendered positions are body centres; the feet are half a body lower.
            let feet = pose.position[1] - half[1];
            if target == Some(entity) {
                boxes.push(SceneBox {
                    position: [pose.position[0], feet + 0.02, pose.position[2]],
                    size: [size[0] + 0.7, 0.04, size[2] + 0.7],
                    color: TARGET_MARKER_COLOR,
                    yaw: pose.yaw,
                });
            }
            let corpse = unit.record.flags.dead && entity.kind() == EntityKind::Creature;
            // Horizontal speed in m/s of the sample this pose interpolates from.
            let [vx, _, vz] = unit.record.velocity;
            let speed = (vx as f32).hypot(vz as f32) / UNITS_PER_METRE as f32 * TICK_HZ as f32;
            let state = self.gaits.entry(entity).or_insert(Gait {
                phase: (unit.record.id % 64) as f32,
                swing: 0.0,
            });
            *state = state.step(speed, dt);
            let gait = *state;
            let start = boxes.len();
            append_unit(
                &mut boxes,
                self.unit_model(entity, &unit.record),
                color,
                Placement {
                    centre: pose.position,
                    half,
                    yaw: pose.yaw,
                },
                gait,
                corpse,
            );
            self.picked_bodies
                .extend(boxes[start..].iter().map(|part| (entity, *part)));
            if !unit.record.flags.dead && entity.kind() != EntityKind::Npc {
                append_health_bar(
                    &mut boxes,
                    [
                        pose.position[0],
                        pose.position[1] + half[1] + 0.3,
                        pose.position[2],
                    ],
                    unit.record.health_percent,
                    bar_yaw,
                );
            }
        }
        boxes
    }

    /// The same starter class appearance selected by browser character creation: every class
    /// starts in its starter outfit's own headwear (asset-tooling #379). Later explicit
    /// headwear customization, including none, takes precedence.
    pub fn set_default_appearance(&mut self, _class: mmorpg_core::PlayerClass) {
        self.headwear = Some(player::Hat::Class);
    }

    /// Current headwear is local presentation customization; unknown package styles fail closed.
    pub fn set_headwear(&mut self, headwear: Option<&str>) -> Result<(), ClientError> {
        self.headwear = match headwear {
            None => None,
            Some(name) => Some(player::Hat::of_name(name).ok_or("unknown headwear style")?),
        };
        Ok(())
    }

    /// While a character is being chosen, the viewer shows the previewed class
    /// and sex turned to `yaw` (presentation only; the zone's facing is unchanged).
    pub fn set_preview(&mut self, preview: Option<(mmorpg_core::ClassChoice, f32)>) {
        self.preview = preview;
    }

    /// The look the previewed viewer shows while a character is chosen or edited (#1374).
    pub fn set_preview_look(&mut self, look: Option<mmorpg_core::AppearanceView>) {
        self.preview_look = look;
    }

    /// The viewer's class and sex as presented: the preview, else the zone's choice.
    fn viewer_choice(&self, snapshot: &ZoneSnapshot) -> Option<mmorpg_core::ClassChoice> {
        self.preview
            .map(|(choice, _)| choice)
            .or(snapshot.viewer.class)
    }

    /// Where each presented unit's nameplate hangs, from the last unit draw.
    #[must_use]
    pub fn labels(&self) -> &[crate::ui::world_labels::UnitLabel] {
        &self.labels
    }

    /// Shows or hides the development body overlay (#39): each unit's authoritative collision
    /// body drawn translucent over its model.
    pub fn toggle_body_overlay(&mut self) {
        let shown = !self.units_presenter.body_overlay();
        self.units_presenter.set_body_overlay(shown);
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }

    /// Draws the ambient creatures or leaves them out (the graphics preset, #1383).
    pub fn set_ambient(&mut self, ambient: bool) {
        self.ambient = ambient;
    }

    /// What the player's windows are open toward this frame (#619).
    pub fn set_interaction(&mut self, loot_window: bool, npc: Option<mmorpg_core::NpcId>) {
        self.units_presenter
            .set_interaction(mmorpg_presentation::units::Interaction { loot_window, npc });
    }

    /// The player sent an attack with `ability` at `now`: the character winds up at once and
    /// holds short of the swing until the zone accepts or refuses it (Atlas 6.6.10).
    /// Presentation only; the zone decides the outcome.
    pub fn prepare_attack(&mut self, ability: u32, now: Instant) {
        let seconds = now.saturating_duration_since(self.origin).as_secs_f64();
        self.units_presenter
            .prepare(mmorpg_core::AbilityId::new(ability), seconds);
        self.units_presenter.prepared_sent(seconds);
    }

    /// The player began holding a power shot (#607): the bow draws and stays drawn; nothing is
    /// sent until the key's release, when [`Self::prepare_attack`] carries the same draw on.
    pub fn hold_attack_preparation(&mut self, ability: u32, now: Instant) {
        let seconds = now.saturating_duration_since(self.origin).as_secs_f64();
        self.units_presenter
            .prepare(mmorpg_core::AbilityId::new(ability), seconds);
    }

    /// A held directed strike's wind-up shows the slash toward its current aim (#582, #636).
    pub fn aim_attack_preparation(&mut self, aim: mmorpg_core::StrikeAim) {
        self.units_presenter.aim_preparation(aim);
    }

    /// Lost focus, a menu, a retired input context or a superseding gesture: no swing.
    pub fn abandon_attack_preparation(&mut self) {
        self.units_presenter.abandon_preparation();
    }

    /// Actual submitted unit bodies, excluding health bars, target markers and effects.
    #[must_use]
    pub fn picked_draws(&self) -> &[(EntityRef, crate::world::SceneDraw)] {
        &self.picked_draws
    }

    /// The same CPU geometry/material/model payload consumed by rendering and picking.
    #[must_use]
    pub fn unit_draws(&mut self, now: Instant, view: CameraView) -> Vec<crate::world::SceneDraw> {
        self.draw_units(now, view, false)
    }

    fn draw_units(
        &mut self,
        now: Instant,
        view: CameraView,
        viewer_only: bool,
    ) -> Vec<crate::world::SceneDraw> {
        let Some(mut snapshot) = self.latest().cloned() else {
            self.picked_draws.clear();
            self.labels.clear();
            return Vec::new();
        };
        if viewer_only {
            snapshot
                .entities
                .retain(|record| record.entity() == EntityRef::Player(self.player_id));
        }
        let dt = now
            .saturating_duration_since(self.last_draw)
            .as_secs_f64()
            .min(0.25);
        self.last_draw = self.last_draw.max(now);
        let seconds = now.saturating_duration_since(self.origin).as_secs_f64();
        let units: Vec<_> = self
            .units(now)
            .into_values()
            .filter(|unit| {
                !viewer_only || unit.record.entity() == EntityRef::Player(self.player_id)
            })
            .map(|unit| SampledUnit {
                record: unit.record,
                centre: unit.pose.position,
                yaw: unit.pose.yaw,
            })
            .collect();
        self.load_art(&snapshot);
        let frame = self.units_presenter.frame(&FrameInput {
            snapshot: &snapshot,
            units: &units,
            viewer: Viewer {
                choice: self.viewer_choice(&snapshot),
                headwear: self.headwear,
                preview_yaw: self.preview.map(|(_, yaw)| yaw),
                // While choosing, the look being edited (#1374); in the world the projected one.
                look: self.preview.and(self.preview_look),
            },
            seconds,
            dt,
            reduced_motion: self.reduced_motion,
            bar_yaw: (view.target[0] - view.eye[0]).atan2(view.target[2] - view.eye[2]),
        });
        self.camera_kick = frame.kick;
        let mut draws: Vec<_> = frame
            .draws
            .iter()
            .map(|draw| self.lowering.draw(draw))
            .collect();
        draws.extend(kit_effects::draws(&frame.effects));
        self.picked_draws.clear();
        self.labels.clear();
        self.unit_centres = frame
            .units
            .iter()
            .map(|unit| {
                #[allow(clippy::cast_possible_truncation)]
                let [x, z] = [unit.feet[0], unit.feet[2]].map(|axis| axis as f32);
                (unit.entity, [x, unit.centre_y, z])
            })
            .collect();
        for unit in &frame.units {
            self.picked_draws.extend(
                draws[unit.body.clone()]
                    .iter()
                    .cloned()
                    .map(|draw| (unit.entity, draw)),
            );
        }
        let mut channel_origins = Vec::new();
        self.pose_frame += 1;
        for imported in &frame.imported {
            // A basic strike's high or low aim (#1315) rides the layers as their bend.
            let bent;
            let imported = if imported.aim == 0. {
                imported
            } else {
                let mut aimed = imported.clone();
                #[allow(clippy::cast_possible_truncation)]
                aimed
                    .animation
                    .layers
                    .push(mmorpg_presentation::units::imported::Layer::bend(
                        imported.aim as f32,
                    ));
                bent = aimed;
                &bent
            };
            // A unit whose own look misses a file a page has yet to hand over (#1470) is not
            // drawn from the pieces that are there, and nothing stands in for it
            // (owner decision 2026-12-02), until its look can be drawn whole (`Self::load_art`).
            let mut immediate = None;
            let root;
            let (asset, placement, posed, body) = if let Some(view) = &self.pose_view {
                // A generous sphere includes the full figure, weapons and swinging gear.
                let Some(interval) = view.unit_interval(imported) else {
                    if !crate::bundled::holds_all() && imported.kind == Kind::Ranger {
                        let arrived = crate::bundled::arrivals();
                        let prepared = self.offscreen_art.get_mut(&imported.entity).is_some_and(
                            |(old, tried, seen)| {
                                *seen = self.pose_frame;
                                pose_view::same_art(old, imported)
                                    && tried.is_none_or(|last| last == arrived)
                            },
                        );
                        if !prepared {
                            let (_, ready) = crate::bundled::attempt(|| prepare_unit_art(imported));
                            self.offscreen_art.insert(
                                imported.entity,
                                (
                                    imported.clone(),
                                    (!ready).then_some(arrived),
                                    self.pose_frame,
                                ),
                            );
                        }
                    }
                    continue;
                };
                let held = self.held_units.get(&imported.entity);
                if !held.is_some_and(|h| {
                    h.seen + 1 == self.pose_frame && h.holds(imported, seconds, interval)
                }) {
                    let Some(sample) = HeldUnit::sample(imported, seconds, self.pose_frame) else {
                        self.awaited.insert(imported.entity, imported.clone());
                        continue;
                    };
                    self.held_units.insert(imported.entity, sample);
                }
                let held = self
                    .held_units
                    .get_mut(&imported.entity)
                    .expect("sampled unit");
                held.seen = self.pose_frame;
                root = Some(three_d_animation::Mat4 {
                    elements: mmorpg_presentation::units::kit::model(imported.root, [1.; 3]),
                });
                &held.body
            } else {
                let (Some(body), true) = crate::bundled::attempt(|| unit_body(imported)) else {
                    self.awaited.insert(imported.entity, imported.clone());
                    continue;
                };
                root = None;
                &*immediate.insert(body)
            };
            let placement = root.map_or(*placement, |root| root * *placement);
            // Where the caster's spell starts: the next frames' beams leave from there (#612).
            let apply = |m: &[f32; 16], p: [f32; 3]| -> [f32; 3] {
                std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
            };
            if let Some(channel) = imported.animation.channel
                && let Some(hand) = asset.joint_posed(
                    match channel.hand {
                        mmorpg_presentation::units::imported::Hand::Left => "hand_l",
                        mmorpg_presentation::units::imported::Hand::Right => "hand_r",
                    },
                    posed,
                )
            {
                #[allow(clippy::cast_possible_truncation)]
                let point = channel.point.map(|c| c as f32);
                let world = apply(&placement.elements, apply(&hand.elements, point));
                channel_origins.push((imported.entity, world.map(f64::from)));
            }
            let head = asset.head_posed(posed).map(|(centre, radius)| {
                let m = placement.elements;
                let p: [f64; 3] = std::array::from_fn(|r| {
                    f64::from(
                        m[r] * centre[0] + m[4 + r] * centre[1] + m[8 + r] * centre[2] + m[12 + r],
                    )
                });
                let scale = f64::from(m[0].hypot(m[1]).hypot(m[2]));
                (p, f64::from(radius) * scale)
            });
            if let (Some(unit), Some((p, radius))) = (
                frame
                    .units
                    .iter()
                    .find(|unit| unit.entity == imported.entity),
                head,
            ) {
                // Above the posed head, or the health bar when that is higher.
                self.labels.push(crate::ui::world_labels::UnitLabel {
                    entity: unit.entity,
                    anchor: [
                        unit.label[0],
                        unit.label[1].max((p[1] + radius) as f32 + 0.15),
                        unit.label[2],
                    ],
                });
            }
            if let Some(root) = root {
                for mut draw in body.iter().cloned() {
                    draw.model = root * draw.model;
                    self.picked_draws.push((imported.entity, draw.clone()));
                    draws.push(draw);
                }
            } else {
                self.picked_draws
                    .extend(body.iter().cloned().map(|draw| (imported.entity, draw)));
                draws.extend(immediate.expect("immediate body").3);
            }
        }
        self.offscreen_art
            .retain(|_, (_, _, seen)| *seen == self.pose_frame);
        self.held_units
            .retain(|_, held| held.seen == self.pose_frame);
        self.units_presenter.set_channel_origins(channel_origins);
        let viewer = EntityRef::Player(self.player_id);
        self.viewer_awaited = !frame.imported.iter().any(|unit| {
            unit.entity == viewer
                && self
                    .pose_view
                    .as_ref()
                    .is_some_and(|view| view.unit_interval(unit).is_none())
        }) && frame.units.iter().any(|unit| unit.entity == viewer)
            && !self
                .picked_draws
                .iter()
                .any(|(entity, _)| *entity == viewer);
        self.lowering.retain_used(&draws);
        if viewer_only {
            return draws;
        }
        // Lise's strays and flock (#1019) are farm sheep, not figures.
        let livestock = mmorpg_presentation::livestock::poses(
            &self.content,
            &self.scenery,
            &units,
            seconds,
            !self.reduced_motion,
        );
        self.append_animals(&mut draws, livestock, seconds);
        for unit in &frame.units {
            if !self.labels.iter().any(|label| label.entity == unit.entity) {
                self.labels.push(crate::ui::world_labels::UnitLabel {
                    entity: unit.entity,
                    anchor: unit.label,
                });
            }
        }
        draws
    }

    /// Sample the static world and units with one presentation clock.
    #[must_use]
    pub fn frame(
        &mut self,
        world: &crate::world::WorldScene,
        now: Instant,
        view: CameraView,
    ) -> crate::world::WorldFrame {
        self.frame_for_entry(world, now, view, false)
    }

    /// Draw the page camera's visible imported figures at their distance cadence.
    pub fn page_frame(
        &mut self,
        world: &crate::world::WorldScene,
        now: Instant,
        view: CameraView,
        viewport: [u32; 2],
        viewer_only: bool,
    ) -> crate::world::WorldFrame {
        self.pose_view = (!viewer_only)
            .then(|| PoseView::new(view, viewport))
            .flatten();
        let frame = self.frame_for_entry(world, now, view, viewer_only);
        self.pose_view = None;
        frame
    }

    /// During entry the scoped static world and selected viewer have priority over other units.
    /// The complete snapshot stays in history for the first playing frame.
    pub(crate) fn frame_for_entry(
        &mut self,
        world: &crate::world::WorldScene,
        now: Instant,
        view: CameraView,
        viewer_only: bool,
    ) -> crate::world::WorldFrame {
        let viewer = self
            .players(now)
            .get(&self.player_id)
            .map(|pose| pose.position.map(f64::from));
        world.show_veins(
            self.latest()
                .map_or(&[], |snapshot| snapshot.depleted_veins.as_slice()),
        );
        let mut frame = world.frame_viewed(
            now.saturating_duration_since(self.origin).as_secs_f64(),
            !self.reduced_motion,
            view.eye,
            view.field_of_view_degrees,
            viewer,
        );
        frame.forward = [view.target[0] - view.eye[0], view.target[2] - view.eye[2]];
        if !crate::bundled::holds_all() {
            let unit = mmorpg_core::UNITS_PER_METRE as f32;
            let [x, _, z] = view.target.map(|v| (v * unit).round() as i32);
            if let Some(area) = self.content.areas().area_at(x, z) {
                let min = area.min_xz();
                let max = area.max_xz();
                let edge = (x - min[0]).min(max[0] - x).min(z - min[1]).min(max[1] - z);
                // RegionArt keeps the Outpost's hidden rim behind the entry area until the
                // camera approaches within 18 m of its edge.
                if viewer_only || area.name() == "Greyhaven Outpost" && edge > 1_800 {
                    frame.art_area =
                        Some([min.map(|v| v as f32 / unit), max.map(|v| v as f32 / unit)]);
                }
            }
        }
        // The sun, moon and sky follow the zone's time of day, with reduced motion stepping once
        // per zone hour instead of drifting; flames flicker on the client clock.
        if let Some(tick) = self.latest().map(|snapshot| snapshot.tick) {
            let interior = frame.lighting.interior;
            let lights = std::mem::take(&mut frame.lighting.point_lights);
            frame.lighting = crate::world::Lighting::at(mmorpg_presentation::clock::sky_hour(
                tick,
                !self.reduced_motion,
            ));
            frame.lighting.point_lights = lights;
            frame.lighting.interior = interior;
        }
        frame.draws.extend(self.draw_units(now, view, viewer_only));
        frame.impacts = self.take_impacts();
        let inside = self.append_buildings(&mut frame.draws, now, view, viewer_only);
        frame.nature.extend(
            self.outpost_textured
                .iter()
                .filter(|(_, cottage)| !cottage.is_some_and(|house| inside.contains(&house)))
                .map(|(draw, _)| *draw),
        );
        let held = crate::bundled::holds_all();
        let mut remaining = if held { usize::MAX } else { 1 };
        if !viewer_only {
            self.outpost_pending.retain(|part| {
                if !held
                    && (remaining == 0
                        || (part.model[12] - view.eye[0]).hypot(part.model[14] - view.eye[2])
                            > mmorpg_presentation::tiles::NEAR_METRES as f32)
                {
                    return true;
                }
                let draws = skinned::outpost_draws(part.entry, &mut remaining);
                if draws.is_empty() {
                    return true;
                }
                self.outpost.push(
                    draws
                        .iter()
                        .map(|draw| crate::world::SceneDraw {
                            model: three_d_animation::Mat4 {
                                elements: part.model,
                            },
                            ..draw.clone()
                        })
                        .collect(),
                );
                false
            });
        }
        frame.occluders.extend(self.outpost.iter().cloned());
        if !viewer_only {
            self.append_ambient(&mut frame.draws, now);
        }
        self.held_animals
            .retain(|_, held| held.seen == self.pose_frame);
        frame
    }

    /// The pending impacts placed on their presented units (#769). An impact on a unit the
    /// last draw did not present is dropped: particles never reveal an unseen unit.
    fn take_impacts(&mut self) -> Vec<crate::world::ImpactBurst> {
        let centre = |entity| {
            self.unit_centres
                .iter()
                .find(|(unit, _)| *unit == entity)
                .map(|(_, centre)| *centre)
        };
        self.impacts
            .drain(..)
            .filter_map(|(kind, source, target)| {
                let position = centre(target)?;
                let direction = centre(source)
                    .map(|from| std::array::from_fn(|axis| position[axis] - from[axis]))
                    .and_then(|d: [f32; 3]| {
                        let length = d[0].hypot(d[1]).hypot(d[2]);
                        (length > 1e-3).then(|| d.map(|axis| axis / length))
                    })
                    .unwrap_or([0.0, 1.0, 0.0]);
                Some(crate::world::ImpactBurst {
                    kind,
                    position,
                    direction,
                })
            })
            .collect()
    }

    /// Greyhaven's cosmetic cat, dog and rodent (#419), skinned on their authored loops.
    fn append_ambient(&mut self, draws: &mut Vec<crate::world::SceneDraw>, now: Instant) {
        if !self.ambient {
            return;
        }
        let seconds = now.saturating_duration_since(self.origin).as_secs_f64();
        self.append_animals(
            draws,
            mmorpg_presentation::ambient::poses(&self.scenery, seconds, !self.reduced_motion),
            seconds,
        );
    }

    /// Skinned animals at `poses`: the ambient ones and the zone's livestock (#1019).
    fn append_animals(
        &mut self,
        draws: &mut Vec<crate::world::SceneDraw>,
        poses: Vec<mmorpg_presentation::ambient::Pose>,
        seconds: f64,
    ) {
        for (index, pose) in poses.into_iter().enumerate() {
            let interval = if let Some(view) = &self.pose_view {
                let Some(interval) =
                    view.interval([pose.model[12], pose.model[13], pose.model[14]], 3.)
                else {
                    continue;
                };
                Some(interval)
            } else {
                None
            };
            let animal = if pose.key == SHARED_CAT {
                self.shared_cat.as_ref()
            } else {
                skinned::ambient_model(pose.key)
            };
            let Some((model, clips)) = animal else {
                continue;
            };
            // A model without the clip (`Eat` on a pig or sheep) rests in `Idle`.
            let clip = Some(mmorpg_presentation::ambient::CLIPS[pose.clip])
                .filter(|clip| clips.contains_key(*clip))
                .unwrap_or(mmorpg_presentation::ambient::CLIPS[0]);
            let length = f64::from(clips.get(clip).copied().unwrap_or(0.));
            #[allow(clippy::cast_possible_truncation)]
            let time = if length > 0. {
                pose.time.rem_euclid(length) as f32
            } else {
                0.
            };
            let placement = three_d_animation::Mat4 {
                elements: pose.model,
            };
            let layer = mmorpg_presentation::units::imported::Layer::single(clip, time);
            if let Some(interval) = interval {
                let key = (pose.npc, if pose.npc.is_some() { 0 } else { index });
                let sample = || pose_view::HeldAnimal {
                    seen: self.pose_frame,
                    sampled: seconds,
                    layer,
                    // The renderer keys a palette by figure; two animals of one species
                    // can hold different samples.
                    draws: model.draws_placed(
                        &match pose.npc {
                            Some(npc) => format!("livestock-{npc}"),
                            None => format!("ambient-{index}"),
                        },
                        placement,
                        &[layer],
                        None,
                    ),
                };
                let held = self.held_animals.entry(key).or_insert_with(sample);
                if held.seen != self.pose_frame
                    && (held.seen + 1 != self.pose_frame
                        || held.layer.clip != clip
                        || (held.layer != layer && seconds - held.sampled >= interval))
                {
                    *held = sample();
                }
                held.seen = self.pose_frame;
                draws.extend(
                    held.draws
                        .iter()
                        .cloned()
                        .map(|draw| crate::world::SceneDraw {
                            model: placement,
                            ..draw
                        }),
                );
            } else {
                draws.extend(model.draws_placed(pose.key, placement, &[layer], None));
            }
        }
    }

    /// Each walk-in building's bundle entries with its door at its eased swing; roof and
    /// ceiling are hidden while the viewer stands inside (#158).
    /// Draws the walk-in buildings and returns the walk-in cottages (#843), by house collider,
    /// whose room the viewer stands in.
    fn append_buildings(
        &mut self,
        draws: &mut Vec<crate::world::SceneDraw>,
        now: Instant,
        camera: CameraView,
        entering: bool,
    ) -> std::collections::BTreeSet<u32> {
        let eye = camera.eye.map(f64::from);
        let dt = now
            .saturating_duration_since(self.last_buildings)
            .as_secs_f64();
        self.last_buildings = self.last_buildings.max(now);
        let viewer = self
            .players(now)
            .get(&self.player_id)
            .map(|pose| pose.position.map(f64::from));
        let open: Vec<mmorpg_core::DoorId> = self
            .latest()
            .map(|snapshot| {
                snapshot
                    .doors
                    .iter()
                    .filter(|view| view.open)
                    .map(|view| view.door)
                    .collect()
            })
            .unwrap_or_default();
        let reduced_motion = self.reduced_motion;
        let inside = viewer.map_or_else(std::collections::BTreeSet::new, |feet| {
            self.buildings.cottages_inside(feet).collect()
        });
        let parts = self.buildings.frame(
            |door| door.is_some_and(|door| open.contains(&door)),
            viewer,
            dt,
            reduced_motion,
        );
        let held = crate::bundled::holds_all();
        let mut remaining = if held { usize::MAX } else { 1 };
        for (index, part) in parts {
            if !part.visible {
                continue;
            }
            let x = f64::from(part.model[12]);
            let z = f64::from(part.model[14]);
            if !held
                && entering
                && !crate::world::entry_art_in_view(
                    [
                        part.model[12] - camera.eye[0],
                        part.model[14] - camera.eye[2],
                    ],
                    [
                        camera.target[0] - camera.eye[0],
                        camera.target[2] - camera.eye[2],
                    ],
                )
            {
                continue;
            }
            if !held
                && (eye[0] - x).hypot(eye[2] - z) > mmorpg_presentation::tiles::PREFETCH_METRES
                && viewer.is_none_or(|feet| {
                    (feet[0] - x).hypot(feet[2] - z) > mmorpg_presentation::tiles::PREFETCH_METRES
                })
            {
                continue;
            }
            let bundle = self.buildings.buildings()[index].spec().bundle;
            let entry = skinned::building_part(bundle, part.key, &mut remaining);
            draws.extend(entry.iter().map(|draw| crate::world::SceneDraw {
                model: three_d_animation::Mat4 {
                    elements: part.model,
                },
                ..draw.clone()
            }));
        }
        inside
    }

    /// Whether the latest snapshot shows `door` open.
    #[must_use]
    pub fn door_open(&self, door: mmorpg_core::DoorId) -> bool {
        self.latest()
            .is_some_and(|s| s.doors.iter().any(|view| view.door == door && view.open))
    }

    /// The `UseDoor` that flips `door` from its latest presented state.
    #[must_use]
    pub fn toggle_door(&self, door: mmorpg_core::DoorId) -> mmorpg_core::ZoneCommand {
        mmorpg_core::ZoneCommand::UseDoor {
            door,
            open: !self.door_open(door),
        }
    }

    /// Body geometry from the last rendered scene, with MMO identity retained.
    #[must_use]
    pub fn picked_bodies(&self) -> &[(EntityRef, SceneBox)] {
        &self.picked_bodies
    }

    #[must_use]
    pub fn content(&self) -> &ZoneContent {
        &self.content
    }

    #[must_use]
    pub fn camera_target(&self, now: Instant) -> [f32; 3] {
        self.players(now)
            .get(&self.player_id)
            .map_or([0.0, 0.5, 0.0], |pose| pose.position)
    }

    /// Frame the first actual viewer once per session, then preserve user orbit.
    /// Only scenery-backed structural colliders participate in startup framing.
    pub fn camera_view(
        &mut self,
        camera: &mut crate::camera::OrbitCamera,
        world: &crate::world::WorldScene,
        now: Instant,
    ) -> crate::camera::CameraView {
        let viewer = self.players(now).get(&self.player_id).copied();
        let focus = viewer.map_or([0.0, 0.5, 0.0], |pose| pose.position);
        let ground = |x, z| world.surface_y(x, z);
        if !self.camera_framed
            && let Some(viewer) = viewer
        {
            self.camera_framed = true;
            let colliders: Vec<_> = self
                .scenery
                .props
                .iter()
                .filter_map(|prop| {
                    let id = prop.collider?;
                    self.content
                        .definition()
                        .colliders()
                        .iter()
                        .find(|c| c.id == id)
                })
                .collect();
            let mut clear = false;
            for step in [0, 2, -2, 1, -1, 3, -3, 4] {
                camera.look_along(viewer.yaw + step as f32 * std::f32::consts::FRAC_PI_4);
                let view = camera.view_above_ground(focus, ground);
                let blocked = [0.35, 0.6, 0.8, 1.0].into_iter().any(|t| {
                    colliders.iter().any(|c| {
                        (0..3).all(|axis| {
                            let point =
                                view.target[axis] + (view.eye[axis] - view.target[axis]) * t;
                            let centre = metres_f32(c.position[axis]);
                            let half = metres_f32(c.half_extents[axis]);
                            let low = centre - half - if axis == 1 { 0.0 } else { 0.4 };
                            let high = centre + half + 0.4;
                            point >= low && point <= high
                        })
                    })
                });
                if !blocked {
                    clear = true;
                    break;
                }
            }
            if !clear {
                camera.look_along(viewer.yaw);
            }
        }
        let dt = now
            .saturating_duration_since(self.last_camera)
            .as_secs_f64();
        self.last_camera = self.last_camera.max(now);
        // Wheel zoom eases toward its target (the shared camera, #1058).
        camera.update(dt, self.reduced_motion);
        let mut view = camera.view_above_ground(focus, ground);
        view.eye = self
            .buildings
            .camera(
                focus.map(f64::from),
                view.eye.map(f64::from),
                view.target.map(f64::from),
                dt,
                self.reduced_motion,
            )
            .map(|v| v as f32);
        // A blow the viewer struck or took kicks the camera a moment (#900).
        for axis in 0..3 {
            view.eye[axis] += self.camera_kick[axis];
            view.target[axis] += self.camera_kick[axis];
        }
        view
    }

    #[must_use]
    pub fn is_stalled(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.latest_received) > Duration::from_secs(1)
    }

    /// Tab targeting in the latest projection
    /// (`mmorpg_client_model::targeting::next_tab_target`).
    #[must_use]
    pub fn next_tab_target(&self) -> Option<EntityRef> {
        mmorpg_client_model::targeting::next_tab_target(self.latest()?)
    }

    /// A unit's display name from the zone content; "you" for the viewer
    /// (`mmorpg_client_model::texts::unit_name`).
    #[must_use]
    pub fn unit_name(&self, entity: EntityRef) -> String {
        let unit = self
            .latest()
            .and_then(|latest| latest.entities.iter().find(|unit| unit.entity() == entity));
        mmorpg_client_model::texts::unit_name(entity, self.player_id, unit, &self.content)
    }

    /// The viewer's status line (`mmorpg_client_model::texts::status_line`); `None` before the
    /// first projection.
    #[must_use]
    pub fn status(&self) -> Option<String> {
        let latest = self.latest()?;
        Some(mmorpg_client_model::texts::status_line(
            latest,
            &self.content,
        ))
    }

    /// The model a unit is drawn with, from the zone content.
    fn unit_model(&self, entity: EntityRef, record: &EntitySnapshot) -> UnitModel {
        let template = (entity.kind() == EntityKind::Creature)
            .then(|| {
                self.content
                    .creature_template(CreatureTemplateId::new(record.appearance))
            })
            .flatten();
        let role = match entity {
            EntityRef::Npc(id) => self.content.npc(id).map(|npc| npc.role),
            _ => None,
        };
        // A Druid's companion (#296) is a wolf.
        let companion = entity.kind() == EntityKind::Minion
            && mmorpg_core::is_companion(mmorpg_core::minion_ability(record.appearance));
        UnitModel::choose(
            entity.kind(),
            if companion {
                Some(mmorpg_core::CreatureFamily::Wolf)
            } else {
                template.map(|template| template.family)
            },
            template.is_some_and(|template| template.elite),
            role,
        )
    }

    /// Colour and half extents in metres of a unit.
    fn unit_look(&self, entity: EntityRef, record: &EntitySnapshot) -> ([f32; 3], [f32; 3]) {
        let character = position_f32(PLAYER_HALF_EXTENTS_UNITS);
        match entity {
            EntityRef::Player(id) if id == self.player_id => (SELF_COLOR, character),
            EntityRef::Player(_) => (PLAYER_COLOR, character),
            EntityRef::Minion(_) => {
                let ability = mmorpg_core::minion_ability(record.appearance);
                let color = if mmorpg_core::is_companion(ability) {
                    COMPANION_COLOR
                } else {
                    MINION_COLOR
                };
                (
                    color,
                    position_f32(mmorpg_core::minion_half_extents(ability)),
                )
            }
            EntityRef::Npc(id) => {
                let guard = self
                    .content
                    .npc(id)
                    .is_some_and(|npc| npc.role == NpcRole::Guard);
                (if guard { GUARD_COLOR } else { FRIENDLY_COLOR }, character)
            }
            EntityRef::Creature(_) => {
                let template = self
                    .content
                    .creature_template(CreatureTemplateId::new(record.appearance));
                let half =
                    template.map_or(character, |template| position_f32(template.half_extents));
                let family = template.map_or(CreatureFamily::Wolf, |template| template.family);
                let color = if record.flags.tapped_by_other {
                    TAPPED_COLOR
                } else {
                    creature_color(family, record.flags.hostile)
                };
                (color, half)
            }
        }
    }

    /// Metres, lifted by the presentation relief under the unit.
    pub fn rendered(&self, position: [i32; 3]) -> [f32; 3] {
        let relief = self.scenery.height_at(position[0], position[2]);
        let [x, y, z] = position_f32(position);
        [x, y + metres_f32(relief), z]
    }
}

fn append_health_bar(boxes: &mut Vec<SceneBox>, position: [f32; 3], percent: u8, yaw: f32) {
    boxes.push(SceneBox {
        position,
        size: [HEALTH_BAR_WIDTH + 0.04, 0.12, 0.04],
        color: HEALTH_BAR_BACKGROUND,
        yaw,
    });
    let width = HEALTH_BAR_WIDTH * f32::from(percent.min(100)) / 100.0;
    if width > 0.0 {
        // Local +X is screen-left. Shift the fill toward that edge, and
        // toward the eye (-local Z) so the background cannot obscure it.
        let left = (HEALTH_BAR_WIDTH - width) / 2.0;
        let front = -0.035;
        boxes.push(SceneBox {
            position: [
                position[0] + left * yaw.cos() + front * yaw.sin(),
                position[1],
                position[2] + front * yaw.cos() - left * yaw.sin(),
            ],
            size: [width, 0.08, 0.02],
            color: HEALTH_BAR_FILL,
            yaw,
        });
    }
}

/// Hostile creatures red-ish, neutral ones yellow-ish, shaded per family.
fn creature_color(family: CreatureFamily, hostile: bool) -> [f32; 3] {
    let shade = match family {
        CreatureFamily::Wolf => 0.0,
        CreatureFamily::Boar => 0.04,
        CreatureFamily::Vermin => 0.08,
        CreatureFamily::Marauder => 0.12,
        CreatureFamily::Mirefin => 0.16,
        CreatureFamily::Redbrand => 0.2,
        CreatureFamily::Prop => 0.24,
        CreatureFamily::Ogre => 0.28,
        CreatureFamily::Bear => 0.06,
        CreatureFamily::Spider => 0.1,
        CreatureFamily::Lurker => 0.14,
        CreatureFamily::Lynx => 0.02,
        CreatureFamily::Adder => 0.12,
        CreatureFamily::Bat => 0.08,
        CreatureFamily::Crayfish => 0.06,
        CreatureFamily::Stag => 0.06,
        CreatureFamily::Badger => 0.1,
        CreatureFamily::Ram => 0.04,
        CreatureFamily::Toad => 0.12,
    };
    if hostile {
        [0.78 - shade, 0.24 + shade * 0.5, 0.18]
    } else {
        [0.8 - shade * 0.5, 0.68 - shade, 0.2]
    }
}

fn ranger_ready(imported: &mmorpg_presentation::units::ImportedUnit) -> bool {
    let figure = imported
        .resident
        .map(|resident| resident.figure())
        .or_else(|| imported.look.map(|look| look.figure))
        .unwrap_or(mmorpg_presentation::units::imported::Figure::Male);
    skinned::figure_ready(figure)
        & skinned::attachments_ready(
            imported.loadout,
            imported.headwear.and_then(|head| head.hat),
            imported.animation.carry.chore,
        )
}

/// Start the same projected wardrobe even when its skeleton is outside the camera.
fn prepare_unit_art(imported: &mmorpg_presentation::units::ImportedUnit) {
    if !ranger_ready(imported) {
        return;
    }
    if let Some(resident) = imported.resident {
        let _ = skinned::resident_look(resident, imported.variety);
    } else {
        let look = imported.look.unwrap_or_else(|| {
            mmorpg_presentation::units::appearance::PlayerLook::resolve(
                mmorpg_core::Sex::Male,
                None,
            )
        });
        let hat = imported.headwear.map(|head| head.hat);
        let _ = skinned::garments::dressed(
            imported.outfit.map(|outfit| outfit.class),
            imported.outfit.map_or([None; 4], |outfit| outfit.items),
            hat,
            look,
        );
        let _ = skinned::Equipment::player_hair(&look);
        let _ = skinned::Equipment::player_beard(&look);
    }
}

/// An imported unit's posed model, its model-to-world placement, its pose for the frame and
/// its draws with what it holds and carries: a named resident or humanoid enemy in its preset
/// (#418, #39), anyone else as [`dressed`] has them. None while a resident's look is not at
/// hand; run inside `crate::bundled::attempt`, which says whether any other piece was missing.
fn unit_body(imported: &mmorpg_presentation::units::ImportedUnit) -> Option<pose_view::Body> {
    let ranger = imported.kind == mmorpg_presentation::units::imported::Kind::Ranger;
    if ranger && !crate::bundled::holds_all() && !ranger_ready(imported) {
        return None;
    }
    let (asset, placement, posed, mut body, figure) = match imported.resident.filter(|_| ranger) {
        Some(resident) => {
            let (asset, placement, posed, body) =
                skinned::resident_look(resident, imported.variety)?.draws(
                    &imported.id,
                    imported.root,
                    imported.height,
                    &imported.animation.layers,
                    imported.tint,
                    imported.swing,
                );
            (
                asset,
                placement,
                posed,
                body,
                mmorpg_presentation::units::imported::Figure::Male,
            )
        }
        None => dressed(imported)?,
    };
    // A player on the woman's body holds her weapons on her own sockets (#1371).
    if let Some(weapon) = imported
        .loadout
        .map(|loadout| skinned::Equipment::loadout_on(figure, loadout))
    {
        body.extend(weapon.draws_swung(
            &imported.id,
            asset,
            placement,
            &posed,
            imported.tint,
            imported.swing,
            imported.bow,
            imported.animation.carry,
        ));
        // A throw's item hangs on the belt until the draw and rides in the right hand
        // until the release (#603, #611).
        body.extend(weapon.throwable_draws(
            &imported.id,
            asset,
            placement,
            &posed,
            imported.animation.carry,
            imported.tint,
        ));
    }
    // A resident's chore item rides its socket on its routine (#904); a player's carried
    // load rides its own body's socket at the man's world size (#1077, #1371).
    if let Some(chore) = imported.animation.carry.chore.filter(|_| ranger)
        && let Some(item) = match imported.resident {
            Some(resident) => skinned::Equipment::chore(resident.figure(), chore),
            None => skinned::Equipment::player_chore(figure, chore),
        }
    {
        body.extend(item.draws_swung(
            &format!("{}-chore", imported.id),
            asset,
            placement,
            &posed,
            imported.tint,
            imported.swing,
            None,
            imported.animation.carry,
        ));
    }
    Some((asset, placement, posed, body))
}

/// A Ranger player in their class starter outfit and chosen headwear, or the plain imported
/// model of an animal or hooded Ranger: the posed model, its model-to-world placement, its pose
/// for the frame and draws.
fn dressed(
    imported: &mmorpg_presentation::units::ImportedUnit,
) -> Option<(
    &'static skinned::Model,
    three_d_animation::Mat4,
    skinned::Posed,
    Vec<crate::world::SceneDraw>,
    mmorpg_presentation::units::imported::Figure,
)> {
    use mmorpg_presentation::units::appearance::PlayerLook;
    let ranger = imported.kind == mmorpg_presentation::units::imported::Kind::Ranger;
    let hat = imported.headwear.map(|look| look.hat);
    // Every player wears their class outfit and equipped drops from the garment library on the
    // generic body of their body base, in their own look (#1332, #1338 f, #1371); without the
    // body or kit, the Ranger figure in its class outfit.
    let player_look = imported
        .look
        .unwrap_or_else(|| PlayerLook::resolve(mmorpg_core::Sex::Male, None));
    if ranger
        && let Some(look) = crate::bundled::whole(|| {
            skinned::garments::dressed(
                imported.outfit.map(|outfit| outfit.class),
                imported.outfit.map_or([None; 4], |outfit| outfit.items),
                hat,
                player_look,
            )
        })?
    {
        let asset = look.model;
        let placement = asset.placement(imported.root, imported.height);
        let posed = asset.frame_pose(&imported.animation.layers, imported.swing);
        let mut body = asset.draws_posed(&imported.id, placement, &posed, imported.tint, &[]);
        // The player's own hair (#1371), unless a garment (a hood, helm or cowl) or the viewer's
        // headwear hides it; everyone else wears their outfit's headwear.
        if hat.is_none_or(|hat| !skinned::hides_hair(hat))
            && !look.hair_forced_off
            && let Some(hair) = skinned::Equipment::player_hair(&player_look)
        {
            body.extend(hair.draws_swung(
                &format!("{}-hair", imported.id),
                asset,
                placement,
                &posed,
                imported.tint,
                imported.swing,
                None,
                Default::default(),
            ));
        }
        // The player's beard (#1373) stays under any hood or helm, which hide only the hair.
        if let Some(beard) = skinned::Equipment::player_beard(&player_look) {
            body.extend(beard.draws_swung(
                &format!("{}-beard", imported.id),
                asset,
                placement,
                &posed,
                imported.tint,
                imported.swing,
                None,
                Default::default(),
            ));
        }
        if let Some(items) = hat
            .flatten()
            .and_then(|hat| skinned::Equipment::headwear_on(player_look.figure, hat))
        {
            body.extend(items.draws(
                &format!("{}-head", imported.id),
                asset,
                placement,
                &posed,
                imported.tint,
            ));
        }
        return Some((asset, placement, posed, body, player_look.figure));
    }
    // A player wears their class starter outfit (asset-tooling #379).
    let outfit = imported
        .outfit
        .filter(|_| ranger)
        .and_then(|outfit| Some((outfit, skinned::class_outfit(outfit)?)));
    let asset = match outfit {
        Some((_, worn)) => &worn.model,
        None if ranger && !skinned::ranger_model_ready() => return None,
        None => &skinned::asset(imported.kind).model,
    };
    let placement = asset.placement(imported.root, imported.height);
    let posed = asset.frame_pose(&imported.animation.layers, imported.swing);
    // The viewer's chosen headwear (#374): an authored item on `head.armor`, the
    // Ranger's own hood, or none; everyone else keeps the bundle's hooded default, or in
    // a class outfit its own headwear.
    let mut hidden: Vec<String> = Vec::new();
    let mut plates = Vec::new();
    let shows_hair = if let Some((outfit, worn)) = outfit {
        let head = hat.unwrap_or(Some(player::Hat::Class));
        let own_hood =
            matches!(head, Some(player::Hat::Class | player::Hat::Hood)) && !worn.hood.is_empty();
        let base_hood = head == Some(player::Hat::Hood) && worn.hood.is_empty() && worn.base_hood;
        // `outfit.hood` names every variant's hood, the outfit's own among them.
        if !base_hood {
            hidden.extend(
                skinned::hood_nodes()
                    .iter()
                    .filter(|node| !worn.hood.contains(node))
                    .cloned(),
            );
        }
        if !own_hood {
            hidden.extend_from_slice(&worn.hood);
        }
        // Drops replace the outfit's plates on their sockets; a chosen headwear item
        // takes the head over a drop's helm, any headwear but the class's over the
        // outfit's own head plate.
        let replaced = outfit.replaced();
        let class_head = head == Some(player::Hat::Class);
        let item = matches!(head, Some(player::Hat::Cap | player::Hat::Helm));
        plates.extend(worn.plates.draws(
            &imported.id,
            asset,
            placement,
            &posed,
            imported.tint,
            |socket| !replaced.contains(&socket) && (class_head || socket != HEAD_ARMOR),
        ));
        if replaced
            .iter()
            .any(|&socket| !(item && socket == HEAD_ARMOR))
            && let Some(drops) = skinned::drop_plates()
        {
            plates.extend(drops.draws(
                &format!("{}-drop", imported.id),
                asset,
                placement,
                &posed,
                imported.tint,
                |socket| replaced.contains(&socket) && !(item && socket == HEAD_ARMOR),
            ));
        }
        !(own_hood || base_hood) && (hat.is_some() || worn.hair) && !skinned::hides_hair(head)
    } else {
        let hooded = matches!(hat, None | Some(Some(player::Hat::Hood)));
        if ranger && !hooded {
            hidden.extend_from_slice(skinned::hood_nodes());
        }
        hat.is_some_and(|hat| !skinned::hides_hair(hat))
    };
    let mut body = asset.draws_posed(&imported.id, placement, &posed, imported.tint, &hidden);
    body.extend(plates);
    if ranger
        && shows_hair
        && let Some(hair) = skinned::Equipment::hair()
    {
        body.extend(hair.draws_swung(
            &format!("{}-hair", imported.id),
            asset,
            placement,
            &posed,
            imported.tint,
            imported.swing,
            None,
            Default::default(),
        ));
    }
    if let Some(items) = hat.flatten().and_then(skinned::Equipment::headwear) {
        body.extend(items.draws(
            &format!("{}-head", imported.id),
            asset,
            placement,
            &posed,
            imported.tint,
        ));
    }
    Some((
        asset,
        placement,
        posed,
        body,
        mmorpg_presentation::units::imported::Figure::Male,
    ))
}

#[cfg(test)]
pub(crate) fn observed_imported_draws(count: usize, time: f32) -> Vec<crate::world::SceneDraw> {
    use mmorpg_presentation::units::{imported::Kind, kit::Frame};
    let model = &skinned::asset(Kind::Ranger).model;
    (0..count)
        .flat_map(|unit| {
            model.draws(
                &format!("observed-{unit}"),
                Frame {
                    p: [(unit % 10) as f64 * 2.0, 0.0, (unit / 10) as f64 * 2.0],
                    q: [0.0, 0.0, 0.0, 1.0],
                },
                1.8,
                &[mmorpg_presentation::units::imported::Layer::single(
                    Kind::Ranger.clips().idle,
                    time,
                )],
                None,
                &[],
                mmorpg_presentation::units::sway::Swing::default(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{ZoneEvent, ZoneId, ZoneSimulation, greyhaven_vale};

    /// A confirmed hit becomes exactly one GPU impact on the struck, presented unit (#769);
    /// a repeated projection admits nothing twice, and an unseen unit's impact is dropped.
    #[test]
    fn confirmed_impacts_are_admitted_once_on_presented_units() {
        let content = greyhaven_vale::content();
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let world = crate::world::WorldScene::new(&scenery);
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
        zone.add_player(1).unwrap();
        zone.advance_tick().unwrap();
        let now = Instant::now();
        let mut presentation = Presentation::new(1, scenery, content, now).unwrap();
        let viewer = EntityRef::Player(1);
        let unseen = EntityRef::Player(99);
        let mut snapshot = zone.snapshot_for_player(1).unwrap();
        snapshot.events.extend([
            ZoneEvent::DamageTaken {
                source: unseen,
                target: viewer,
                amount: 3,
                critical: false,
            },
            ZoneEvent::DamageDealt {
                source: viewer,
                target: unseen,
                amount: 3,
                critical: false,
            },
        ]);
        let view = CameraView {
            field_of_view_degrees: 50.0,
            eye: [5.0, 8.5, 31.0],
            target: [-14.0, 3.0, 4.0],
        };
        assert!(presentation.push(snapshot.clone(), now).unwrap());
        let frame = presentation.frame(&world, now, view);
        assert_eq!(frame.impacts.len(), 1, "{:?}", frame.impacts);
        let impact = frame.impacts[0];
        assert_eq!(impact.kind, crate::world::ImpactKind::Hit);
        assert_eq!(
            impact.direction,
            [0.0, 1.0, 0.0],
            "the unseen striker stays hidden"
        );
        assert!(!presentation.push(snapshot, now).unwrap());
        assert!(presentation.frame(&world, now, view).impacts.is_empty());
    }
}
