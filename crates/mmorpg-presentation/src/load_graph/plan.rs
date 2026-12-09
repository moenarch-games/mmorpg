//! The load plan's graph (#1810): typed nodes with tiers and dependencies, each node once.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

/// When a node is needed: the earliest phase that waits for it (ADR 0024).
#[derive(
    Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, strum::VariantArray,
)]
pub enum Tier {
    /// The picker: the selected character's figure and what it wears.
    Picker,
    /// Entry: the spawn's surroundings that hold Enter World, with their materials and pipelines.
    Entry,
    /// The spawn area complete: its creatures, residents and kits.
    Spawn,
    /// The areas within streaming reach of the spawn area.
    Neighbours,
    /// Everything else the zone can draw.
    Rest,
}

impl Tier {
    /// `T0` to `T4`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Picker => "T0",
            Self::Entry => "T1",
            Self::Spawn => "T2",
            Self::Neighbours => "T3",
            Self::Rest => "T4",
        }
    }

    /// What the tier holds, for the overlay.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Picker => "picker",
            Self::Entry => "entry",
            Self::Spawn => "spawn area",
            Self::Neighbours => "neighbours",
            Self::Rest => "rest",
        }
    }

    /// The tier `T<index>`.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// What a node stands for. Its ID is `<prefix>:<name>` ([`NodeKind::prefix`]).
#[derive(
    Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, strum::VariantArray,
)]
pub enum NodeKind {
    /// A file a client fetches or reads: a glTF, its buffers or textures, a bundle file.
    File,
    /// A glTF entry decoded into meshes and textures.
    Decoded,
    /// A scene part's meshes and textures uploaded to the GPU.
    Upload,
    /// A scene part's materials.
    Material,
    /// A pipeline or program variant compiled and warmed.
    Pipeline,
    /// A scene part: a kit, a figure, a creature, the residents, the terrain, the grass.
    Part,
    /// A named area: complete once all its parts are.
    Area,
    /// Work derived on the client: content seed, scenery build, terrain tiles, physics prewarm.
    Derived,
}

impl NodeKind {
    /// The ID prefix before the colon.
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Decoded => "decoded",
            Self::Upload => "upload",
            Self::Material => "material",
            Self::Pipeline => "pipeline",
            Self::Part => "part",
            Self::Area => "area",
            Self::Derived => "derived",
        }
    }

    /// The kind an ID names by its prefix, None for an ID without a known one.
    #[must_use]
    pub fn of_id(id: &str) -> Option<Self> {
        let (prefix, _) = id.split_once(':')?;
        <Self as strum::VariantArray>::VARIANTS
            .iter()
            .copied()
            .find(|kind| kind.prefix() == prefix)
    }

    /// The state that completes a node of this kind: a file or entry once its bytes are decoded,
    /// an upload or material once uploaded, everything else once warmed.
    #[must_use]
    pub const fn final_state(self) -> super::NodeState {
        use super::NodeState;
        match self {
            Self::File | Self::Decoded => NodeState::Decoded,
            Self::Upload | Self::Material => NodeState::Uploaded,
            Self::Pipeline | Self::Part | Self::Area | Self::Derived => NodeState::Warmed,
        }
    }
}

/// One node of a [`LoadPlan`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Node {
    /// `<kind prefix>:<name>`, unique in the plan.
    pub id: String,
    pub kind: NodeKind,
    /// The earliest tier any dependent needs it in.
    pub tier: Tier,
    /// The nodes it needs first, as indices into [`LoadPlan::nodes`], each before this one.
    #[serde(skip)]
    pub deps: Vec<usize>,
}

/// A scene part the plan lists: its glTF entries and the pipelines and derived work it needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartSpec {
    /// The part's name, its ID after `part:`; the browser's art piece names (`Ranger`, `inn`).
    pub name: String,
    /// The glTF entries decoded for it; empty when the plan does not know them.
    pub entries: Vec<String>,
    /// Whether it has materials of its own.
    pub material: bool,
    /// The pipeline families it draws with (`pipeline:<family>`).
    pub pipelines: Vec<&'static str>,
    /// Derived work it needs first (`derived:<name>`).
    pub derived: Vec<&'static str>,
}

/// Which file each glTF entry decodes from: its glTF, buffers and textures (the bundles'
/// download indexes, `bundled::Art::closures` natively).
pub type Closures = BTreeMap<String, Vec<String>>;

/// The DAG of what a client loads, prepares and warms, each node once at its earliest tier.
/// Nodes are in dependency order: tier, then each node after the nodes it needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoadPlan {
    nodes: Vec<Node>,
    index: BTreeMap<String, usize>,
    /// Directories whose files the closures list completely: a file read under one that the
    /// plan lacks is an unplanned load.
    file_roots: BTreeSet<String>,
}

