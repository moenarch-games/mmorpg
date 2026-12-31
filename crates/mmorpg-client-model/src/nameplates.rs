//! Overhead nameplates (#1651, Atlas 5.2.i1651): which units carry a plate, how loud it is, whether
//! it shows a health bar and level, and where each plate goes on screen once projected. Both
//! clients draw the result with their own toolkit (egui on native, DOM in the browser); the
//! measures and colours come from the shared theme's `nameplate` sections.
//!
//! Everything here reads only the received projection: a unit's plate shows the health share,
//! level and claim the zone already sends that viewer. Nothing decides an outcome.
//!
//! The arrangement is bounded: at most [`MAX_PLATES`] plates, each tried at most
//! [`MAX_NUDGES`]` + 1` heights against the plates already placed, so one frame tests at most
//! [`MAX_OVERLAP_TESTS`] pairs however crowded the scene.
use crate::{frames, theme};
use mmorpg_core::{EntityKind, EntityRef, EntitySnapshot, ZoneSnapshot};
use serde::Serialize;

/// The nameplate visibility setting (a `hud.*` preference beside the HUD layout's, #1650).
pub const NAMEPLATES: &str = "hud.nameplates";
/// The nameplate size setting: a share of the theme's measures.
pub const NAMEPLATE_SCALE: &str = "hud.nameplate_scale";
/// The size setting's limits.
pub const SCALE: crate::hud_layout::Limits = crate::hud_layout::Limits {
    min: 0.75,
    max: 1.5,
};

/// Plates beyond this many (by priority) are not drawn in a frame.
pub const MAX_PLATES: usize = 24;
/// How many plate heights a plate may move up to clear the plates above it in priority.
pub const MAX_NUDGES: usize = 3;
/// The most rectangle tests one arrangement makes.
pub const MAX_OVERLAP_TESTS: usize = MAX_PLATES * (MAX_PLATES - 1) / 2 * (MAX_NUDGES + 1);
/// Plates farther than this from the eye are not drawn.
pub const RANGE_METRES: f32 = 60.0;
/// Plates fade out over the last share of [`RANGE_METRES`].
const FADE_FROM_METRES: f32 = RANGE_METRES * 0.7;

/// Which units show a plate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameplateMode {
    /// Every unit in sight but the viewer.
    #[default]
    All,
    /// Hostile units, party members, the selection and quest NPCs.
    Relevant,
    /// Only the selection; quest markers still show.
    Selected,
}

impl NameplateMode {
    pub const ALL: [Self; 3] = [Self::All, Self::Relevant, Self::Selected];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Relevant => "relevant",
            Self::Selected => "selected",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.id() == id)
    }
}

/// The stored nameplate preferences.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct NameplateOptions {
    pub mode: NameplateMode,
    pub scale: f32,
}

impl Default for NameplateOptions {
    fn default() -> Self {
        Self {
            mode: NameplateMode::All,
            scale: 1.0,
        }
    }
}

impl NameplateOptions {
    /// The options the stored settings describe; a missing or mistyped value keeps its default.
    #[must_use]
    pub fn from_settings(lookup: impl Fn(&str) -> Option<crate::hud_layout::HudValue>) -> Self {
        use crate::hud_layout::HudValue;
        let mode = match lookup(NAMEPLATES) {
            Some(HudValue::Choice(id)) => NameplateMode::from_id(&id).unwrap_or_default(),
            _ => NameplateMode::default(),
        };
        let scale = match lookup(NAMEPLATE_SCALE) {
            Some(HudValue::Number(value)) => value as f32,
            Some(HudValue::Integer(value)) => value as f32,
            _ => 1.0,
        };
        Self {
            mode,
            scale: SCALE.clamp(scale, 1.0),
        }
    }
}

/// Whose side a unit is on, which colours its name and bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Hostile,
    Npc,
    Player,
    Neutral,
}

impl Tone {
    #[must_use]
    pub fn of(unit: &EntitySnapshot) -> Self {
        if unit.flags.hostile {
            Self::Hostile
        } else {
            match unit.kind {
                EntityKind::Npc => Self::Npc,
                EntityKind::Player => Self::Player,
                EntityKind::Creature | EntityKind::Minion => Self::Neutral,
            }
        }
    }

    /// The name's colour (the shared theme's dispositions).
    #[must_use]
    pub fn name_color(self) -> theme::Rgba {
        let d = &theme::shared().game.disposition;
        match self {
            Self::Hostile => d.hostile,
            Self::Npc => d.npc,
            Self::Player => d.player,
            Self::Neutral => d.neutral,
        }
    }

