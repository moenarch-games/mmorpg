#![forbid(unsafe_code)]
//! One bot brain for the fresh fighting rules (#1906, Atlas 5.2.i1906).
//!
//! A [`Bot`] plays one player's fighter the way a person does: before each tick it reads what
//! the zone shows that player (`sight.rs`) and answers with the commands a player's client can
//! send, a movement command with where it looks, fight inputs with an aim, a roll. The zone
//! validates and resolves them like anyone's; the bot holds no fighter state and changes
//! nothing itself. Its [`Skill`] says how late it sees, how its hand wanders, how many blows
//! it escapes and how often it decides right, and its dice are seeded, so a fight replays.
//!
//! It owns no rules. The fight lab and class balance runner (`mmorpg-scenarios`) and the browser's
//! combat sandbox (`mmorpg-local-host`) drive their bots with this one brain; no rule owner and
//! no network host links it.

mod brain;
mod sight;
mod skill;

pub use brain::Bot;
pub use skill::Skill;
