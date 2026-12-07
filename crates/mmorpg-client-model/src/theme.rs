//! The interface theme both clients draw with (`content/ui/theme.json`):
//! colours, corner radii, spacing, text sizes and motion timings. The browser
//! turns the file into CSS custom properties at build time; the native client
//! turns this parse into egui visuals. One file decides the look of both,
//! including the in-game HUD palette (`game`: combat text, resource and cast
//! bars, chat channels and dispositions, #1590).
use crate::{chat::LineKind, combat_text::CombatTextKind};
use mmorpg_core::{EntityKind, ResourceKind};
use serde::Deserialize;
use std::sync::OnceLock;

/// The shared theme file.
pub const THEME_JSON: &str = include_str!("../../../content/ui/theme.json");
const SCHEMA_VERSION: u64 = 1;

/// An sRGB colour with straight alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub [u8; 4]);

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| {
            serde::de::Error::custom(format!("`{text}` is not #rrggbb or #rrggbbaa"))
        })
    }
}

impl Rgba {
    fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#')?;
        if !matches!(hex.len(), 6 | 8) || !hex.is_ascii() {
            return None;
        }
        let byte = |index: usize| u8::from_str_radix(hex.get(index..index + 2)?, 16).ok();
        let alpha = if hex.len() == 8 { byte(6)? } else { 255 };
        Some(Self([byte(0)?, byte(2)?, byte(4)?, alpha]))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colors {
    /// The screen behind every panel.
    pub ink: Rgba,
    pub panel: Rgba,
    /// A control or card on a panel.
    pub panel_raised: Rgba,
    pub border: Rgba,
    /// The border of the selected or primary element.
    pub border_strong: Rgba,
    pub gold: Rgba,
    pub gold_bright: Rgba,
    /// Text on gold.
    pub gold_ink: Rgba,
    pub text: Rgba,
    pub text_heading: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub accent_fill: Rgba,
    pub danger: Rgba,
    pub focus: Rgba,
}

impl Colors {
    /// The colour the theme file names `name` (as the logo refers to them).
    #[must_use]
    pub fn named(&self, name: &str) -> Option<Rgba> {
        Some(match name {
            "ink" => self.ink,
            "panel" => self.panel,
            "panel_raised" => self.panel_raised,
            "border" => self.border,
            "border_strong" => self.border_strong,
            "gold" => self.gold,
            "gold_bright" => self.gold_bright,
            "gold_ink" => self.gold_ink,
            "text" => self.text,
            "text_heading" => self.text_heading,
            "text_muted" => self.text_muted,
            "accent" => self.accent,
            "accent_fill" => self.accent_fill,
            "danger" => self.danger,
            "focus" => self.focus,
            _ => return None,
        })
    }
}

/// Corner radii in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Radius {
    pub panel: f32,
    pub control: f32,
}

/// Spacing steps in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Space {
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    pub xl: f32,
}

/// Text sizes in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextSizes {
    pub display: f32,
    pub heading: f32,
    pub body: f32,
    pub small: f32,
}

/// Transition lengths in milliseconds; reduced motion skips them.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    pub fast: u32,
    pub normal: u32,
}

/// Floating combat text by [`CombatTextKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatTextColors {
    pub damage: Rgba,
    pub critical: Rgba,
    pub periodic: Rgba,
    pub taken: Rgba,
    pub heal: Rgba,
    pub absorb: Rgba,
    pub interrupt: Rgba,
    pub miss: Rgba,
    pub block: Rgba,
    pub guard_break: Rgba,
    pub cleave: Rgba,
    pub flank: Rgba,
    pub mastery: Rgba,
}

/// Class resource bar fills by [`ResourceKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceColors {
    pub rage: Rgba,
    pub focus: Rgba,
    pub mana: Rgba,
    pub faith: Rgba,
}

/// Cast bar fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CastBarColors {
    pub cast: Rgba,
    pub channel: Rgba,
    /// The browser's interrupt flash on the player cast bar.
    pub interrupted: Rgba,
}

/// Chat and log lines by [`LineKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatColors {
    pub say: Rgba,
    pub yell: Rgba,
    pub emote: Rgba,
    pub system: Rgba,
    pub combat: Rgba,
    pub quest: Rgba,
    pub refusal: Rgba,
}

/// Nameplate and target-name colours by disposition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispositionColors {
    pub hostile: Rgba,
    pub npc: Rgba,
    pub player: Rgba,
    /// Anything else: creatures that are not hostile.
    pub neutral: Rgba,
}

/// The overhead nameplates' and unit frames' bar and accent colours (#1651).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameplateColors {
    /// Behind a health bar's fill.
    pub backing: Rgba,
    /// A bar's one-pixel edge.
    pub edge: Rgba,
    /// The selected unit's bar edge.
    pub edge_selected: Rgba,
    pub health_friendly: Rgba,
    pub health_hostile: Rgba,
    pub health_neutral: Rgba,
    /// Health just lost, shrinking behind the current fill (never under reduced motion).
    pub trail: Rgba,
    pub level: Rgba,
    /// A name another player has claimed.
    pub tapped: Rgba,
    /// The dark outline that keeps names legible over bright and dark scenes.
    pub shadow: Rgba,
    /// A quest NPC's `!`/`?` while a quest is available or complete.
    pub quest: Rgba,
    pub quest_in_progress: Rgba,
}

/// The in-game HUD palette both clients draw (#1590; the native client's colours won).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameColors {
    pub combat_text: CombatTextColors,
    pub resource: ResourceColors,
    pub cast_bar: CastBarColors,
    pub chat: ChatColors,
    pub disposition: DispositionColors,
    pub nameplate: NameplateColors,
}

