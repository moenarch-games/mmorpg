//! Where each carried item rides this frame (#1089): the one rule both clients' socket items
//! follow, so a client only parents the holders it dressed by what this says.

use super::{
    Attachment, BOLT_HAND_SOCKET, BOLT_ITEM, BOW_HAND_SOCKET, BOW_STOWED_SOCKET, Bolt,
    CROSSBOW_ITEM, CROSSBOW_LEFT_JOINT, Carry, DAGGER_SHEATH_SOCKETS, Loadout,
    THROWABLE_BELT_SOCKET, THROWABLE_SOCKET, Throwable, stow_socket,
};

/// Where an item rides when it is not as dressed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Place {
    /// On this `humanoid-sockets` socket, by the item's grip.
    Socket(&'static str),
    /// On this joint, kept where it was in the world when it moved there: the crossbow through
    /// the reload's hand-off ([`CROSSBOW_LEFT_JOINT`], #607).
    Joint(&'static str),
    /// In the crossbow's groove ([`super::BOLT_GROOVE`], #607): the bolt only.
    Groove,
    /// Not drawn.
    Hidden,
}

impl Place {
    /// The code both clients key the place's kind by.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::Socket(_) => 0,
            Self::Joint(_) => 1,
            Self::Groove => 2,
            Self::Hidden => 3,
        }
    }

    /// The socket or joint it names, if any.
    #[must_use]
    pub const fn name(self) -> Option<&'static str> {
        match self {
            Self::Socket(name) | Self::Joint(name) => Some(name),
            Self::Groove | Self::Hidden => None,
        }
    }
}

/// One item a figure was dressed with on `socket` and where it rides this frame instead.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Placement {
    /// The `humanoid-equipment` entry key.
    pub item: &'static str,
    /// The socket it was dressed on, which with `item` names its holder.
    pub socket: &'static str,
    pub place: Place,
}

/// Where `loadout`'s items, its throwables and its chore item ride this frame by `carry`, with
/// the bow in hand through a shot (`bow_in_hand`, #556). Only items away from how they were
/// dressed are named: a worn item not named rides its own socket, shown; an item carried hidden
/// for showing (a throwable, a chore item) not named stays hidden.
///
/// - the bow leaves [`BOW_STOWED_SOCKET`] for [`BOW_HAND_SOCKET`] through a shot or a drawn
///   weapon;
/// - a sheathed dagger rides its hip ([`DAGGER_SHEATH_SOCKETS`], #603);
/// - a sheathed weapon its [`stow_socket`] (#802), the crossbow included;
/// - the crossbow rides the left hand through the reload's hand-off, and its bolt is gone
///   between the shot and the draw or lies in the groove once laid there (#607);
/// - a throw shows its item on [`THROWABLE_BELT_SOCKET`] before the draw and in
///   [`THROWABLE_SOCKET`] after it (#611);
/// - a chore shows its item on its socket (#904).
pub fn placements(
    loadout: Option<Loadout>,
    carry: Carry,
    bow_in_hand: bool,
) -> impl Iterator<Item = Placement> + Clone {
    let worn = loadout
        .map_or(&[][..], Loadout::attachments)
        .iter()
        .filter_map(move |&at| {
            worn_place(loadout, at, carry, bow_in_hand).map(|place| Placement {
                item: at.item,
                socket: at.socket,
                place,
            })
        });
    let thrown = Throwable::ALL.into_iter().filter_map(move |kind| {
        let place = if carry.throwable == Some(kind) {
            THROWABLE_SOCKET
        } else if carry.belted == Some(kind) {
            THROWABLE_BELT_SOCKET
        } else {
            return None;
        };
        Some(Placement {
            item: kind.item(),
            socket: THROWABLE_SOCKET,
            place: Place::Socket(place),
        })
    });
    let chore = carry.chore.map(|chore| Placement {
        item: chore.item,
        socket: chore.socket,
        place: Place::Socket(chore.socket),
    });
    worn.chain(thrown).chain(chore)
}