impl LoadPlan {
    /// Every node in dependency order.
    #[must_use]
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// The node with ID `id`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Node> {
        self.index.get(id).map(|&at| &self.nodes[at])
    }

    /// The index of the node with ID `id`.
    #[must_use]
    pub fn position(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    /// The nodes of tier `tier` and earlier: what a phase waiting for `tier` waits for.
    pub fn through(&self, tier: Tier) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(move |node| node.tier <= tier)
    }

    /// Whether the plan claims to list every file under the directory `file` sits in, so that
    /// a read of it the plan lacks is a finding rather than an unlisted file.
    #[must_use]
    pub fn covers_file(&self, file: &str) -> bool {
        file.rsplit_once('/')
            .is_some_and(|(directory, _)| self.file_roots.contains(directory))
    }
}

/// Collects nodes for a [`LoadPlan`]; a node added twice keeps its earliest tier and both
/// lists of dependencies.
#[derive(Debug, Default)]
pub struct PlanBuilder {
    drafts: Vec<(String, NodeKind, Tier, BTreeSet<String>)>,
    index: BTreeMap<String, usize>,
    closures: Closures,
}

impl PlanBuilder {
    /// A builder whose parts decode their entries from `closures`.
    #[must_use]
    pub fn new(closures: Closures) -> Self {
        Self {
            closures,
            ..Self::default()
        }
    }

    /// Adds node `<kind>:<name>` at `tier` needing `deps` (full IDs); returns its ID.
    pub fn node(&mut self, kind: NodeKind, name: &str, tier: Tier, deps: &[String]) -> String {
        let id = format!("{}:{name}", kind.prefix());
        let at = *self.index.entry(id.clone()).or_insert_with(|| {
            self.drafts.push((id.clone(), kind, tier, BTreeSet::new()));
            self.drafts.len() - 1
        });
        let draft = &mut self.drafts[at];
        draft.2 = draft.2.min(tier);
        draft.3.extend(deps.iter().cloned());
        id
    }

