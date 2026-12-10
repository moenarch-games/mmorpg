//! The load graph's tracker (#1810): each node's state, bytes, times and phases as the clients'
//! loaders report them, the loads the plan did not predict, and what the first world frame
//! waited for. It observes only: reporting never changes what loads when.

use std::collections::BTreeMap;

use serde::Serialize;

use super::plan::{LoadPlan, NodeKind, Tier};

/// How far a node got. A state only moves forward, except to [`Failed`](Self::Failed), and a
/// later success after a failure (a retry).
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
    Serialize,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
pub enum NodeState {
    /// Listed by the plan, not asked for yet.
    #[default]
    Planned,
    /// Asked for, waiting its turn.
    Queued,
    /// Being fetched, read or computed.
    Fetching,
    /// Its bytes are at hand and decoded: done for a file or an entry.
    Decoded,
    /// On the GPU: done for an upload or a material.
    Uploaded,
    /// Ready to draw: done for a pipeline, a part, an area and derived work.
    Warmed,
    /// Its load failed.
    Failed,
}

impl NodeState {
    /// The state's name, as the clients report it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Queued => "queued",
            Self::Fetching => "fetching",
            Self::Decoded => "decoded",
            Self::Uploaded => "uploaded",
            Self::Warmed => "warmed",
            Self::Failed => "failed",
        }
    }

    /// The state named `name`.
    #[must_use]
    pub fn of_name(name: &str) -> Option<Self> {
        <Self as strum::VariantArray>::VARIANTS
            .iter()
            .copied()
            .find(|state| state.name() == name)
    }

    /// One letter per state, for the overlay's compact grid.
    #[must_use]
    pub const fn letter(self) -> char {
        match self {
            Self::Planned => 'p',
            Self::Queued => 'q',
            Self::Fetching => 'f',
            Self::Decoded => 'd',
            Self::Uploaded => 'u',
            Self::Warmed => 'w',
            Self::Failed => 'x',
        }
    }
}

/// Where the player is on the way into the world when something loads.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
    Serialize,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// The page or process starting, before the title or picker shows.
    #[default]
    Boot,
    /// The title screen.
    Title,
    /// Character selection.
    Picker,
    /// The character creator.
    Creator,
    /// Enter World pressed, the first world frame not drawn yet.
    Entering,
    /// The world drawn.
    World,
}

impl Phase {
    /// The phase's name, as the clients report it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Boot => "boot",
            Self::Title => "title",
            Self::Picker => "picker",
            Self::Creator => "creator",
            Self::Entering => "entering",
            Self::World => "world",
        }
    }

    /// The phase named `name`.
    #[must_use]
    pub fn of_name(name: &str) -> Option<Self> {
        <Self as strum::VariantArray>::VARIANTS
            .iter()
            .copied()
            .find(|phase| phase.name() == name)
    }
}

/// How many state changes the tracker keeps for its timeline; later ones are counted only.
pub const EVENT_CAPACITY: usize = 8_192;

/// How many nodes the overlay's pending, blocker and timeline lists show at most.
pub const LIST_LIMIT: usize = 24;

/// One node's observed progress.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub state: NodeState,
    /// When it was first reported, in the client's milliseconds.
    pub start_ms: Option<f64>,
    /// When it last reached its kind's final state.
    pub done_ms: Option<f64>,
    /// Bytes fetched or read for it.
    pub bytes: u64,
    /// How often it completed: once for a file, once per program for a pipeline family.
    pub count: u32,
    /// The phase it was first reported in.
    pub phase_started: Option<Phase>,
    /// The phase it completed in.
    pub phase_done: Option<Phase>,
    /// Completed because a part or upload needing it was reported ready, not reported itself.
    pub implied: bool,
}

impl Track {
    fn done(&self, kind: NodeKind) -> bool {
        self.state != NodeState::Failed && self.state >= kind.final_state()
    }

    fn active(&self, kind: NodeKind) -> bool {
        self.start_ms.is_some() && !self.done(kind) && self.state != NodeState::Failed
    }
}

/// A load the plan does not list.
#[derive(Clone, Debug, PartialEq)]
struct Unplanned {
    id: String,
    kind: Option<NodeKind>,
    track: Track,
}

/// One reported state change.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Event {
    at_ms: f64,
    /// A plan node's index, or `!index` of an unplanned load.
    node: isize,
    state: NodeState,
}

