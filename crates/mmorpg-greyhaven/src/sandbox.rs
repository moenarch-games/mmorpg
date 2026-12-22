//! Greyhaven's combat sandbox (#1783, Atlas 5.6.i1783): the floor, walls and controls of
//! [`mmorpg_core::sandbox`] with Greyhaven's creatures, abilities, shields, feel and fight kits.
//! Everything of core's sandbox is re-exported here, so consumers name one module.
//!
//! The fight is data ([`Opponent`]s and the world seed), so the same setup and seed always
//! build the same fight.

use std::sync::{Arc, LazyLock};

pub use mmorpg_core::sandbox::*;
use mmorpg_core::{CreatureTemplateId, ZoneContent, ZoneError};

/// Greyhaven's creature templates, each spawnable from its own minimum level up to the highest
/// player level (#1783, [`spawnable`]).
fn templates() -> Vec<mmorpg_core::CreatureTemplate> {
    spawnable(crate::greyhaven_vale::units::creature_templates())
}

/// One way to arm a sandbox fighter under the fresh rules (#1908): the items its two hands
/// hold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FightKitItems {
    /// What the kit is called: "Sword and shield", "Mace".
    pub name: &'static str,
    /// The fight weapon the main-hand item names, and whether a shield is carried beside it.
    pub weapon: mmorpg_core::FightWeapon,
    pub shield: bool,
    pub main_hand: mmorpg_core::ItemId,
    /// The shield item, for a kit that carries one.
    pub off_hand: Option<mmorpg_core::ItemId>,
}

/// The kits the sandbox offers as shortcuts and the fight lab measures, in the approved demo's
/// order: a name, the fight weapon, and whether a shield goes with it.
const FIGHT_KITS: [(&str, &str, bool); 10] = [
    ("Sword and shield", "sword", true),
    ("Bow", "bow", false),
    ("Staff", "staff", false),
    ("Wand", "wand", false),
    ("Daggers", "daggers", false),
    ("Greatsword", "greatsword", false),
    ("Axes", "axes", false),
    ("Sword", "sword", false),
    ("Dagger", "dagger", false),
    ("Mace", "mace", false),
];

/// The sandbox's fight kits (#1908): every fight weapon as items a fighter equips, the sword
/// with a shield and without. Each kit holds the plainest catalog item that names its fight
/// weapon (the least valuable, the lowest ID among equals: the starters where they exist) and,
/// with a shield, the plainest shield. A weapon no item names yet has no kit.
#[must_use]
pub fn fight_kits() -> Vec<FightKitItems> {
    let plainest = |fits: &dyn Fn(&mmorpg_core::ItemTemplate) -> bool| {
        mmorpg_core::item_catalog()
            .iter()
            .filter(|item| fits(item))
            .min_by_key(|item| {
                let copper = crate::item_value(item.id).map_or(u32::MAX, |value| value.copper);
                (copper, item.id)
            })
            .map(|item| item.id)
    };
    let shield_item = plainest(&|item| item.shield);
    FIGHT_KITS
        .iter()
        .filter_map(|&(name, weapon, shield)| {
            let weapon = mmorpg_core::FightWeapon::named(weapon)?;
            let main_hand = plainest(&|item| item.fight == Some(weapon))?;
            let off_hand = if shield { Some(shield_item?) } else { None };
            Some(FightKitItems {
                name,
                weapon,
                shield,
                main_hand,
                off_hand,
            })
        })
        .collect()
}

/// The creatures a sandbox fight may spawn (Greyhaven's, #1783), as `(id, name, levels)`.
#[must_use]
pub fn opponent_templates() -> Vec<(CreatureTemplateId, String, [u8; 2])> {
    templates()
        .into_iter()
        .map(|template| {
            (
                template.id,
                template.name,
                [template.min_level, template.max_level],
            )
        })
        .collect()
}

/// The sandbox's content with `opponents`: validated like any zone's, so an opponent standing
/// in a wall or another body is refused.
///
/// # Errors
/// An unknown template, too many creatures or a placement the content refuses.
pub fn content(opponents: &[Opponent]) -> Result<Arc<ZoneContent>, ZoneError> {
    content_with(opponents, false)
}