    /// Adds scene part `spec` at `tier` with its decoded entries, their files, its upload,
    /// materials and pipelines; returns its ID.
    pub fn part(&mut self, spec: &PartSpec, tier: Tier) -> String {
        let mut decoded = Vec::new();
        for entry in &spec.entries {
            let files: Vec<String> = self
                .closures
                .get(entry)
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|file| self.node(NodeKind::File, file, tier, &[]))
                .collect();
            decoded.push(self.node(NodeKind::Decoded, entry, tier, &files));
        }
        let mut deps = vec![self.node(NodeKind::Upload, &spec.name, tier, &decoded)];
        if spec.material {
            let upload = deps[0].clone();
            deps.push(self.node(NodeKind::Material, &spec.name, tier, &[upload]));
        }
        for family in &spec.pipelines {
            deps.push(self.node(NodeKind::Pipeline, family, tier, &[]));
        }
        for work in &spec.derived {
            let id = format!("{}:{work}", NodeKind::Derived.prefix());
            assert!(
                self.index.contains_key(&id),
                "part {} needs derived work {work} the plan lacks",
                spec.name
            );
            deps.push(id);
        }
        self.node(NodeKind::Part, &spec.name, tier, &deps)
    }

    /// The entries of the closures no part decodes yet, sorted.
    #[must_use]
    pub fn undecoded_entries(&self) -> Vec<String> {
        self.closures
            .keys()
            .filter(|entry| {
                !self
                    .index
                    .contains_key(&format!("{}:{entry}", NodeKind::Decoded.prefix()))
            })
            .cloned()
            .collect()
    }

    /// The plan: each dependency at least as early as its dependents, nodes in tier and then
    /// dependency order, ties by ID.
    ///
    /// # Panics
    ///
    /// A dependency names no node, or the dependencies form a cycle: both are mistakes of the
    /// code listing them, which the plan's tests exercise.
    #[must_use]
    pub fn finish(mut self) -> LoadPlan {
        let count = self.drafts.len();
        let deps: Vec<Vec<usize>> = self
            .drafts
            .iter()
            .map(|(id, _, _, deps)| {
                deps.iter()
                    .map(|dep| {
                        *self
                            .index
                            .get(dep)
                            .unwrap_or_else(|| panic!("{id} needs {dep}, which the plan lacks"))
                    })
                    .collect()
            })
            .collect();
        // A dependency is needed as early as its earliest dependent: lower tiers until stable
        // (a DAG settles within its depth).
        loop {
            let mut moved = false;
            for at in 0..count {
                let tier = self.drafts[at].2;
                for &dep in &deps[at] {
                    if self.drafts[dep].2 > tier {
                        self.drafts[dep].2 = tier;
                        moved = true;
                    }
                }
            }
            if !moved {
                break;
            }
        }
        // Kahn's order, always taking the ready node of the lowest (tier, ID).
        let mut waiting: Vec<usize> = deps.iter().map(Vec::len).collect();
        let mut dependents = vec![Vec::new(); count];
        for (at, needs) in deps.iter().enumerate() {
            for &dep in needs {
                dependents[dep].push(at);
            }
        }
        let key = |at: usize| (self.drafts[at].2, self.drafts[at].0.clone());
        let mut ready: BTreeSet<((Tier, String), usize)> = (0..count)
            .filter(|&at| waiting[at] == 0)
            .map(|at| (key(at), at))
            .collect();
        let mut order = Vec::with_capacity(count);
        while let Some(entry) = ready.pop_first() {
            let at = entry.1;
            order.push(at);
            for &next in &dependents[at] {
                waiting[next] -= 1;
                if waiting[next] == 0 {
                    ready.insert((key(next), next));
                }
            }
        }
        assert_eq!(
            order.len(),
            count,
            "the load plan's dependencies form a cycle"
        );
        let mut placed = vec![0; count];
        for (position, &at) in order.iter().enumerate() {
            placed[at] = position;
        }
        let file_roots = self
            .closures
            .values()
            .flatten()
            .filter_map(|file| file.rsplit_once('/').map(|(root, _)| root.to_owned()))
            .collect();
        let nodes: Vec<Node> = order
            .iter()
            .map(|&at| {
                let (id, kind, tier, _) = &self.drafts[at];
                let mut needs: Vec<usize> = deps[at].iter().map(|&dep| placed[dep]).collect();
                needs.sort_unstable();
                Node {
                    id: id.clone(),
                    kind: *kind,
                    tier: *tier,
                    deps: needs,
                }
            })
            .collect();
        let index = nodes
            .iter()
            .enumerate()
            .map(|(at, node)| (node.id.clone(), at))
            .collect();
        LoadPlan {
            nodes,
            index,
            file_roots,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closures() -> Closures {
        [(
            "figure".to_owned(),
            vec!["chars/figure.gltf".to_owned(), "chars/skin.png".to_owned()],
        )]
        .into_iter()
        .collect()
    }

    /// A node added in two tiers stays once, at the earlier tier, and pulls its dependencies
    /// with it; every node follows the nodes it needs.
    #[test]
    fn nodes_are_listed_once_at_their_earliest_tier() {
        let mut plan = PlanBuilder::new(closures());
        let figure = PartSpec {
            name: "Ranger".into(),
            entries: vec!["figure".into()],
            material: true,
            pipelines: vec!["skinned"],
            derived: Vec::new(),
        };
        plan.part(&figure, Tier::Rest);
        let part = plan.part(&figure, Tier::Spawn);
        plan.node(NodeKind::Area, "1", Tier::Picker, &[part]);
        let plan = plan.finish();
        let ids: Vec<&str> = plan.nodes().iter().map(|node| node.id.as_str()).collect();
        let unique: BTreeSet<&str> = ids.iter().copied().collect();
        assert_eq!(ids.len(), unique.len());
        assert!(plan.nodes().iter().all(|node| node.tier == Tier::Picker));
        for (at, node) in plan.nodes().iter().enumerate() {
            assert!(
                node.deps.iter().all(|&dep| dep < at),
                "{} before its needs",
                node.id
            );
        }
        assert_eq!(
            plan.get("file:chars/skin.png").map(|node| node.kind),
            Some(NodeKind::File)
        );
        assert!(plan.covers_file("chars/other.png"));
        assert!(!plan.covers_file("kits/house.gltf"));
    }

    #[test]
    #[should_panic(expected = "cycle")]
    fn a_cycle_is_refused() {
        let mut plan = PlanBuilder::default();
        plan.node(NodeKind::Derived, "a", Tier::Rest, &["derived:b".into()]);
        plan.node(NodeKind::Derived, "b", Tier::Rest, &["derived:a".into()]);
        let _ = plan.finish();
    }

    #[test]
    fn a_kind_is_read_from_its_prefix() {
        assert_eq!(
            NodeKind::of_id("pipeline:skinned"),
            Some(NodeKind::Pipeline)
        );
        assert_eq!(NodeKind::of_id("unknown:x"), None);
        assert_eq!(NodeKind::of_id("plain"), None);
    }
}