    /// The health fill's colour.
    #[must_use]
    pub fn health_color(self) -> theme::Rgba {
        let n = &theme::shared().game.nameplate;
        match self {
            Self::Hostile => n.health_hostile,
            Self::Neutral => n.health_neutral,
            Self::Npc | Self::Player => n.health_friendly,
        }
    }
}

/// How loud a plate is. Ordered: a louder plate wins its place in a crowd.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Emphasis {
    /// Healthy idle friends and neutral units: a muted name, no bar.
    Quiet,
    /// Hostile, wounded or fighting units and quest NPCs.
    Notable,
    /// The viewer's party members.
    Party,
    /// The viewer's selection: larger, with a gold-edged bar.
    Selected,
}

/// One unit's plate: what it says and how loud it is. Positions are the client's.
#[derive(Clone, Debug, PartialEq)]
pub struct PlateView {
    pub entity: EntityRef,
    pub name: String,
    /// The projected level, shown for creatures, minions and players.
    pub level: Option<u8>,
    pub tone: Tone,
    pub emphasis: Emphasis,
    /// Another player claimed it: the name reads muted.
    pub tapped: bool,
    /// The bar's projected health share, 0–100, or `None` for a plate without a bar.
    pub health: Option<u8>,
    /// A quest marker hangs over the plate (#1648): the arrangement keeps room for it.
    pub marker: bool,
}

impl PlateView {
    /// The name's colour after a claim.
    #[must_use]
    pub fn name_color(&self) -> theme::Rgba {
        if self.tapped {
            theme::shared().game.nameplate.tapped
        } else {
            self.tone.name_color()
        }
    }

    #[must_use]
    pub fn selected(&self) -> bool {
        self.emphasis == Emphasis::Selected
    }
}

/// Whether the viewer's party has `unit` (a known in-zone member).
fn in_party(snapshot: &ZoneSnapshot, entity: EntityRef) -> bool {
    let EntityRef::Player(player) = entity else {
        return false;
    };
    snapshot
        .party
        .as_ref()
        .and_then(|party| party.roster.as_ref())
        .is_some_and(|roster| {
            roster
                .members
                .iter()
                .any(|member| member.player == Some(player))
        })
}

/// `unit`'s plate for `snapshot`'s viewer, or `None` while it shows none: the viewer itself, the
/// dead, and units `options` leaves out. `quest_npc` says the unit carries a quest marker.
#[must_use]
pub fn plate(
    snapshot: &ZoneSnapshot,
    unit: &EntitySnapshot,
    name: &str,
    quest_npc: bool,
    options: NameplateOptions,
) -> Option<PlateView> {
    let entity = unit.entity();
    if entity == EntityRef::Player(snapshot.viewer_id) || unit.flags.dead {
        return None;
    }
    let tone = Tone::of(unit);
    let selected = snapshot.viewer.target == Some(entity);
    let party = in_party(snapshot, entity);
    let wounded = unit.health_percent < 100;
    let emphasis = if selected {
        Emphasis::Selected
    } else if party {
        Emphasis::Party
    } else if tone == Tone::Hostile || wounded || unit.flags.in_combat || quest_npc {
        Emphasis::Notable
    } else {
        Emphasis::Quiet
    };
    let shown = match options.mode {
        NameplateMode::All => true,
        NameplateMode::Relevant => emphasis > Emphasis::Quiet,
        // The four-slot rules have no enemy selection. Keep the setting for friends.
        NameplateMode::Selected => {
            selected || (snapshot.viewer.fight.is_some() && tone == Tone::Hostile)
        }
    };
    if !shown {
        return None;
    }
    // Healthy idle friends carry no bar: the scene is not a wall of full green bars.
    let bar = selected
        || party
        || wounded
        || unit.flags.in_combat
        || (tone == Tone::Hostile && unit.kind != EntityKind::Npc);
    Some(PlateView {
        entity,
        name: frames::capitalised(name),
        level: (unit.kind != EntityKind::Npc).then_some(unit.level),
        tone,
        emphasis,
        tapped: unit.flags.tapped_by_other,
        health: bar.then_some(unit.health_percent.min(100)),
        marker: quest_npc,
    })
}

/// A plate's measures in logical pixels: its bar and text sizes at a distance's scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlateSize {
    pub bar_width: f32,
    pub bar_height: f32,
    pub name: f32,
    pub level: f32,
    pub gap: f32,
    /// The quest marker's size; 0 without one.
    pub marker: f32,
    /// The name line and, when shown, the bar under it: where a quest marker sits on top.
    pub body: f32,
    /// The whole plate's box: the wider of the bar and the name line, over the marker, name and
    /// bar.
    pub width: f32,
    pub height: f32,
}

