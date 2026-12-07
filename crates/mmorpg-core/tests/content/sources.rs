//! The tuning sources (#1591): `check` names every misshapen file and runs the loaders'
//! validation over an edited set, and `plan` keeps the changed tuning files. Moved from
//! `content/sources.rs`'s unit tests (#1633); the schema stale-check stays there, as the
//! schemas come from the loaders' test-only `JsonSchema` derives.
use std::collections::BTreeMap;

use mmorpg_core::content_sources::{Sources, check, files, plan};

#[test]
fn the_compiled_files_check_clean() {
    assert_eq!(check(Sources::COMPILED), Vec::<String>::new());
}

#[test]
fn a_check_names_every_misshapen_file_with_its_path() {
    let mut edited = BTreeMap::new();
    let maren = files()
        .into_iter()
        .find(|file| file.path == "greyhaven/vendors/trader-maren.json")
        .unwrap();
    edited.insert(
        maren.path.clone(),
        maren.compiled.replacen("\"npc\"", "\"npcc\"", 1),
    );
    edited.insert(
        "greyhaven/waystones.json".to_owned(),
        "{\"version\": \"one\"}".to_owned(),
    );
    let errors = check(Sources::overriding(&edited));
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert!(errors[0].starts_with("greyhaven/vendors/trader-maren.json: at npcc"));
    assert!(errors[1].starts_with("greyhaven/waystones.json: at version"));
}

#[test]
fn a_check_runs_the_loaders_validation_over_the_edited_set() {
    let mut edited = BTreeMap::new();
    let wolf = files()
        .into_iter()
        .find(|file| file.path == "greyhaven/loot/wolf.json")
        .unwrap();
    // A table for a creature the creature files do not hold.
    edited.insert(
        wolf.path.clone(),
        wolf.compiled
            .replacen("\"creature\": \"", "\"creature\": \"Not ", 1),
    );
    let errors = check(Sources::overriding(&edited));
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(errors[0].contains("unknown creature"), "{errors:#?}");
}

#[test]
fn an_ability_edit_is_planned_and_checked() {
    let warden = files()
        .into_iter()
        .find(|file| file.path == "abilities/warden.json")
        .unwrap();
    let mut edited = BTreeMap::new();
    edited.insert(
        warden.path.clone(),
        warden
            .compiled
            .replacen("\"cooldown_ms\": 12000", "\"cooldown_ms\": 9000", 1),
    );
    let plan = plan(edited);
    assert_eq!(
        plan.changed.keys().collect::<Vec<_>>(),
        ["abilities/warden.json"]
    );
    assert_eq!(
        check(Sources::overriding(&plan.changed)),
        Vec::<String>::new()
    );
    let catalog = mmorpg_core::ability::load_catalog(Sources::overriding(&plan.changed)).unwrap();
    let bash = catalog.by_key("shield-bash").unwrap();
    assert_eq!(bash.cooldown, 540);

    // A cast and a channel at once: the loader's own validation, named by path.
    let mut edited = BTreeMap::new();
    edited.insert(
        warden.path.clone(),
        warden.compiled.replacen(
            "\"cooldown_ms\": 12000",
            "\"cast_ms\": 50, \"channel_ms\": 50",
            1,
        ),
    );
    let errors = check(Sources::overriding(&edited));
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(
        errors[0].starts_with("abilities/warden.json: "),
        "{errors:#?}"
    );
}

#[test]
fn a_quest_edit_is_planned_and_checked_by_name() {
    let chain = files()
        .into_iter()
        .find(|file| file.path == "greyhaven/quests/hildas-cart.json")
        .unwrap();
    let mut edited = BTreeMap::new();
    edited.insert(
        chain.path.clone(),
        chain.compiled.replacen(
            "\"rewards\": {\"experience\": 200, \"copper\": 10}",
            "\"rewards\": {\"experience\": 220, \"copper\": 10}",
            1,
        ),
    );
    let plan = plan(edited);
    assert_eq!(
        plan.changed.keys().collect::<Vec<_>>(),
        ["greyhaven/quests/hildas-cart.json"]
    );
    assert_eq!(
        check(Sources::overriding(&plan.changed)),
        Vec::<String>::new()
    );

    // A giver no NPC is named: the loader's own validation, named by path and quest.
    let mut edited = BTreeMap::new();
    edited.insert(
        chain.path.clone(),
        chain.compiled.replacen(
            "\"giver\": \"Tanner Hilda Brook\"",
            "\"giver\": \"Tanner Hilda Broke\"",
            1,
        ),
    );
    let errors = check(Sources::overriding(&edited));
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(
        errors[0].starts_with("quests/hildas-cart.json: \"Cut Sacks, Red Rags\": "),
        "{errors:#?}"
    );
}

#[test]
fn a_plan_keeps_changed_tuning_files_and_names_the_rest() {
    let mut edited = BTreeMap::new();
    let region = files()
        .into_iter()
        .find(|file| file.path == "greyhaven/region.json")
        .unwrap();
    edited.insert(region.path.clone(), region.compiled.to_owned());
    edited.insert("greyhaven/design.json".to_owned(), "{}".to_owned());
    edited.insert(
        "greyhaven/waystones.json".to_owned(),
        "{\"version\": 2}".to_owned(),
    );
    let plan = plan(edited);
    assert_eq!(
        plan.changed.keys().collect::<Vec<_>>(),
        ["greyhaven/waystones.json"]
    );
    assert_eq!(plan.ignored, ["greyhaven/design.json"]);
}
