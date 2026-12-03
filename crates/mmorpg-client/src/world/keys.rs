//! Numeric identities for native and browser WebGPU draws. Text is retained for
//! authored names and diagnostics. Posed figures and their parts use typed keys.
use mmorpg_core::EntityRef;
use mmorpg_presentation::units::imported::Throwable;
use std::{
    collections::HashMap,
    fmt,
    sync::{
        Arc, LazyLock, RwLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone, Debug)]
struct Name(Arc<Label>);

#[derive(Debug)]
struct Label {
    id: u64,
    text: Arc<str>,
}

#[derive(Default)]
struct Names {
    ids: HashMap<Arc<str>, Weak<Label>>,
    next_id: u64,
    clean_at: usize,
}

static NAMES: LazyLock<RwLock<Names>> = LazyLock::new(RwLock::default);

impl Name {
    fn intern(label: &str) -> Self {
        let find = |names: &Names| names.ids.get(label).and_then(Weak::upgrade);
        if let Some(id) = find(&NAMES.read().expect("draw names are not poisoned")) {
            return Self(id);
        }
        let mut names = NAMES.write().expect("draw names are not poisoned");
        if let Some(id) = find(&names) {
            return Self(id);
        }
        // Effect and projectile names leave the table after their last frame.
        // Sweep by table size so steady-state draws do no maintenance.
        if names.ids.len() >= names.clean_at {
            names.ids.retain(|_, value| value.strong_count() > 0);
            names.clean_at = (names.ids.len() * 2).max(256);
        }
        let text: Arc<str> = label.into();
        let id = Arc::new(Label {
            id: names.next_id,
            text: Arc::clone(&text),
        });
        names.next_id += 1;
        names.ids.insert(text, Arc::downgrade(&id));
        Self(id)
    }

    fn label(&self) -> &str {
        &self.0.text
    }
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}
impl Eq for Name {}
impl PartialOrd for Name {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Name {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.id.cmp(&other.0.id)
    }
}
impl std::hash::Hash for Name {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.id.hash(state);
    }
}

/// A resource's mesh identity. Authored names retain their meaning across replacement;
/// freshly baked geometry receives an identity for the lifetime of that baked resource.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ResourceKey(Resource);

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
enum Resource {
    Named(Name),
    Baked(u64),
}

impl ResourceKey {
    pub(crate) fn baked() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(Resource::Baked(NEXT.fetch_add(1, Ordering::Relaxed)))
    }
}

impl From<&str> for ResourceKey {
    fn from(label: &str) -> Self {
        Self(Resource::Named(Name::intern(label)))
    }
}

impl From<String> for ResourceKey {
    fn from(label: String) -> Self {
        Self::from(label.as_str())
    }
}

impl fmt::Display for ResourceKey {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Resource::Named(name) => write!(out, "{}", name.label()),
            Resource::Baked(id) => write!(out, "baked-{id}"),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
enum Root {
    Named(Name),
    Unit(EntityRef),
    Livestock(u32),
    Ambient(usize),
    KitEffect(u64),
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum Part {
    #[default]
    None,
    Chore,
    Worn,
    Hair,
    Beard,
    Head,
    Drop,
    Knife,
    Flask,
    Bomb,
    Item(usize),
    Plate(usize),
    Mesh(usize),
    EffectMesh(usize),
}

impl From<Throwable> for Part {
    fn from(item: Throwable) -> Self {
        match item {
            Throwable::Knife => Self::Knife,
            Throwable::Flask => Self::Flask,
            Throwable::Bomb => Self::Bomb,
        }
    }
}

/// A draw, or the common prefix of a posed figure's primitive draws.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DrawKey {
    root: Root,
    parts: [Part; 3],
}

impl DrawKey {
    fn root(root: Root) -> Self {
        Self {
            root,
            parts: [Part::None; 3],
        }
    }

    pub(crate) fn unit(entity: EntityRef) -> Self {
        Self::root(Root::Unit(entity))
    }

    pub(crate) fn kit_effect(id: u64, primitive: usize) -> Self {
        Self::root(Root::KitEffect(id)).part(Part::EffectMesh(primitive))
    }

    pub(crate) fn animal(npc: Option<u32>, index: usize) -> Self {
        Self::root(npc.map_or(Root::Ambient(index), Root::Livestock))
    }

    pub(crate) fn part(&self, next: Part) -> Self {
        let mut draw = self.clone();
        *draw
            .parts
            .iter_mut()
            .find(|part| **part == Part::None)
            .expect("a draw has at most three parts") = next;
        draw
    }

    fn base_name(&self) -> Option<&str> {
        match &self.root {
            Root::Named(name) => Some(name.label()),
            _ => None,
        }
    }

    /// The complete authored name, when the draw has no model-part suffix.
    pub(crate) fn named(&self) -> Option<&str> {
        if self.parts[0] == Part::None {
            self.base_name()
        } else {
            None
        }
    }

    pub(crate) fn is_unit_or_effect(&self) -> bool {
        matches!(self.root, Root::Unit(_))
            || self
                .base_name()
                .is_some_and(|name| name.starts_with("unit-") || name.starts_with("fx-"))
    }

    pub fn starts_with(&self, prefix: &str) -> bool {
        if let Some(name) = self.named() {
            name.starts_with(prefix)
        } else {
            self.base_name()
                .is_some_and(|name| name.starts_with(prefix))
                || self.to_string().starts_with(prefix)
        }
    }
}

impl From<&str> for DrawKey {
    fn from(label: &str) -> Self {
        Self::root(Root::Named(Name::intern(label)))
    }
}

impl From<String> for DrawKey {
    fn from(label: String) -> Self {
        Self::from(label.as_str())
    }
}

impl fmt::Display for DrawKey {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        use mmorpg_core::EntityKind;
        match &self.root {
            Root::Named(name) => write!(out, "{}", name.label())?,
            Root::Unit(entity) => {
                let kind = match entity.kind() {
                    EntityKind::Player => "player",
                    EntityKind::Creature => "creature",
                    EntityKind::Npc => "npc",
                    EntityKind::Minion => "minion",
                };
                write!(out, "unit-{kind}-{}", entity.id())?;
            }
            Root::Livestock(id) => write!(out, "livestock-{id}")?,
            Root::Ambient(id) => write!(out, "ambient-{id}")?,
            Root::KitEffect(id) => write!(out, "kit-effect-{id}")?,
        }
        for part in self.parts {
            match part {
                Part::None => {}
                Part::Chore => out.write_str("-chore")?,
                Part::Worn => out.write_str("-worn")?,
                Part::Hair => out.write_str("-hair")?,
                Part::Beard => out.write_str("-beard")?,
                Part::Head => out.write_str("-head")?,
                Part::Drop => out.write_str("-drop")?,
                Part::Knife => out.write_str("-knife")?,
                Part::Flask => out.write_str("-flask")?,
                Part::Bomb => out.write_str("-bomb")?,
                Part::Item(slot) => write!(out, "-item-{slot}")?,
                Part::Plate(slot) => write!(out, "-plate-{slot}")?,
                Part::Mesh(index) => write!(out, "-mesh-{index}")?,
                Part::EffectMesh(index) => write!(out, "-{index}")?,
            };
        }
        Ok(())
    }
}