/// The distance share of the size: full up close, shrinking to 80 % far off, so plates keep a
/// bounded screen size instead of a world size.
#[must_use]
pub fn distance_scale(distance: f32) -> f32 {
    (1.0 - (distance - 12.0).max(0.0) / 165.0).clamp(0.8, 1.0)
}

/// The plate's opacity: faded over the last share of [`RANGE_METRES`]; zero beyond it.
#[must_use]
pub fn distance_alpha(distance: f32) -> f32 {
    (1.0 - (distance - FADE_FROM_METRES) / (RANGE_METRES - FADE_FROM_METRES)).clamp(0.0, 1.0)
}

/// An estimate of a name line's width in logical pixels: average glyph widths, the same on both
/// clients, so they arrange a crowd identically whatever their fonts measure.
#[must_use]
pub fn text_width(chars: usize, size: f32) -> f32 {
    chars as f32 * size * 0.56
}

/// The measures of `view`'s plate at `scale` (the size setting times [`distance_scale`]).
#[must_use]
pub fn plate_size(view: &PlateView, scale: f32) -> PlateSize {
    let sizes = &theme::shared().nameplate;
    let (bar_width, bar_height, name) = if view.selected() {
        (
            sizes.bar_width_selected,
            sizes.bar_height_selected,
            sizes.name_selected,
        )
    } else {
        (sizes.bar_width, sizes.bar_height, sizes.name)
    };
    let gap = sizes.gap * scale;
    let name = name * scale;
    let bar_width = bar_width * scale;
    let bar_height = bar_height * scale;
    let marker = if view.marker {
        sizes.marker * scale
    } else {
        0.0
    };
    let body = name * 1.2
        + if view.health.is_some() {
            gap + bar_height
        } else {
            0.0
        };
    let level = sizes.level * scale;
    let level_width = view.level.map_or(0.0, |value| {
        text_width(value.to_string().len(), level) + name * 0.3
    });
    PlateSize {
        bar_width,
        bar_height,
        name,
        level,
        gap,
        marker,
        body,
        width: bar_width.max(text_width(view.name.chars().count(), name) + level_width),
        height: marker + body,
    }
}

/// One plate to arrange: where its anchor projects, in logical pixels, and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// The anchor above the unit's head on screen: the plate's bottom centre.
    pub x: f32,
    pub y: f32,
    pub distance: f32,
    pub emphasis: Emphasis,
    pub width: f32,
    pub height: f32,
}

/// Where a plate goes: its bottom centre and opacity.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Placed {
    /// The candidate's index.
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub alpha: f32,
}

/// The deterministic work of one arrangement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArrangeWork {
    pub candidates: usize,
    pub placed: usize,
    pub overlap_tests: usize,
}

