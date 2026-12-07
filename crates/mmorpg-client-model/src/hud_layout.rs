//! The HUD layout preference definition (#1650, Atlas 5.2.i1650): which HUD panels a player may
//! move, scale and hide, the settings that store them, their readable limits, and the one
//! placement rule both clients use to turn an anchor and offset into an on-screen position.
//!
//! This is data and arithmetic only. Each toolkit lays out its own panels (egui areas on native,
//! CSS Grid/Flexbox inside positioned containers in the browser) and asks this module only where
//! a panel's outer box goes. The values live in the shared settings catalogue
//! (`content/settings/catalog.json`, category `settings.category.hud`) as ordinary typed User
//! preferences, so they save, reset, export and import through the `settings` package like any
//! other preference. Nothing here is gameplay.
//!
//! A panel's anchor is one of nine screen points, or [`Anchor::Default`]: the client's own
//! responsive placement, which is what every panel uses until the player moves it. An offset is
//! measured in logical pixels (egui points, CSS pixels) from the anchor point, exactly as
//! `egui::Area::anchor` reads it: the panel's matching point sits at the screen's anchor point
//! plus the offset. [`place`] then clamps the panel inside the viewport, so a smaller window
//! never leaves a control off screen.
use serde::{Deserialize, Serialize};

/// A HUD panel a player may arrange. The [`id`](Self::id) is stable: it names the panel's settings
/// and is what other UI work (nameplates and frames, #1651) refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudWidget {
    PlayerFrame,
    TargetFrame,
    Party,
    /// The action bar with the player's cast bar above it.
    ActionBar,
    QuestTracker,
    Chat,
    Minimap,
}

impl HudWidget {
    /// Every arrangeable panel, in the order the editor lists them.
    pub const ALL: [Self; 7] = [
        Self::PlayerFrame,
        Self::TargetFrame,
        Self::Party,
        Self::ActionBar,
        Self::QuestTracker,
        Self::Chat,
        Self::Minimap,
    ];

    /// The stable identity, as in the setting ids (`hud.<id>.anchor`).
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::PlayerFrame => "player_frame",
            Self::TargetFrame => "target_frame",
            Self::Party => "party",
            Self::ActionBar => "action_bar",
            Self::QuestTracker => "quest_tracker",
            Self::Chat => "chat",
            Self::Minimap => "minimap",
        }
    }

    /// The panel's name on its edit handle.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PlayerFrame => "Player frame",
            Self::TargetFrame => "Target frame",
            Self::Party => "Party",
            Self::ActionBar => "Action bar",
            Self::QuestTracker => "Quest tracker",
            Self::Chat => "Chat",
            Self::Minimap => "Minimap",
        }
    }

    /// Whether the player may hide the panel. The player and target frames and the action bar
    /// carry combat state the game cannot be played without, so they always show.
    #[must_use]
    pub const fn optional(self) -> bool {
        matches!(
            self,
            Self::Party | Self::QuestTracker | Self::Chat | Self::Minimap
        )
    }

    /// Whether the panel appears only in context (a target, a party). The editor shows a labelled
    /// placeholder in its place, so it can be arranged without a target or a party.
    #[must_use]
    pub const fn contextual(self) -> bool {
        matches!(self, Self::TargetFrame | Self::Party)
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|widget| widget.id() == id)
    }

    /// The setting id of one of the panel's fields.
    #[must_use]
    pub fn setting(self, field: Field) -> String {
        format!("hud.{}.{}", self.id(), field.id())
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// One stored field of a panel's placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Anchor,
    X,
    Y,
    Scale,
    /// Only for [`HudWidget::optional`] panels.
    Visible,
}

impl Field {
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Anchor => "anchor",
            Self::X => "x",
            Self::Y => "y",
            Self::Scale => "scale",
            Self::Visible => "visible",
        }
    }

    /// The fields `widget` stores.
    pub fn of(widget: HudWidget) -> impl Iterator<Item = Self> {
        [Self::Anchor, Self::X, Self::Y, Self::Scale, Self::Visible]
            .into_iter()
            .filter(move |field| *field != Self::Visible || widget.optional())
    }
}

/// The interface scale every HUD panel's own scale multiplies.
pub const UI_SCALE: &str = "hud.ui_scale";
/// Panel backgrounds' opacity, as a share of the shared theme's own (1 is the theme's look).
pub const PANEL_OPACITY: &str = "hud.panel_opacity";