/// What the first world frame waited for.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstFrame {
    /// When Enter World was pressed, if it was.
    pub enter_ms: Option<f64>,
    /// When the first world frame was drawn.
    pub at_ms: f64,
    /// The loads busy between Enter World and the first frame, longest first, with the time
    /// each was busy in that window.
    pub blockers: Vec<Blocker>,
    /// The `T0`/`T1` nodes still not done at the first frame.
    pub entry_missing: Vec<String>,
}

/// A load busy while the first world frame waited.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Blocker {
    pub id: String,
    pub tier: Option<Tier>,
    pub ms: f64,
    pub planned: bool,
}

/// Deterministic work counters of the tracker (`.performance/contract.json`,
/// `load-graph-tracking`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerWork {
    /// State reports applied.
    pub reports: u64,
    /// Node visits made by summaries and reports.
    pub summary_visits: u64,
    /// State changes kept for the timeline.
    pub events_kept: u64,
    /// State changes beyond [`EVENT_CAPACITY`], counted only.
    pub events_dropped: u64,
}

/// The totals of one tier (or of the unplanned loads).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TierTotals {
    /// `T0`…`T4`, or `unplanned`.
    pub tier: &'static str,
    pub name: &'static str,
    pub nodes: usize,
    pub done: usize,
    pub failed: usize,
    pub active: usize,
    pub bytes: u64,
    /// From the tier's first report to its last completion.
    pub span_ms: f64,
    /// The phase its last node completed in, once all are done.
    pub completed_in: Option<Phase>,
    /// One [`NodeState::letter`] per node, in plan order: the overlay's grid.
    pub states: String,
}

/// A loader's busy span for the overlay's timeline.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub id: String,
    pub tier: Option<Tier>,
    pub start_ms: f64,
    pub end_ms: Option<f64>,
    pub state: NodeState,
}

/// What the overlay shows: tiers, pending loads, what blocked the first frame, a timeline.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub client: String,
    pub phase: Phase,
    pub phases: Vec<(Phase, f64)>,
    /// `T0`…`T4`, then the unplanned loads.
    pub tiers: Vec<TierTotals>,
    /// Loads started and not done, earliest first.
    pub pending: Vec<String>,
    /// Unplanned loads the plan claims to cover: its findings.
    pub findings: Vec<String>,
    pub first_frame: Option<FirstFrame>,
    /// The longest loader spans, by start.
    pub timeline: Vec<Span>,
    pub work: TrackerWork,
}

/// One node of the JSON export.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportNode<'a> {
    id: &'a str,
    kind: Option<NodeKind>,
    tier: Option<Tier>,
    planned: bool,
    finding: bool,
    deps: Vec<&'a str>,
    #[serde(flatten)]
    track: &'a Track,
}

/// The load graph of one client: its plan and what its loaders reported.
#[derive(Clone, Debug)]
pub struct LoadTracker {
    client: String,
    plan: LoadPlan,
    tracks: Vec<Track>,
    unplanned: Vec<Unplanned>,
    unplanned_index: BTreeMap<String, usize>,
    phase: Phase,
    phases: Vec<(Phase, f64)>,
    events: Vec<Event>,
    enter_ms: Option<f64>,
    first_frame: Option<FirstFrame>,
    work: TrackerWork,
}

impl LoadTracker {
    /// A tracker of `plan` for `client` (`webgl2`, `webgpu`, `native`), every node planned.
    #[must_use]
    pub fn new(client: &str, plan: LoadPlan) -> Self {
        Self {
            client: client.to_owned(),
            tracks: vec![Track::default(); plan.nodes().len()],
            plan,
            unplanned: Vec::new(),
            unplanned_index: BTreeMap::new(),
            phase: Phase::Boot,
            phases: Vec::new(),
            events: Vec::new(),
            enter_ms: None,
            first_frame: None,
            work: TrackerWork::default(),
        }
    }

    /// The plan tracked.
    #[must_use]
    pub fn plan(&self) -> &LoadPlan {
        &self.plan
    }

    /// The current phase.
    #[must_use]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The work counters so far.
    #[must_use]
    pub fn work(&self) -> TrackerWork {
        self.work
    }

