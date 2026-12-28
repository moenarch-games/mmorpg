//! The client rules both clients share (#543): what the action bar, cast bar,
//! chat and quest windows show for a received projection, how a typed chat
//! line becomes a command, and which movement commands the current input
//! needs, when a held power shot fires, who owns the mouse, and the front end
//! (selection modes, game menu, class cards), theme and logo both clients draw, and how
//! both draw the world: snapshot interpolation, the orbit camera and impact cues (#1058),
//! the floating combat text a projection raises (#1234), what Interact does (#1252) and the
//! local character-name policy (#1245), and the words for refusals, events, unit names and
//! the HUD status (#1278), and the minimap, tab targeting, item, aura, cooldown, depths loot,
//! waystone and quest-brief panel rules (#1280), and the unit frames' target heading, guard,
//! experience, action-slot lesson and party row words (#1231), and drawn height smoothed over
//! steps and kerbs (#1640), the HUD layout preference definition (#1650), and which units carry
//! an overhead nameplate and where a crowd's plates go (#1651).
//!
//! Everything here is a plain function or struct over `mmorpg-core` types and
//! local input, with no I/O and no rendering. The native client calls it
//! directly; the browser calls it through thin `mmorpg-wasm` exports and only
//! renders the result. Nothing here decides an outcome: the zone validates
//! every command.
#![forbid(unsafe_code)]

pub mod ability_start;
pub mod account;
pub mod blow_clock;
pub mod camera;
pub mod character_name;
pub mod chat;
pub mod combat_text;
pub mod creator;
pub mod exploration;
pub mod feel_panel;
pub mod frames;
pub mod front_end;
pub mod hud;
pub mod hud_layout;
pub mod impact;
pub mod interaction;
pub mod interpolation;
pub mod items;
pub mod journal;
pub mod logo;
pub mod manual_aim;
pub mod minimap;
pub mod mouse_owner;
pub mod nameplates;
pub mod outbox;
pub mod panels;
pub mod party;
pub mod pie_menu;
pub mod power_draw;
pub mod prediction;
pub mod quest;
pub mod quest_pins;
pub mod solo_combat;
pub mod step_smoothing;
pub mod targeting;
pub mod texts;
pub mod theme;
pub mod training;
pub mod world_map;

#[cfg(test)]
pub(crate) mod test_support {
    use mmorpg_core::{EntityFlags, EntityKind, EntitySnapshot, ZoneId, ZoneSnapshot};

    /// An empty projection for `viewer` at `tick`.
    pub fn snapshot(viewer: u32, tick: u64) -> ZoneSnapshot {
        ZoneSnapshot {
            content_revision: 3,
            viewer_id: viewer,
            zone_id: ZoneId::new(1),
            tick,
            ..ZoneSnapshot::default()
        }
    }

    pub fn unit(kind: EntityKind, id: u32, position: [i32; 3]) -> EntitySnapshot {
        EntitySnapshot {
            kind,
            id,
            appearance: 0,
            position,
            velocity: [0; 3],
            facing: 0,
            level: 1,
            health_percent: 100,
            flags: EntityFlags::default(),
        }
    }

    /// A projection of viewer 7 alone at `at`.
    pub fn viewer_at(at: [i32; 3]) -> ZoneSnapshot {
        let mut snapshot = snapshot(7, 1);
        snapshot.entities = vec![unit(EntityKind::Player, 7, at)];
        snapshot
    }
}