/// Inclusive bounds of a number setting.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Limits {
    pub min: f32,
    pub max: f32,
}

impl Limits {
    /// `value` inside the bounds; a non-finite value becomes `fallback`.
    #[must_use]
    pub fn clamp(self, value: f32, fallback: f32) -> f32 {
        if value.is_finite() {
            value.clamp(self.min, self.max)
        } else {
            fallback
        }
    }
}

/// One panel's own scale.
pub const PANEL_SCALE: Limits = Limits {
    min: 0.75,
    max: 1.5,
};
/// The interface scale.
pub const INTERFACE_SCALE: Limits = Limits {
    min: 0.75,
    max: 1.5,
};
/// The product of both scales a panel is drawn at: text stays readable and controls usable.
pub const EFFECTIVE_SCALE: Limits = Limits {
    min: 0.75,
    max: 2.0,
};
/// Panel background opacity.
pub const OPACITY: Limits = Limits {
    min: 0.25,
    max: 1.0,
};
/// The farthest a stored offset reaches from its anchor, in logical pixels.
pub const MAX_OFFSET: i32 = 4000;
/// One keyboard nudge in the editor, and one with Shift held, in logical pixels.
pub const NUDGE: f32 = 1.0;
pub const NUDGE_FAST: f32 = 10.0;
/// One keyboard scale step in the editor.
pub const SCALE_STEP: f32 = 0.05;
/// The smallest edit handle, in logical pixels, so a small panel stays easy to grab.
pub const MIN_HANDLE: [f32; 2] = [48.0, 32.0];

/// Where a panel is anchored: one of nine screen points, or the client's own default placement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    /// The client's own responsive placement; the offset is unused.
    #[default]
    Default,
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    /// Every anchor, as the catalogue's choice options list them.
    pub const ALL: [Self; 10] = [
        Self::Default,
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Center,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::TopLeft => "top_left",
            Self::Top => "top",
            Self::TopRight => "top_right",
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
            Self::BottomLeft => "bottom_left",
            Self::Bottom => "bottom",
            Self::BottomRight => "bottom_right",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|anchor| anchor.id() == id)
    }

    /// The anchor point as a fraction of the screen (and of the panel): `[0, 0]` is the top
    /// left, `[1, 1]` the bottom right. `None` for [`Anchor::Default`].
    #[must_use]
    pub const fn fraction(self) -> Option<[f32; 2]> {
        Some(match self {
            Self::Default => return None,
            Self::TopLeft => [0.0, 0.0],
            Self::Top => [0.5, 0.0],
            Self::TopRight => [1.0, 0.0],
            Self::Left => [0.0, 0.5],
            Self::Center => [0.5, 0.5],
            Self::Right => [1.0, 0.5],
            Self::BottomLeft => [0.0, 1.0],
            Self::Bottom => [0.5, 1.0],
            Self::BottomRight => [1.0, 1.0],
        })
    }

    /// The anchor of a screen third: `column` and `row` are 0, 1 or 2.
    const fn of_third(column: usize, row: usize) -> Self {
        match (column, row) {
            (0, 0) => Self::TopLeft,
            (1, 0) => Self::Top,
            (2, 0) => Self::TopRight,
            (0, 1) => Self::Left,
            (1, 1) => Self::Center,
            (2, 1) => Self::Right,
            (0, _) => Self::BottomLeft,
            (1, _) => Self::Bottom,
            _ => Self::BottomRight,
        }
    }
}

/// One panel's stored placement.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub anchor: Anchor,
    /// Logical pixels from the anchor point; unused under [`Anchor::Default`].
    pub offset: [f32; 2],
    pub scale: f32,
    /// Always `true` for a panel that is not [`HudWidget::optional`].
    pub visible: bool,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            anchor: Anchor::Default,
            offset: [0.0, 0.0],
            scale: 1.0,
            visible: true,
        }
    }
}

/// The whole HUD arrangement: every panel's placement, the interface scale and panel opacity.
/// [`HudLayout::default`] is the shipped HUD.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HudLayout {
    pub ui_scale: f32,
    pub panel_opacity: f32,
    /// One placement per [`HudWidget::ALL`] entry, in that order.
    pub widgets: [Placement; 7],
}

impl Default for HudLayout {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            panel_opacity: 1.0,
            widgets: [Placement::default(); 7],
        }
    }
}