    /// Tracks `plan` instead (the selection or the spawn area changed), keeping every load
    /// reported so far: a load the new plan lists is planned, one it dropped is unplanned.
    pub fn replan(&mut self, plan: LoadPlan) {
        let mut old: BTreeMap<String, Track> = self
            .plan
            .nodes()
            .iter()
            .zip(std::mem::take(&mut self.tracks))
            .map(|(node, track)| (node.id.clone(), track))
            .collect();
        for unplanned in std::mem::take(&mut self.unplanned) {
            old.insert(unplanned.id, unplanned.track);
        }
        self.unplanned_index.clear();
        self.tracks = plan
            .nodes()
            .iter()
            .map(|node| old.remove(&node.id).unwrap_or_default())
            .collect();
        for (id, track) in old {
            if track.start_ms.is_some() {
                self.unplanned_index
                    .insert(id.clone(), self.unplanned.len());
                self.unplanned.push(Unplanned {
                    kind: NodeKind::of_id(&id),
                    id,
                    track,
                });
            }
        }
        // The timeline's node references followed the old order; it starts over.
        self.events.clear();
        self.plan = plan;
    }

    /// Enters `phase` at `at_ms`. Entering marks when Enter World was pressed.
    pub fn set_phase(&mut self, phase: Phase, at_ms: f64) {
        if phase == self.phase && !self.phases.is_empty() {
            return;
        }
        if phase == Phase::Entering {
            self.enter_ms = Some(at_ms);
            self.first_frame = None;
        }
        self.phase = phase;
        self.phases.push((phase, at_ms));
    }

    /// Records that `id` reached `state` at `at_ms`, with `bytes` more fetched for it. An ID the
    /// plan lacks is kept as an unplanned load.
    pub fn report(&mut self, id: &str, state: NodeState, at_ms: f64, bytes: u64) {
        self.work.reports += 1;
        let phase = self.phase;
        let (node, kind, track) = match self.plan.position(id) {
            Some(at) => (
                isize::try_from(at).unwrap_or(isize::MAX),
                Some(self.plan.nodes()[at].kind),
                &mut self.tracks[at],
            ),
            None => {
                let at = *self
                    .unplanned_index
                    .entry(id.to_owned())
                    .or_insert_with(|| {
                        self.unplanned.push(Unplanned {
                            id: id.to_owned(),
                            kind: NodeKind::of_id(id),
                            track: Track::default(),
                        });
                        self.unplanned.len() - 1
                    });
                let unplanned = &mut self.unplanned[at];
                (
                    !isize::try_from(at).unwrap_or(isize::MAX),
                    unplanned.kind,
                    &mut unplanned.track,
                )
            }
        };
        if track.start_ms.is_none() {
            track.start_ms = Some(at_ms);
            track.phase_started = Some(phase);
        }
        track.bytes += bytes;
        let advanced =
            state == NodeState::Failed || track.state == NodeState::Failed || state > track.state;
        if advanced {
            track.state = state;
        }
        let final_state = kind.map_or(NodeState::Decoded, NodeKind::final_state);
        if state != NodeState::Failed && state >= final_state {
            track.count += 1;
            track.done_ms = Some(at_ms);
            track.phase_done = Some(phase);
            track.state = track.state.max(state);
        }
        let completed = state != NodeState::Failed && state >= final_state;
        if self.events.len() < EVENT_CAPACITY {
            self.events.push(Event { at_ms, node, state });
            self.work.events_kept += 1;
        } else {
            self.work.events_dropped += 1;
        }
        if completed && node >= 0 {
            self.imply(node.unsigned_abs(), at_ms);
        }
    }

    /// A part or upload ready to draw was decoded, uploaded and given its materials: those of its
    /// prerequisites no loader reports (the decode, upload and materials of three.js and the
    /// WebGPU world) are done by `at_ms` too, marked implied. Files, pipelines and derived work
    /// are only ever observed.
    fn imply(&mut self, at: usize, at_ms: f64) {
        let nodes = self.plan.nodes();
        if !matches!(nodes[at].kind, NodeKind::Part | NodeKind::Upload) {
            return;
        }
        let phase = self.phase;
        let mut stack: Vec<usize> = nodes[at].deps.clone();
        while let Some(dep) = stack.pop() {
            let kind = nodes[dep].kind;
            if !matches!(
                kind,
                NodeKind::Upload | NodeKind::Material | NodeKind::Decoded
            ) {
                continue;
            }
            let track = &mut self.tracks[dep];
            if track.done(kind) {
                continue;
            }
            track.state = kind.final_state();
            track.start_ms.get_or_insert(at_ms);
            track.phase_started.get_or_insert(phase);
            track.done_ms = Some(at_ms);
            track.phase_done = Some(phase);
            track.count += 1;
            track.implied = true;
            stack.extend(nodes[dep].deps.iter().copied());
        }
    }