/// [`content`], played by the fresh fighting rules when `fresh` (#1896, Atlas 5.2.i1896): the
/// same floor, creatures and feel, with [`mmorpg_core::fight_rules`] bound, so its fighters answer
/// [`mmorpg_core::ZoneCommand::Fight`], a blow that connects always lands, and the class bar is
/// built by hits. A fight names which rules it plays by, so its replay builds the same content.
///
/// # Errors
/// As [`content`].
pub fn content_with(opponents: &[Opponent], fresh: bool) -> Result<Arc<ZoneContent>, ZoneError> {
    content_with_clips(opponents, fresh, false)
}

/// An opt-in fight using the original sword combo and wolf clips. The host still owns all movement and hits.
pub fn content_with_clips(
    opponents: &[Opponent],
    fresh: bool,
    authored: bool,
) -> Result<Arc<ZoneContent>, ZoneError> {
    crate::greyhaven_vale::install();
    assemble(floor(templates(), opponents, false)?, fresh, authored)
}

/// `floor` with Greyhaven's abilities, shields, feel and, when `fresh`, fighting rules.
fn assemble(
    floor: ZoneContent,
    fresh: bool,
    authored: bool,
) -> Result<Arc<ZoneContent>, ZoneError> {
    let content = floor
        .with_rng_seed(crate::greyhaven_vale::RNG_SEED)
        // The same strikes, creature abilities and shields as Greyhaven's (#1783).
        .with_timed_combat(mmorpg_core::TimedCombat::ARENA)?
        .with_creature_abilities(crate::greyhaven_vale::units::creature_abilities())?
        .with_shielded(crate::greyhaven_vale::units::greyhaven_shielded())?
        // Greyhaven's movement feel, so a roll passes through a charge as it does there (#1770).
        .with_movement_feel(mmorpg_core::movement_feel().walk)
        // Greyhaven's queue window, aim magnetism and reach tolerance (#1840), so the sandbox is
        // the shipped combat feel; a feel panel still retunes it live (#1834).
        .with_combat_rules(mmorpg_core::combat_feel().rules)?
        // Greyhaven travellers keep their quest logs here; the quests wait.
        .with_carried_quests(crate::greyhaven_vale::quests::quests());
    let content = if fresh {
        // The demo's enemies fight on their skeletons (#1916).
        content
            .with_fight_rules(if authored {
                mmorpg_core::authoring::authored_fight_rules()
            } else {
                mmorpg_core::fight_rules()
            })
            .with_foes(crate::greyhaven_vale::units::foes())?
    } else {
        content
    };
    Ok(Arc::new(content))
}

static EMPTY: LazyLock<Arc<ZoneContent>> =
    LazyLock::new(|| content(&[]).expect("the empty combat sandbox is valid"));

/// The foes that stand in the sandbox a zone host runs, one of each kind that fights on a skeleton
/// (`content/fight/foes.json`): apart, and far enough from the start to walk up to.
const HOSTED_FOES: [(&str, i16); 3] = [("bandit", -20), ("wolf", 10), ("brute", 40)];
const HOSTED_DISTANCE: u16 = 2_600;

static HOSTED: LazyLock<Arc<ZoneContent>> = LazyLock::new(|| {
    crate::greyhaven_vale::install();
    let templates = templates();
    let opponents = HOSTED_FOES.map(|(foe, bearing)| {
        let template = crate::greyhaven_vale::units::foes()
            .into_iter()
            .filter(|(_, kind)| kind == foe)
            .filter_map(|(id, _)| templates.iter().find(|template| template.id == id))
            .min_by_key(|template| (template.min_level, template.id))
            .expect("a creature fights as each foe");
        Opponent {
            template: template.id,
            level: template.min_level,
            count: 1,
            distance: HOSTED_DISTANCE,
            bearing,
        }
    });
    floor(templates, &opponents, true)
        .and_then(|floor| assemble(floor, true, false))
        .expect("the hosted combat sandbox is valid")
});