/// A stored setting value, shaped as the `settings` package's (`{"type": …, "value": …}`) so
/// both clients convert it to their session's value directly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum HudValue {
    Bool(bool),
    Integer(i64),
    Number(f64),
    Choice(String),
}

impl HudLayout {
    #[must_use]
    pub fn placement(&self, widget: HudWidget) -> &Placement {
        &self.widgets[widget.index()]
    }

    pub fn placement_mut(&mut self, widget: HudWidget) -> &mut Placement {
        &mut self.widgets[widget.index()]
    }

    /// Whether `widget` shows (contextual panels still need their context).
    #[must_use]
    pub fn shown(&self, widget: HudWidget) -> bool {
        !widget.optional() || self.placement(widget).visible
    }

    /// The scale `widget` is drawn at: its own times the interface scale, within
    /// [`EFFECTIVE_SCALE`].
    #[must_use]
    pub fn effective_scale(&self, widget: HudWidget) -> f32 {
        EFFECTIVE_SCALE.clamp(self.ui_scale * self.placement(widget).scale, 1.0)
    }

    /// Every value inside its limits: what reading settings, an import or an edit produce.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.ui_scale = INTERFACE_SCALE.clamp(self.ui_scale, 1.0);
        self.panel_opacity = OPACITY.clamp(self.panel_opacity, 1.0);
        for widget in HudWidget::ALL {
            let placement = self.placement_mut(widget);
            let limit = MAX_OFFSET as f32;
            placement.offset = placement.offset.map(|value| {
                Limits {
                    min: -limit,
                    max: limit,
                }
                .clamp(value.round(), 0.0)
            });
            placement.scale = PANEL_SCALE.clamp(placement.scale, 1.0);
            placement.visible |= !widget.optional();
        }
        self
    }

    /// The layout the stored settings describe; `lookup` answers a setting id with its effective
    /// value. A missing or mistyped value keeps its default.
    #[must_use]
    pub fn from_settings(lookup: impl Fn(&str) -> Option<HudValue>) -> Self {
        let number = |id: &str, fallback: f32| match lookup(id) {
            Some(HudValue::Number(value)) => value as f32,
            Some(HudValue::Integer(value)) => value as f32,
            _ => fallback,
        };
        let mut layout = Self {
            ui_scale: number(UI_SCALE, 1.0),
            panel_opacity: number(PANEL_OPACITY, 1.0),
            ..Self::default()
        };
        for widget in HudWidget::ALL {
            let placement = layout.placement_mut(widget);
            if let Some(HudValue::Choice(anchor)) = lookup(&widget.setting(Field::Anchor)) {
                placement.anchor = Anchor::from_id(&anchor).unwrap_or_default();
            }
            placement.offset = [
                number(&widget.setting(Field::X), 0.0),
                number(&widget.setting(Field::Y), 0.0),
            ];
            placement.scale = number(&widget.setting(Field::Scale), 1.0);
            if let Some(HudValue::Bool(visible)) = lookup(&widget.setting(Field::Visible)) {
                placement.visible = visible;
            }
        }
        layout.sanitized()
    }

    /// The settings that store this layout: each id with its value, or `None` where the value is
    /// the default, which clients reset rather than store, so a reset HUD keeps no overrides.
    #[must_use]
    pub fn to_settings(&self) -> Vec<(String, Option<HudValue>)> {
        let layout = self.clone().sanitized();
        let number = |value: f32, default: f32| {
            ((value - default).abs() > f32::EPSILON)
                .then(|| HudValue::Number((f64::from(value) * 100.0).round() / 100.0))
        };
        let mut settings = vec![
            (UI_SCALE.to_owned(), number(layout.ui_scale, 1.0)),
            (PANEL_OPACITY.to_owned(), number(layout.panel_opacity, 1.0)),
        ];
        for widget in HudWidget::ALL {
            let placement = layout.placement(widget);
            for field in Field::of(widget) {
                let value = match field {
                    Field::Anchor => (placement.anchor != Anchor::Default)
                        .then(|| HudValue::Choice(placement.anchor.id().to_owned())),
                    Field::X | Field::Y => {
                        let value = placement.offset[usize::from(field == Field::Y)] as i64;
                        (value != 0).then_some(HudValue::Integer(value))
                    }
                    Field::Scale => number(placement.scale, 1.0),
                    Field::Visible => (!placement.visible).then_some(HudValue::Bool(false)),
                };
                settings.push((widget.setting(field), value));
            }
        }
        settings
    }

    /// Every HUD setting id, for a reset that must not touch any other preference.
    #[must_use]
    pub fn setting_ids() -> Vec<String> {
        Self::default()
            .to_settings()
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }
}