    /// The first world frame was drawn at `at_ms`: keeps what it waited for. Later frames
    /// change nothing until the next Enter World.
    pub fn first_world_frame(&mut self, at_ms: f64) {
        if self.first_frame.is_some() {
            return;
        }
        let from = self.enter_ms.unwrap_or(f64::NEG_INFINITY);
        let mut blockers: Vec<Blocker> = self
            .tracked()
            .filter_map(|(id, kind, tier, track, planned)| {
                // A load still busy at the first frame did not hold it up: the frame drew
                // without it. The loads that finished on the way did.
                let start = track.start_ms?;
                let end = track.done_ms?;
                if !track.done(kind.unwrap_or(NodeKind::File)) || end > at_ms || end < from {
                    return None;
                }
                let busy = end - start.max(from);
                (busy > 0. && kind != Some(NodeKind::Area)).then(|| Blocker {
                    id: id.to_owned(),
                    tier,
                    ms: busy,
                    planned,
                })
            })
            .collect();
        blockers.sort_by(|a, b| b.ms.total_cmp(&a.ms).then_with(|| a.id.cmp(&b.id)));
        blockers.truncate(LIST_LIMIT);
        let entry_missing = self
            .plan
            .nodes()
            .iter()
            .zip(&self.tracks)
            .filter(|(node, track)| node.tier <= Tier::Entry && !self.done_at(node, track))
            .map(|(node, _)| node.id.clone())
            .collect();
        self.work.summary_visits += (self.tracks.len() + self.unplanned.len()) as u64 * 2;
        self.first_frame = Some(FirstFrame {
            enter_ms: self.enter_ms,
            at_ms,
            blockers,
            entry_missing,
        });
        self.set_phase(Phase::World, at_ms);
    }

    /// Every node with its kind, tier, track and whether the plan lists it.
    fn tracked(
        &self,
    ) -> impl Iterator<Item = (&str, Option<NodeKind>, Option<Tier>, &Track, bool)> {
        self.plan
            .nodes()
            .iter()
            .zip(&self.tracks)
            .map(|(node, track)| {
                (
                    node.id.as_str(),
                    Some(node.kind),
                    Some(node.tier),
                    track,
                    true,
                )
            })
            .chain(
                self.unplanned
                    .iter()
                    .map(|load| (load.id.as_str(), load.kind, None, &load.track, false)),
            )
    }

    /// Whether `node` is done: an area once every part it needs is.
    fn done_at(&self, node: &super::plan::Node, track: &Track) -> bool {
        if node.kind == NodeKind::Area {
            return node
                .deps
                .iter()
                .all(|&dep| self.tracks[dep].done(self.plan.nodes()[dep].kind));
        }
        track.done(node.kind)
    }

    /// Whether an unplanned load is a finding: a part, pipeline or derived work the plan should
    /// have listed, or a file under a directory whose files the plan lists.
    fn finding(&self, load: &Unplanned) -> bool {
        match load.kind {
            Some(NodeKind::Part | NodeKind::Pipeline | NodeKind::Derived) => true,
            Some(NodeKind::File) => self.plan.covers_file(&load.id["file:".len()..]),
            _ => false,
        }
    }