const SPACING: f32 = 2.0;

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Arranges `candidates` on a `viewport` of logical pixels: the loudest and nearest first, each
/// at its anchor or nudged up by whole plate heights to clear the plates already placed. A plate
/// that still overlaps is left out, except the selection, which always shows at its anchor.
/// Plates off screen are left out. Bounded by [`MAX_PLATES`] and [`MAX_NUDGES`].
#[must_use]
pub fn arrange(candidates: &[Candidate], viewport: [f32; 2]) -> (Vec<Placed>, ArrangeWork) {
    let mut order: Vec<usize> = (0..candidates.len())
        .filter(|&index| {
            let c = &candidates[index];
            c.distance <= RANGE_METRES
                && c.x + c.width / 2.0 >= 0.0
                && c.x - c.width / 2.0 <= viewport[0]
                && c.y >= 0.0
                && c.y - c.height <= viewport[1]
        })
        .collect();
    order.sort_by(|&a, &b| {
        let (a_c, b_c) = (&candidates[a], &candidates[b]);
        b_c.emphasis
            .cmp(&a_c.emphasis)
            .then(a_c.distance.total_cmp(&b_c.distance))
            .then(a.cmp(&b))
    });
    order.truncate(MAX_PLATES);
    let mut work = ArrangeWork {
        candidates: candidates.len(),
        ..ArrangeWork::default()
    };
    let mut boxes: Vec<[f32; 4]> = Vec::with_capacity(order.len());
    let mut placed = Vec::with_capacity(order.len());
    for index in order {
        let c = &candidates[index];
        let rect = |lift: f32| {
            [
                c.x - c.width / 2.0,
                c.y - c.height - lift,
                c.x + c.width / 2.0,
                c.y - lift,
            ]
        };
        let mut spot = None;
        for nudge in 0..=MAX_NUDGES {
            let lift = nudge as f32 * (c.height + SPACING);
            let candidate = rect(lift);
            let mut clear = true;
            for other in &boxes {
                work.overlap_tests += 1;
                if overlaps(candidate, *other) {
                    clear = false;
                    break;
                }
            }
            if clear {
                spot = Some(lift);
                break;
            }
        }
        let lift = match spot {
            Some(lift) => lift,
            None if c.emphasis == Emphasis::Selected => 0.0,
            None => continue,
        };
        boxes.push(rect(lift));
        placed.push(Placed {
            index,
            x: c.x,
            y: c.y - lift,
            alpha: distance_alpha(c.distance),
        });
    }
    work.placed = placed.len();
    (placed, work)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud_layout::HudValue;
    use crate::test_support::snapshot;
    use mmorpg_core::{EntityFlags, PartyMember, PartyRoster, PartyState};

    fn unit(kind: EntityKind, id: u32) -> EntitySnapshot {
        EntitySnapshot {
            kind,
            id,
            appearance: 0,
            position: [0; 3],
            velocity: [0; 3],
            facing: 0,
            level: 4,
            health_percent: 100,
            flags: EntityFlags::default(),
        }
    }

    #[test]
    fn plates_are_quiet_for_idle_friends_and_loud_for_the_selection() {
        let mut view = snapshot(1, 1);
        let options = NameplateOptions::default();
        let npc = unit(EntityKind::Npc, 3);
        let plate_of = |view: &ZoneSnapshot, unit: &EntitySnapshot, quest| {
            plate(view, unit, "hilda", quest, options).unwrap()
        };
        let quiet = plate_of(&view, &npc, false);
        assert_eq!(
            (
                quiet.emphasis,
                quiet.health,
                quiet.level,
                quiet.name.as_str()
            ),
            (Emphasis::Quiet, None, None, "Hilda")
        );
        assert_eq!(plate_of(&view, &npc, true).emphasis, Emphasis::Notable);
        let mut wolf = unit(EntityKind::Creature, 7);
        wolf.flags.hostile = true;
        let hostile = plate_of(&view, &wolf, false);
        assert_eq!(
            (
                hostile.tone,
                hostile.emphasis,
                hostile.health,
                hostile.level
            ),
            (Tone::Hostile, Emphasis::Notable, Some(100), Some(4))
        );
        view.viewer.target = Some(wolf.entity());
        wolf.health_percent = 62;
        wolf.flags.tapped_by_other = true;
        let selected = plate_of(&view, &wolf, false);
        assert!(selected.selected() && selected.tapped);
        assert_eq!(selected.health, Some(62));
        assert_eq!(selected.name_color(), theme::shared().game.nameplate.tapped);
        // The viewer and the dead carry none.
        let mut own = unit(EntityKind::Player, 1);
        assert_eq!(plate(&view, &own, "you", false, options), None);
        own.id = 2;
        own.flags.dead = true;
        assert_eq!(plate(&view, &own, "Player 2", false, options), None);
    }

    #[test]
    fn party_members_show_their_health_and_modes_filter_plates() {
        let mut view = snapshot(1, 1);
        let friend = unit(EntityKind::Player, 2);
        let stranger = unit(EntityKind::Player, 3);
        view.party = Some(PartyState {
            revision: 1,
            roster: Some(PartyRoster {
                party: 1,
                version: 1,
                members: [1, 2]
                    .map(|id| PartyMember {
                        name: format!("P{id}"),
                        player: Some(id),
                        online: true,
                    })
                    .to_vec(),
            }),
            invite: None,
        });
        let all = NameplateOptions::default();
        let member = plate(&view, &friend, "Player 2", false, all).unwrap();
        assert_eq!(
            (member.emphasis, member.health),
            (Emphasis::Party, Some(100))
        );
        assert_eq!(
            plate(&view, &stranger, "Player 3", false, all).map(|p| p.health),
            Some(None)
        );
        let relevant = NameplateOptions {
            mode: NameplateMode::Relevant,
            ..all
        };
        assert!(plate(&view, &friend, "Player 2", false, relevant).is_some());
        assert_eq!(plate(&view, &stranger, "Player 3", false, relevant), None);
        let selected = NameplateOptions {
            mode: NameplateMode::Selected,
            ..all
        };
        assert_eq!(plate(&view, &friend, "Player 2", false, selected), None);
        view.viewer.target = Some(stranger.entity());
        assert!(plate(&view, &stranger, "Player 3", false, selected).is_some());
    }

    #[test]
    fn nearby_hostiles_keep_their_bars_without_enemy_selection() {
        let mut view = snapshot(1, 1);
        let options = NameplateOptions {
            mode: NameplateMode::Selected,
            ..Default::default()
        };
        view.viewer.fight = Some(mmorpg_core::FightBar {
            weapon: None,
            shield: false,
            chain: 0,
            charge: 0,
            opening: 0,
            ring: None,
            aiming: false,
        });
        for kind in [EntityKind::Player, EntityKind::Creature] {
            let mut enemy = unit(kind, 2);
            assert!(plate(&view, &enemy, "Neutral", false, options).is_none());
            enemy.flags.hostile = true;
            assert_eq!(
                plate(&view, &enemy, "Enemy", false, options)
                    .unwrap()
                    .health,
                Some(100)
            );
        }
    }

    #[test]
    fn options_read_their_settings_within_limits() {
        assert_eq!(
            NameplateOptions::from_settings(|_| None),
            NameplateOptions::default()
        );
        let options = NameplateOptions::from_settings(|id| match id {
            NAMEPLATES => Some(HudValue::Choice("relevant".into())),
            NAMEPLATE_SCALE => Some(HudValue::Number(9.0)),
            _ => None,
        });
        assert_eq!(options.mode, NameplateMode::Relevant);
        assert!((options.scale - SCALE.max).abs() < f32::EPSILON);
    }

    #[test]
    fn plates_keep_a_bounded_screen_size() {
        let mut view = PlateView {
            entity: EntityRef::Creature(mmorpg_core::CreatureId::new(7)),
            name: "Grey wolf".into(),
            level: Some(4),
            tone: Tone::Hostile,
            emphasis: Emphasis::Notable,
            tapped: false,
            health: Some(100),
            marker: false,
        };
        let near = plate_size(&view, distance_scale(5.0));
        let far = plate_size(&view, distance_scale(55.0));
        let sizes = theme::shared().nameplate;
        assert!((near.bar_width - sizes.bar_width).abs() < 1e-3);
        assert!((far.bar_width / near.bar_width - 0.8).abs() < 1e-3);
        // A quest marker adds its room on top; a plate without a bar is only its name line.
        view.marker = true;
        assert!((plate_size(&view, 1.0).height - near.height - sizes.marker).abs() < 1e-3);
        view.health = None;
        assert!((plate_size(&view, 1.0).body - sizes.name * 1.2).abs() < 1e-3);
        view.emphasis = Emphasis::Selected;
        assert!(plate_size(&view, 1.0).bar_width > near.bar_width);
        assert!((distance_alpha(30.0) - 1.0).abs() < f32::EPSILON);
        assert!(distance_alpha(RANGE_METRES) <= f32::EPSILON);
    }

    fn candidate(x: f32, y: f32, distance: f32, emphasis: Emphasis) -> Candidate {
        Candidate {
            x,
            y,
            distance,
            emphasis,
            width: 90.0,
            height: 22.0,
        }
    }

    #[test]
    fn a_crowd_stacks_by_priority_within_its_bounds() {
        let viewport = [1280.0, 720.0];
        // Three plates on one spot: the selection keeps it, the nearer of the others moves up
        // one plate, the farther two.
        let (placed, work) = arrange(
            &[
                candidate(400.0, 300.0, 20.0, Emphasis::Quiet),
                candidate(400.0, 300.0, 10.0, Emphasis::Quiet),
                candidate(405.0, 302.0, 30.0, Emphasis::Selected),
            ],
            viewport,
        );
        let at: Vec<_> = placed.iter().map(|p| (p.index, p.y)).collect();
        assert_eq!(at, [(2, 302.0), (1, 276.0), (0, 252.0)]);
        // The selection tests nothing; the nearer quiet plate 1 + 1; the farther 1 + 2 + 2.
        assert_eq!(work.overlap_tests, 7);
        // A fifth on the same spot finds no room and is left out; off-screen ones never count.
        let mut many = vec![candidate(400.0, 300.0, 5.0, Emphasis::Notable); 5];
        many.push(candidate(-200.0, 300.0, 5.0, Emphasis::Notable));
        many.push(candidate(400.0, 300.0, 90.0, Emphasis::Notable));
        let (placed, _) = arrange(&many, viewport);
        assert_eq!(placed.len(), MAX_NUDGES + 1);
        // However crowded, the work stays bounded.
        let crowd = vec![candidate(640.0, 360.0, 8.0, Emphasis::Selected); 200];
        let (placed, work) = arrange(&crowd, viewport);
        assert_eq!(placed.len(), MAX_PLATES);
        assert!(work.overlap_tests <= MAX_OVERLAP_TESTS);
    }
}