/// Where a panel of `size` goes in a `viewport` (both logical pixels): its `anchor` point
/// (fractions, see [`Anchor::fraction`]) at the screen's same point plus `offset`, then clamped so
/// the whole panel stays on screen (a panel larger than the screen keeps its top left corner on
/// screen). Returns the panel's top-left corner.
#[must_use]
pub fn place(anchor: [f32; 2], offset: [f32; 2], size: [f32; 2], viewport: [f32; 2]) -> [f32; 2] {
    let corner = [0, 1].map(|axis| anchor[axis] * (viewport[axis] - size[axis]) + offset[axis]);
    clamp_to_viewport(corner, size, viewport)
}

/// `corner` (a panel's top left) moved the least distance that keeps a panel of `size` inside
/// `viewport`.
#[must_use]
pub fn clamp_to_viewport(corner: [f32; 2], size: [f32; 2], viewport: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|axis| {
        let value = if corner[axis].is_finite() {
            corner[axis]
        } else {
            0.0
        };
        value.min(viewport[axis] - size[axis]).max(0.0)
    })
}

/// The anchor and offset that put a panel of `size`, with its top left at `corner`, where it is:
/// the anchor of the screen third its centre lies in, so the panel keeps to its edge or corner
/// when the window changes size. [`place`] of the result returns `corner` (clamped).
#[must_use]
pub fn anchor_for(corner: [f32; 2], size: [f32; 2], viewport: [f32; 2]) -> (Anchor, [f32; 2]) {
    let corner = clamp_to_viewport(corner, size, viewport);
    let third = [0, 1].map(|axis| {
        let centre = corner[axis] + size[axis] / 2.0;
        let share = if viewport[axis] > 0.0 {
            centre / viewport[axis]
        } else {
            0.0
        };
        if share < 1.0 / 3.0 {
            0
        } else if share < 2.0 / 3.0 {
            1
        } else {
            2
        }
    });
    let anchor = Anchor::of_third(third[0], third[1]);
    let fraction = anchor.fraction().unwrap_or([0.0, 0.0]);
    let offset =
        [0, 1].map(|axis| (corner[axis] - fraction[axis] * (viewport[axis] - size[axis])).round());
    (anchor, offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn the_default_layout_stores_nothing_and_reads_back_from_no_settings() {
        let layout = HudLayout::default();
        assert!(
            layout
                .to_settings()
                .iter()
                .all(|(_, value)| value.is_none())
        );
        assert_eq!(HudLayout::from_settings(|_| None), layout);
        let ids = HudLayout::setting_ids();
        assert_eq!(
            ids.len(),
            2 + 7 * 4 + 4,
            "four fields each, visibility for optional panels"
        );
        assert!(ids.contains(&"hud.minimap.visible".to_owned()));
        assert!(!ids.contains(&"hud.player_frame.visible".to_owned()));
    }

    #[test]
    fn a_layout_round_trips_through_its_settings() {
        let mut layout = HudLayout {
            ui_scale: 1.25,
            panel_opacity: 0.5,
            ..HudLayout::default()
        };
        *layout.placement_mut(HudWidget::Chat) = Placement {
            anchor: Anchor::BottomRight,
            offset: [-24.0, -40.0],
            scale: 1.1,
            visible: false,
        };
        layout.placement_mut(HudWidget::TargetFrame).anchor = Anchor::Top;
        let stored: BTreeMap<_, _> = layout
            .to_settings()
            .into_iter()
            .filter_map(|(id, value)| Some((id, value?)))
            .collect();
        assert_eq!(
            stored.len(),
            2 + 5 + 1,
            "only the changed values are stored"
        );
        assert_eq!(stored.get("hud.chat.visible"), Some(&HudValue::Bool(false)));
        let read = HudLayout::from_settings(|id| stored.get(id).cloned());
        assert_eq!(read, layout);
        assert!(!read.shown(HudWidget::Chat));
        assert!((read.effective_scale(HudWidget::Chat) - 1.375).abs() < 1e-5);
    }

    #[test]
    fn out_of_range_values_are_clamped_and_required_panels_stay_visible() {
        let stored = BTreeMap::from([
            ("hud.ui_scale".to_owned(), HudValue::Number(9.0)),
            ("hud.panel_opacity".to_owned(), HudValue::Number(0.0)),
            ("hud.minimap.scale".to_owned(), HudValue::Number(f64::NAN)),
            ("hud.chat.x".to_owned(), HudValue::Integer(90_000)),
            (
                "hud.party.anchor".to_owned(),
                HudValue::Choice("nowhere".into()),
            ),
        ]);
        let mut layout = HudLayout::from_settings(|id| stored.get(id).cloned());
        assert_eq!(layout.ui_scale, INTERFACE_SCALE.max);
        assert_eq!(layout.panel_opacity, OPACITY.min);
        assert_eq!(layout.placement(HudWidget::Minimap).scale, 1.0);
        assert_eq!(
            layout.placement(HudWidget::Chat).offset[0],
            MAX_OFFSET as f32
        );
        assert_eq!(layout.placement(HudWidget::Party).anchor, Anchor::Default);
        layout.placement_mut(HudWidget::ActionBar).visible = false;
        layout.placement_mut(HudWidget::ActionBar).scale = 1.5;
        let layout = layout.sanitized();
        assert!(layout.shown(HudWidget::ActionBar));
        assert_eq!(
            layout.effective_scale(HudWidget::ActionBar),
            EFFECTIVE_SCALE.max
        );
    }

    #[test]
    fn placement_follows_its_anchor_and_stays_on_screen() {
        let size = [200.0, 100.0];
        let screen = [1280.0, 720.0];
        // Like `egui::Area::anchor(RIGHT_TOP, (-12, 12))`.
        let at = |anchor: Anchor, offset| place(anchor.fraction().unwrap(), offset, size, screen);
        assert_eq!(at(Anchor::TopRight, [-12.0, 12.0]), [1068.0, 12.0]);
        assert_eq!(at(Anchor::Bottom, [0.0, -12.0]), [540.0, 608.0]);
        assert_eq!(at(Anchor::Center, [0.0, 0.0]), [540.0, 310.0]);
        // An offset past the edge, or a window that shrank, clamps the panel inside.
        assert_eq!(at(Anchor::TopLeft, [5000.0, -40.0]), [1080.0, 0.0]);
        let small = [640.0, 360.0];
        let corner = place([0.0, 0.0], [900.0, 500.0], size, small);
        assert_eq!(corner, [440.0, 260.0]);
        // A panel larger than the window keeps its top left on screen.
        assert_eq!(
            place([1.0, 1.0], [0.0, 0.0], [800.0, 400.0], small),
            [0.0, 0.0]
        );
    }

    #[test]
    fn a_dragged_corner_anchors_to_its_screen_third_and_places_back_where_it_was() {
        let size = [200.0, 100.0];
        let screen = [1280.0, 720.0];
        for (corner, anchor) in [
            ([20.0, 20.0], Anchor::TopLeft),
            ([540.0, 600.0], Anchor::Bottom),
            ([1060.0, 300.0], Anchor::Right),
            ([500.0, 300.0], Anchor::Center),
        ] {
            let (found, offset) = anchor_for(corner, size, screen);
            assert_eq!(found, anchor, "{corner:?}");
            assert_eq!(
                place(found.fraction().unwrap(), offset, size, screen),
                corner
            );
        }
        // A bottom-right panel keeps its margin when the window grows.
        let (anchor, offset) = anchor_for([1060.0, 600.0], size, screen);
        assert_eq!((anchor, offset), (Anchor::BottomRight, [-20.0, -20.0]));
        assert_eq!(
            place(anchor.fraction().unwrap(), offset, size, [1920.0, 1080.0]),
            [1700.0, 960.0]
        );
        // A drag past the edge is clamped first.
        assert_eq!(
            anchor_for([-50.0, -50.0], size, screen),
            (Anchor::TopLeft, [0.0, 0.0])
        );
    }

    #[test]
    fn widget_and_anchor_ids_are_stable() {
        for widget in HudWidget::ALL {
            assert_eq!(HudWidget::from_id(widget.id()), Some(widget));
            assert_eq!(
                serde_json::to_value(widget).unwrap(),
                serde_json::Value::String(widget.id().to_owned())
            );
        }
        for anchor in Anchor::ALL {
            assert_eq!(Anchor::from_id(anchor.id()), Some(anchor));
        }
        assert_eq!(
            serde_json::to_value(HudValue::Number(1.5)).unwrap(),
            serde_json::json!({"type": "number", "value": 1.5})
        );
    }
}
