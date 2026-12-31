//! mmorpg-core integration tests: Greyhaven's regions, creatures, encounters and the long journeys.
//!
//! One test binary per theme instead of one per file (#1087): each former
//! `tests/<name>.rs` is the module `<name>`, so its tests are `<name>::<test>`.

#[path = "../support/mod.rs"]
mod support;

mod apprenticeship;
mod barrowdown;
mod bog_toad;
mod carry_delivery;
mod cave_bat;
mod core_vale_actions;
mod creature_fight;
mod creature_streams;
mod discovery_caches;
mod downs;
mod environment_credit;
mod evidence_quests;
mod farmland;
mod fenford;
mod fenford_crossings;
mod flock;
mod forest_lynx;
mod garrick;
mod greyhaven_vale;
mod greyhaven_vale_units;
mod hamlet_stories;
mod highland_bandits;
mod highland_ram;
mod highlands;
mod hunt_outing;
mod incident_receipts;
mod item_catalog;
mod loot_content;
mod marsh;
mod marsh_adder;
mod marsh_creatures;
mod merchant_cart;
mod millbrook_badger;
mod millbrook_defence;
mod missing_family;
mod night_raid;
mod quest_chain;
mod quest_player;
mod quest_transitions;
mod quest_world;
mod raid_aftermath;
mod raid_forewarning;
mod rare_enemies;
mod redbrand_cavern;
mod redbrand_depths;
mod redbrand_depths_thorn;
mod redbrand_patrol;
mod redbrand_story;
mod region_quests;
mod reward_capacity;
mod river_crayfish;
mod road_walk;
mod ruleset;
mod shrine_ledger;
mod sources;
mod southwood_stag;
mod starter_acceptance;
mod sunken_shrine;
mod westmere;
mod wildlife_dens;
mod wolfrun_cliff;