/// The sandbox as a zone host runs [`ZONE_ID`] (#1945) and every client presents and predicts it:
/// one fight by the fresh rules, the same for everyone, so both sides have its content revision.
/// A page that hosts its own sandbox builds its own fight ([`content_with`]) on the same floor.
#[must_use]
pub fn hosted() -> Arc<ZoneContent> {
    Arc::clone(&HOSTED)
}

/// The sandbox without opponents.
#[must_use]
pub fn empty() -> Arc<ZoneContent> {
    Arc::clone(&EMPTY)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(name: &str) -> u32 {
        opponent_templates()
            .into_iter()
            .find(|(_, found, _)| found == name)
            .unwrap()
            .0
            .get()
    }

    fn opponent(template: u32, count: u8, distance: u16, bearing: i16) -> Opponent {
        Opponent {
            template: CreatureTemplateId::new(template),
            level: 3,
            count,
            distance,
            bearing,
        }
    }

    #[test]
    fn the_same_fight_builds_the_same_content_and_an_empty_one_is_valid() {
        let boars = [opponent(template("Young Boar"), 3, 1_000, 0)];
        let a = content(&boars).unwrap();
        let b = content(&boars).unwrap();
        assert_eq!(a.revision(), b.revision());
        assert_eq!(a.creature_spawns().len(), 3);
        assert!(a.is_sandbox());
        assert_ne!(empty().revision(), a.revision());
    }

    #[test]
    fn every_fight_moves_and_fights_by_greyhavens_shipped_feel() {
        // #1840: the sandbox is the shipped combat feel, not the code default.
        let greyhaven = crate::greyhaven_vale::content();
        assert_ne!(greyhaven.combat_rules(), mmorpg_core::CombatRules::NONE);
        let boars = [opponent(template("Young Boar"), 2, 1_000, 0)];
        for sandbox in [empty(), content(&boars).unwrap()] {
            assert_eq!(sandbox.combat_rules(), greyhaven.combat_rules());
            assert_eq!(sandbox.movement_feel(), greyhaven.movement_feel());
        }
    }

    #[test]
    fn a_hosted_sandbox_has_every_foe_and_its_players_arrive_on_the_floor() {
        let hosted = hosted();
        assert_eq!(
            crate::content_for_zone(ZONE_ID).revision(),
            hosted.revision()
        );
        assert!(hosted.is_sandbox() && hosted.fight_rules().is_some());
        let foes: std::collections::BTreeSet<_> = hosted
            .creature_spawns()
            .iter()
            .filter_map(|spawn| Some(hosted.foe(spawn.template)?.name.clone()))
            .collect();
        assert_eq!(foes.len(), 3);
        let mut zone = mmorpg_core::ZoneSimulation::with_content(ZONE_ID, hosted).unwrap();
        for player in 1..=40 {
            zone.add_player(player).unwrap();
            let own = zone.snapshot_for_player(player).unwrap().entities[0].position;
            assert!(on_floor([own[0], own[2]], 50), "player {player} at {own:?}");
        }
    }

    #[test]
    fn opponents_stand_ahead_of_the_start_facing_it() {
        let (at, facing) = placement(1_000, 0);
        assert_eq!(at, [START[0], START[1] - 1_000]);
        assert_eq!(facing, 0);
        let (right, _) = placement(1_000, 90);
        assert_eq!(right[1], START[1]);
        assert_ne!(right[0], START[0]);
    }

    #[test]
    fn a_placement_inside_a_wall_or_too_many_creatures_is_refused() {
        let boar = template("Young Boar");
        assert!(content(&[opponent(boar, 1, 3_000, 180)]).is_err());
        // Wholly inside the walled pen behind the south palisade (#1794).
        assert!(content(&[opponent(boar, 1, 2_000, 180)]).is_err());
        assert!(content(&[opponent(boar, 1, 800, 180)]).is_ok());
        assert!(content(&[opponent(boar, 33, 2_000, 0)]).is_err());
        assert!(content(&[opponent(99_999, 1, 1_000, 0)]).is_err());
    }
}
