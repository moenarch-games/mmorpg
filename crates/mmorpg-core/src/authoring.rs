//! Authoring helpers a game's content crate builds its content with (#1633): the parts of core's
//! content loading and validation that are not gameplay API, gathered so a game outside core
//! (Greyhaven's `mmorpg-greyhaven`) can author zones as core's own modules did.

pub use crate::areas::crosses;
pub use crate::content::entries::Entries;
pub use crate::content::fight::{
    authored_rules as authored_fight_rules, experiment as fight_experiment,
    rule_files as fight_rule_files,
};
pub use crate::equipment::stamina_bound;
pub use crate::inventory::STARTER_GRANT;
pub use crate::routine::walk_ticks;
