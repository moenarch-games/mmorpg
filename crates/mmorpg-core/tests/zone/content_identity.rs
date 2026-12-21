//! The content revision covers private homes and seats on their own (#1002), and content
//! construction hashes the terrain once (#1008).

use mmorpg_core::{PlayerCombatPolicy, Seat, SeatId, ZoneContent, ZoneDefinition};
use mmorpg_greyhaven::greyhaven_vale;

#[test]
fn private_homes_change_the_revision() {
    let content = (*greyhaven_vale::content()).clone();
    let homes = content.private_homes().to_vec();
    assert!(!homes.is_empty(), "Greyhaven authors a private home");
    let revision = content.revision();

    let same = content.clone().with_private_homes(homes.clone()).unwrap();
    assert_eq!(
        same.revision(),
        revision,
        "identical content, identical identity"
    );

    let removed = content.clone().with_private_homes(Vec::new()).unwrap();
    assert_ne!(removed.revision(), revision, "removing the homes");

    let mut changed = homes;
    changed[0].woken_line.push('!');
    let changed = content.with_private_homes(changed).unwrap();
    assert_ne!(changed.revision(), revision, "changing a home");
}

#[test]
fn seats_change_the_revision_without_routines() {
    let seat = |facing| Seat {
        id: SeatId::new(1),
        stand: [100, 200],
        root: [100, 220],
        facing,
    };
    let bare = ZoneContent::from_definition(ZoneDefinition::default());
    let seated = bare.clone().with_seats(vec![seat(0)]).unwrap();
    let turned = bare.clone().with_seats(vec![seat(90)]).unwrap();
    assert!(bare.routines().is_empty());
    assert_ne!(seated.revision(), bare.revision(), "adding a seat");
    assert_ne!(turned.revision(), seated.revision(), "changing a seat");
    assert_eq!(
        bare.clone().with_seats(vec![seat(0)]).unwrap().revision(),
        seated.revision()
    );
}

/// Construction hashes the terrain once, a rebuild yields the same identity, and a `with_*`
/// after construction still refreshes the revision without rehashing the terrain. Moved from
/// `zone_content.rs`'s unit tests (#1633).
#[test]
fn identity_is_unchanged_and_the_terrain_is_hashed_once() {
    mmorpg_greyhaven::install();
    let hashes = ZoneContent::simulation_hashes_on_this_thread;
    let definition = greyhaven_vale::greyhaven_vale_definition();
    let before = hashes();
    let greyhaven = greyhaven_vale::content_with_definition(definition.clone()).unwrap();
    assert_eq!(
        hashes() - before,
        1,
        "one full hash per Greyhaven construction"
    );

    let physical = ZoneContent::from_definition(definition.clone());
    let before = hashes();
    let reseeded = physical.clone().with_rng_seed(7);
    let mutated = reseeded
        .clone()
        .with_player_combat(PlayerCombatPolicy::Safe);
    assert_eq!(hashes(), before, "with_* reuses the construction hash");
    assert_ne!(reseeded.revision(), physical.revision());

    assert_eq!(mutated.rng_seed(), 7);

    // The revision follows the content (ADR 0006), so it is not pinned here; rebuilding
    // the same content yields the same identity. The pre-#1008 values were compared
    // when this landed; `the_content_identity_is_pinned` keeps pinning the seed.
    let rebuilt = greyhaven_vale::content_with_definition(definition).unwrap();
    assert_eq!(rebuilt.revision(), greyhaven.revision());
    assert_eq!(rebuilt.rng_seed(), greyhaven.rng_seed());
}