    /// The overlay's view of the graph.
    #[must_use]
    pub fn summary(&mut self) -> Summary {
        // Tiers, then pending loads, then the timeline: three passes over every node.
        self.work.summary_visits += (self.tracks.len() + self.unplanned.len()) as u64 * 3;
        let mut tiers: Vec<TierTotals> = <Tier as strum::VariantArray>::VARIANTS
            .iter()
            .map(|tier| TierTotals {
                tier: tier.label(),
                name: tier.name(),
                ..TierTotals::default()
            })
            .collect();
        let mut firsts = [f64::INFINITY; 5];
        let mut lasts = [f64::NEG_INFINITY; 5];
        let mut last_phase = [None; 5];
        for (node, track) in self.plan.nodes().iter().zip(&self.tracks) {
            let at = node.tier.index();
            let totals = &mut tiers[at];
            let done = self.done_at(node, track);
            totals.nodes += 1;
            totals.done += usize::from(done);
            totals.failed += usize::from(track.state == NodeState::Failed);
            totals.active += usize::from(track.active(node.kind));
            totals.bytes += track.bytes;
            let state = if node.kind == NodeKind::Area && done {
                NodeState::Warmed
            } else {
                track.state
            };
            totals.states.push(state.letter());
            if let Some(start) = track.start_ms {
                firsts[at] = firsts[at].min(start);
            }
            if let Some(end) = track.done_ms
                && end >= lasts[at]
            {
                lasts[at] = end;
                last_phase[at] = track.phase_done;
            }
        }
        for (at, totals) in tiers.iter_mut().enumerate() {
            if lasts[at] > firsts[at] {
                totals.span_ms = lasts[at] - firsts[at];
            }
            if totals.nodes > 0 && totals.done == totals.nodes {
                totals.completed_in = last_phase[at];
            }
        }
        let mut unplanned = TierTotals {
            tier: "unplanned",
            name: "not in the plan",
            ..TierTotals::default()
        };
        let mut findings = Vec::new();
        for load in &self.unplanned {
            let kind = load.kind.unwrap_or(NodeKind::File);
            unplanned.nodes += 1;
            unplanned.done += usize::from(load.track.done(kind));
            unplanned.failed += usize::from(load.track.state == NodeState::Failed);
            unplanned.active += usize::from(load.track.active(kind));
            unplanned.bytes += load.track.bytes;
            unplanned.states.push(load.track.state.letter());
            if self.finding(load) {
                findings.push(load.id.clone());
            }
        }
        tiers.push(unplanned);
        let mut pending: Vec<(f64, &str)> = self
            .tracked()
            .filter(|(_, kind, _, track, _)| track.active(kind.unwrap_or(NodeKind::File)))
            .filter_map(|(id, _, _, track, _)| Some((track.start_ms?, id)))
            .collect();
        pending.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        let mut spans: Vec<Span> = self
            .tracked()
            .filter(|(_, kind, _, _, _)| *kind != Some(NodeKind::Area))
            .filter_map(|(id, _, tier, track, _)| {
                Some(Span {
                    id: id.to_owned(),
                    tier,
                    start_ms: track.start_ms?,
                    end_ms: track.done_ms,
                    state: track.state,
                })
            })
            .collect();
        let now = spans
            .iter()
            .map(|span| span.end_ms.unwrap_or(span.start_ms))
            .fold(0., f64::max);
        let length = |span: &Span| span.end_ms.unwrap_or(now) - span.start_ms;
        spans.sort_by(|a, b| {
            length(b)
                .total_cmp(&length(a))
                .then_with(|| a.id.cmp(&b.id))
        });
        spans.truncate(LIST_LIMIT * 2);
        spans.sort_by(|a, b| {
            a.start_ms
                .total_cmp(&b.start_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        Summary {
            client: self.client.clone(),
            phase: self.phase,
            phases: self.phases.clone(),
            tiers,
            pending: pending
                .into_iter()
                .take(LIST_LIMIT)
                .map(|(_, id)| id.to_owned())
                .collect(),
            findings,
            first_frame: self.first_frame.clone(),
            timeline: spans,
            work: self.work,
        }
    }

    /// The whole graph and what was reported, as JSON (`loadingReport().loadGraph`, the native
    /// client's export).
    #[must_use]
    pub fn report_json(&mut self) -> serde_json::Value {
        let summary = self.summary();
        let names: Vec<&str> = self
            .plan
            .nodes()
            .iter()
            .map(|node| node.id.as_str())
            .collect();
        let nodes: Vec<ReportNode<'_>> = self
            .plan
            .nodes()
            .iter()
            .zip(&self.tracks)
            .map(|(node, track)| ReportNode {
                id: &node.id,
                kind: Some(node.kind),
                tier: Some(node.tier),
                planned: true,
                finding: false,
                deps: node.deps.iter().map(|&dep| names[dep]).collect(),
                track,
            })
            .chain(self.unplanned.iter().map(|load| ReportNode {
                id: &load.id,
                kind: load.kind,
                tier: None,
                planned: false,
                finding: self.finding(load),
                deps: Vec::new(),
                track: &load.track,
            }))
            .collect();
        let events: Vec<serde_json::Value> = self
            .events
            .iter()
            .map(|event| {
                let id = if event.node >= 0 {
                    names[event.node.unsigned_abs()]
                } else {
                    self.unplanned[(!event.node).unsigned_abs()].id.as_str()
                };
                serde_json::json!([event.at_ms, id, event.state])
            })
            .collect();
        serde_json::json!({
            "schema": "mmorpg-load-graph-v1",
            "summary": summary,
            "nodes": nodes,
            "events": events,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::plan::{PartSpec, PlanBuilder};
    use super::*;

    fn plan() -> LoadPlan {
        let mut plan = PlanBuilder::new(
            [("figure".to_owned(), vec!["chars/figure.gltf".to_owned()])]
                .into_iter()
                .collect(),
        );
        let figure = plan.part(
            &PartSpec {
                name: "Ranger".into(),
                entries: vec!["figure".into()],
                material: false,
                pipelines: vec!["skinned"],
                derived: Vec::new(),
            },
            Tier::Picker,
        );
        plan.node(NodeKind::Area, "1", Tier::Entry, &[figure]);
        plan.node(NodeKind::Derived, "scenery-build", Tier::Entry, &[]);
        plan.finish()
    }

    /// States move forward, completion is timed and phased, an unplanned file under a listed
    /// directory is a finding, and the first frame names what was busy after Enter World.
    #[test]
    fn reports_track_states_findings_and_the_first_frame() {
        let mut tracker = LoadTracker::new("test", plan());
        tracker.set_phase(Phase::Picker, 0.);
        tracker.report("file:chars/figure.gltf", NodeState::Fetching, 1., 0);
        tracker.report("file:chars/figure.gltf", NodeState::Decoded, 5., 2_048);
        tracker.report("file:chars/figure.gltf", NodeState::Fetching, 6., 0);
        tracker.report("file:chars/stray.png", NodeState::Decoded, 7., 10);
        tracker.report("file:elsewhere/tile.png", NodeState::Decoded, 7., 10);
        tracker.set_phase(Phase::Entering, 10.);
        tracker.report("derived:scenery-build", NodeState::Fetching, 11., 0);
        tracker.report("derived:scenery-build", NodeState::Warmed, 40., 0);
        tracker.report("pipeline:skinned", NodeState::Warmed, 42., 0);
        tracker.first_world_frame(50.);
        let summary = tracker.summary();
        assert_eq!(summary.phase, Phase::World);
        let file = &tracker.tracks[tracker.plan.position("file:chars/figure.gltf").unwrap()];
        assert_eq!(file.state, NodeState::Decoded);
        assert_eq!(
            (file.start_ms, file.done_ms, file.bytes),
            (Some(1.), Some(5.), 2_048)
        );
        assert_eq!(file.phase_done, Some(Phase::Picker));
        assert_eq!(summary.findings, vec!["file:chars/stray.png".to_owned()]);
        let first = summary.first_frame.expect("drawn");
        assert_eq!(first.blockers[0].id, "derived:scenery-build");
        assert!((first.blockers[0].ms - 29.).abs() < 1e-9);
        assert!(first.entry_missing.contains(&"part:Ranger".to_owned()));
        assert_eq!(summary.tiers[5].nodes, 2);
        assert_eq!(summary.tiers[0].states.len(), summary.tiers[0].nodes);
    }

    /// A new plan keeps what was reported: a load it now lists is planned.
    #[test]
    fn replanning_keeps_reports() {
        let mut tracker = LoadTracker::new("test", LoadPlan::default());
        tracker.report("derived:scenery-build", NodeState::Warmed, 3., 0);
        assert_eq!(tracker.summary().findings.len(), 1);
        tracker.replan(plan());
        let summary = tracker.summary();
        assert!(summary.findings.is_empty());
        assert_eq!(summary.tiers[Tier::Entry.index()].done, 1);
    }

    /// A part reported ready completes the decode, upload and materials no loader reports, but
    /// neither its files nor its pipelines.
    #[test]
    fn a_ready_part_implies_its_unreported_prerequisites() {
        let mut tracker = LoadTracker::new("test", plan());
        tracker.report("part:Ranger", NodeState::Warmed, 7., 0);
        let track = |id: &str| tracker.tracks[tracker.plan.position(id).unwrap()].clone();
        assert!(track("decoded:figure").implied);
        assert_eq!(track("upload:Ranger").state, NodeState::Uploaded);
        assert_eq!(track("file:chars/figure.gltf").state, NodeState::Planned);
        assert_eq!(track("pipeline:skinned").state, NodeState::Planned);
    }

    /// The timeline keeps a bounded number of state changes and counts the rest.
    #[test]
    fn the_timeline_is_bounded() {
        let mut tracker = LoadTracker::new("test", plan());
        for at in 0..EVENT_CAPACITY + 10 {
            tracker.report("pipeline:skinned", NodeState::Warmed, at as f64, 0);
        }
        assert_eq!(tracker.work().events_kept, EVENT_CAPACITY as u64);
        assert_eq!(tracker.work().events_dropped, 10);
        let json = tracker.report_json();
        assert_eq!(
            json["events"].as_array().map(Vec::len),
            Some(EVENT_CAPACITY)
        );
    }
}