impl GameColors {
    #[must_use]
    pub const fn combat_text(&self, kind: CombatTextKind) -> Rgba {
        let c = &self.combat_text;
        match kind {
            CombatTextKind::Damage => c.damage,
            CombatTextKind::Critical => c.critical,
            CombatTextKind::Periodic => c.periodic,
            CombatTextKind::Taken => c.taken,
            CombatTextKind::Heal => c.heal,
            CombatTextKind::Absorb => c.absorb,
            CombatTextKind::Interrupt => c.interrupt,
            CombatTextKind::Miss => c.miss,
            CombatTextKind::Block => c.block,
            CombatTextKind::GuardBreak => c.guard_break,
            CombatTextKind::Cleave => c.cleave,
            CombatTextKind::Flank => c.flank,
            CombatTextKind::Mastery => c.mastery,
        }
    }

    #[must_use]
    pub const fn resource(&self, kind: ResourceKind) -> Rgba {
        let r = &self.resource;
        match kind {
            ResourceKind::Rage => r.rage,
            ResourceKind::Focus => r.focus,
            ResourceKind::Mana => r.mana,
            ResourceKind::Faith => r.faith,
        }
    }

    #[must_use]
    pub const fn cast(&self, channel: bool) -> Rgba {
        if channel {
            self.cast_bar.channel
        } else {
            self.cast_bar.cast
        }
    }

    #[must_use]
    pub const fn chat(&self, kind: LineKind) -> Rgba {
        let c = &self.chat;
        match kind {
            LineKind::Say => c.say,
            LineKind::Yell => c.yell,
            LineKind::Emote => c.emote,
            LineKind::System => c.system,
            LineKind::Combat => c.combat,
            LineKind::Quest => c.quest,
            LineKind::Refusal => c.refusal,
        }
    }

    /// A unit's name colour: hostile, a non-player character, another player or anything else.
    #[must_use]
    pub fn disposition(&self, kind: EntityKind, hostile: bool) -> Rgba {
        let d = &self.disposition;
        if hostile {
            d.hostile
        } else if kind == EntityKind::Npc {
            d.npc
        } else if kind == EntityKind::Player {
            d.player
        } else {
            d.neutral
        }
    }
}

/// The overhead nameplate's measures in logical pixels at scale 1 (#1651): the slim health bar,
/// the name and level text, the gap between name and bar and the quest marker's size.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameplateSizes {
    pub bar_width: f32,
    pub bar_width_selected: f32,
    pub bar_height: f32,
    pub bar_height_selected: f32,
    pub name: f32,
    pub name_selected: f32,
    pub level: f32,
    pub gap: f32,
    pub marker: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    schema_version: u64,
    pub color: Colors,
    pub game: GameColors,
    pub nameplate: NameplateSizes,
    pub radius: Radius,
    pub space: Space,
    pub text: TextSizes,
    pub motion_ms: Motion,
}

impl Theme {
    /// Parses a theme file of the supported schema.
    ///
    /// # Errors
    /// The file is not a theme of this schema.
    pub fn parse(json: &str) -> Result<Self, String> {
        let theme: Self = serde_json::from_str(json).map_err(|error| error.to_string())?;
        if theme.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "theme schema {} is not {SCHEMA_VERSION}",
                theme.schema_version
            ));
        }
        Ok(theme)
    }

    /// The shared theme.
    #[must_use]
    pub fn shared() -> Self {
        Self::parse(THEME_JSON).expect("content/ui/theme.json is a valid theme")
    }
}

/// The shared theme, parsed once per process.
#[must_use]
pub fn shared() -> &'static Theme {
    static THEME: OnceLock<Theme> = OnceLock::new();
    THEME.get_or_init(Theme::shared)
}

impl Rgba {
    /// The colour as `0.0..=1.0` channels without alpha.
    #[must_use]
    pub fn unit_rgb(self) -> [f32; 3] {
        let [r, g, b, _] = self.0;
        [r, g, b].map(|channel| f32::from(channel) / 255.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_theme_parses() {
        let theme = Theme::shared();
        assert_eq!(theme.color.gold, Rgba([0xc6, 0xa8, 0x5f, 0xff]));
        assert_eq!(theme.color.panel.0[3], 0xdc);
        assert!(theme.text.display > theme.text.heading);
    }

    /// The native client's HUD palette won (#1590): spot checks of each section.
    #[test]
    fn the_game_palette_is_the_native_clients() {
        let game = shared().game;
        assert_eq!(
            game.combat_text(CombatTextKind::Critical),
            Rgba([255, 214, 64, 255])
        );
        assert_eq!(game.resource(ResourceKind::Rage), Rgba([200, 40, 30, 255]));
        assert_eq!(game.cast(true), Rgba([70, 180, 240, 255]));
        assert_eq!(game.chat(LineKind::Yell), Rgba([255, 90, 80, 255]));
        assert_eq!(
            game.disposition(EntityKind::Player, false),
            Rgba([140, 190, 255, 255])
        );
        assert_eq!(
            game.disposition(EntityKind::Player, true),
            game.disposition(EntityKind::Creature, true)
        );
    }

    #[test]
    fn malformed_colours_and_schemas_fail_closed() {
        assert_eq!(Rgba::parse("#abc"), None);
        assert_eq!(Rgba::parse("c6a85f"), None);
        assert_eq!(Rgba::parse("#gg0000"), None);
        let newer = THEME_JSON.replace("\"schema_version\": 1", "\"schema_version\": 2");
        assert!(Theme::parse(&newer).is_err());
    }
}