fn worn_place(
    loadout: Option<Loadout>,
    at: Attachment,
    carry: Carry,
    bow_in_hand: bool,
) -> Option<Place> {
    // Beside another weapon (#1378) the bow comes to hand only through a shot, and the other
    // weapon rides its stow socket meanwhile, so the bow cycle has both hands.
    let beside = loadout.is_some_and(Loadout::bow_beside_weapon);
    if at.socket == BOW_STOWED_SOCKET {
        return (bow_in_hand || (!beside && carry.weapon_drawn == Some(true)))
            .then_some(Place::Socket(BOW_HAND_SOCKET));
    }
    if beside
        && bow_in_hand
        && let Some(stowed) = stow_socket(at.item, at.socket)
    {
        return Some(Place::Socket(stowed));
    }
    if loadout.is_some_and(Loadout::daggers) {
        let hand = match at.socket {
            "hand_l.weapon" => 0,
            "hand_r.weapon" => 1,
            _ => return None,
        };
        return carry.sheathed[hand].then_some(Place::Socket(DAGGER_SHEATH_SOCKETS[hand]));
    }
    if at.item == BOLT_ITEM && at.socket == BOLT_HAND_SOCKET {
        return carry.crossbow.and_then(|crossbow| match crossbow.bolt {
            None => Some(Place::Hidden),
            Some(Bolt::Groove) => Some(Place::Groove),
            Some(Bolt::Hand) => None,
        });
    }
    if carry.weapon_drawn == Some(false)
        && let Some(stowed) = stow_socket(at.item, at.socket)
    {
        return Some(Place::Socket(stowed));
    }
    (at.item == CROSSBOW_ITEM && carry.crossbow.is_some_and(|crossbow| crossbow.left_hand))
        .then_some(Place::Joint(CROSSBOW_LEFT_JOINT))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::imported::CrossbowCarry;
    use strum::VariantArray;

    fn placed(loadout: Loadout, carry: Carry, bow_in_hand: bool) -> Vec<(&'static str, Place)> {
        placements(Some(loadout), carry, bow_in_hand)
            .map(|placement| (placement.item, placement.place))
            .collect()
    }

    #[test]
    fn a_drawn_or_unmoved_loadout_rides_as_dressed() {
        for loadout in Loadout::VARIANTS {
            assert_eq!(placed(*loadout, Carry::default(), false), [], "{loadout:?}");
        }
    }

    #[test]
    fn a_sheathed_weapon_rides_its_stow_socket_and_the_bow_comes_to_hand_for_a_shot() {
        let sheathed = Carry {
            weapon_drawn: Some(false),
            ..Carry::default()
        };
        assert_eq!(
            placed(Loadout::SwordAndShield, sheathed, false),
            [
                ("equipment.sword.arming", Place::Socket("hip_r.stowed")),
                ("equipment.shield.heater", Place::Socket("back.stowed")),
            ]
        );
        assert_eq!(
            placed(Loadout::Greatsword, sheathed, false),
            [("equipment.sword.great", Place::Socket("back.stowed"))]
        );
        assert_eq!(placed(Loadout::BowAndQuiver, sheathed, false), []);
        assert_eq!(
            placed(Loadout::BowAndQuiver, sheathed, true),
            [("equipment.bow.long", Place::Socket(BOW_HAND_SOCKET))]
        );
    }

    #[test]
    fn daggers_sheathe_by_hand_and_a_throw_shows_its_item() {
        let throw = Carry {
            sheathed: [false, true],
            belted: Some(Throwable::Flask),
            ..Carry::default()
        };
        assert_eq!(
            placed(Loadout::TwinDaggers, throw, false),
            [
                ("equipment.dagger.blackened", Place::Socket("hip_r.stowed")),
                (
                    "equipment.venom-flask",
                    Place::Socket(THROWABLE_BELT_SOCKET)
                ),
            ]
        );
    }

    #[test]
    fn the_crossbow_goes_to_the_left_hand_and_its_bolt_to_the_groove_or_away() {
        let reload = |bolt| Carry {
            crossbow: Some(CrossbowCarry {
                left_hand: true,
                crank: false,
                bolt,
            }),
            ..Carry::default()
        };
        assert_eq!(
            placed(Loadout::Crossbow, reload(None), false),
            [
                (CROSSBOW_ITEM, Place::Joint(CROSSBOW_LEFT_JOINT)),
                (BOLT_ITEM, Place::Hidden),
            ]
        );
        assert_eq!(
            placed(Loadout::Crossbow, reload(Some(Bolt::Groove)), false)[1],
            (BOLT_ITEM, Place::Groove)
        );
        assert_eq!(
            placed(Loadout::Crossbow, reload(Some(Bolt::Hand)), false).len(),
            1
        );
    }
}
