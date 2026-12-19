//! What the Interact prompt says and which object its cue marks (#1649, Atlas 5.2.i1649).
//!
//! Both read the one resolved [`Interaction`] the key itself performs ([`super::press`] resolves it
//! again on use), so the prompt, the cue and the dispatched action always name the same thing.
//! A prompt is a hint: the zone still checks reach and everything else when the key is pressed.

use super::{Interaction, next_interaction};
use mmorpg_core::{
    EntityKind, EntityRef, NpcId, QuestEntry, RaidPrep, ZoneCommand, ZoneContent, ZoneSnapshot,
};

/// What a drawn weapon's prompt says: the reason the key would not interact (#1649).
pub const SHEATHE_TO_INTERACT: &str = "Sheathe your weapon to interact";

/// The binding a prompt names: a client shows its configured key for the active device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PromptKey {
    /// The Interact action (`world.interact` natively, `ui.talk` in the browser).
    Interact,
    /// The weapon toggle (`combat.toggleWeapon`).
    Sheathe,
}

/// The contextual Interact prompt: "E — Talk to Hilda", "H — Sheathe your weapon to interact".
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Prompt {
    /// The interaction a press resolves to now, blocked or not.
    pub interaction: Interaction,
    /// What the key does, or why it would not: "Talk to Hilda", "Open door".
    pub action: String,
    /// The binding to name in front of it.
    pub key: PromptKey,
    /// A drawn weapon refuses the interaction (#1252); [`Self::action`] says why.
    pub blocked: bool,
    /// The object it acts on, if there is one to mark. Hidden quest evidence and a load set down
    /// in the arms have none.
    pub cue: Option<Cue>,
}

impl Prompt {
    /// The prompt line with the client's label of [`Self::key`]: `"E — Open door"`, or the bare
    /// action when the key is unbound.
    #[must_use]
    pub fn line(&self, key: Option<&str>) -> String {
        match key.filter(|key| !key.is_empty()) {
            Some(key) => format!("{key} \u{2014} {}", self.action),
            None => self.action.clone(),
        }
    }
}

/// The one object an Interact prompt marks: clients draw a restrained, depth-tested ring there
/// that is distinct from the combat selection ring.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cue {
    pub anchor: Anchor,
    /// The interaction is blocked (a drawn weapon): the ring is drawn muted.
    pub blocked: bool,
}

/// Where a [`Cue`] stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Anchor {
    /// Around a projected unit's feet, scaled by its body: an NPC, a corpse.
    Unit(EntityRef),
    /// On a static object: XZ in units, its base height in units, or `None` on the ground there,
    /// and the ring's radius in units, from the object's own extent.
    Spot {
        at: [i32; 2],
        height: Option<i32>,
        radius: i32,
    },
}

/// Words a [`Cue`] travels in between the browser page and its Wasm presenters.
pub const CUE_WORDS: usize = 6;

impl Cue {
    /// The cue as [`CUE_WORDS`] words: `[1, kind, id, blocked, 0, 0]` for a unit, `[2, x, z,
    /// height or i32::MIN, radius, blocked]` for a spot.
    #[must_use]
    pub const fn words(&self) -> [i32; CUE_WORDS] {
        let blocked = self.blocked as i32;
        match self.anchor {
            Anchor::Unit(entity) => {
                let kind = match entity.kind() {
                    EntityKind::Player => 0,
                    EntityKind::Creature => 1,
                    EntityKind::Npc => 2,
                    EntityKind::Minion => 3,
                };
                #[allow(clippy::cast_possible_wrap)]
                let id = entity.id() as i32;
                [1, kind, id, blocked, 0, 0]
            }
            Anchor::Spot { at, height, radius } => {
                let height = match height {
                    Some(height) => height,
                    None => i32::MIN,
                };
                [2, at[0], at[1], height, radius, blocked]
            }
        }
    }

    /// The cue [`Self::words`] wrote; `None` for anything else, such as no words for no cue.
    #[must_use]
    pub fn from_words(words: &[i32]) -> Option<Self> {
        match *words {
            [1, kind, id, blocked, ..] => {
                let kind = match kind {
                    0 => EntityKind::Player,
                    1 => EntityKind::Creature,
                    2 => EntityKind::Npc,
                    3 => EntityKind::Minion,
                    _ => return None,
                };
                Some(Self {
                    anchor: Anchor::Unit(EntityRef::new(kind, u32::try_from(id).ok()?)),
                    blocked: blocked != 0,
                })
            }
            [2, x, z, height, radius, blocked] => Some(Self {
                anchor: Anchor::Spot {
                    at: [x, z],
                    height: (height != i32::MIN).then_some(height),
                    radius,
                },
                blocked: blocked != 0,
            }),
            _ => None,
        }
    }
}

/// The prompt for the viewer of `snapshot` with the active quests `quests`: the interaction a
/// press resolves to now, named, with its cue; blocked with [`SHEATHE_TO_INTERACT`] when the drawn
/// weapon refuses it; `None` with nothing to interact with, even with the weapon drawn.
#[must_use]
pub fn prompt(
    snapshot: &ZoneSnapshot,
    content: &ZoneContent,
    quests: &[QuestEntry],
) -> Option<Prompt> {
    let interaction = next_interaction(snapshot, content, quests)?;
    let blocked = snapshot.viewer.weapon_drawn && interaction.needs_free_hands();
    let cue = cue(&interaction, snapshot, content).map(|anchor| Cue { anchor, blocked });
    let (action, key) = if blocked {
        (SHEATHE_TO_INTERACT.to_owned(), PromptKey::Sheathe)
    } else {
        (
            describe(&interaction, snapshot, content, quests),
            PromptKey::Interact,
        )
    };
    Some(Prompt {
        interaction,
        action,
        key,
        blocked,
        cue,
    })
}

/// A ring around a small prop: a glyph stone, a sack, evidence.
const PROP_RADIUS: i32 = 60;
/// A ring around an ore vein.
const VEIN_RADIUS: i32 = 90;
/// A ring on a seat.
const SEAT_RADIUS: i32 = 50;
/// A ring on the raid scouts' tracks.
const TRACKS_RADIUS: i32 = 120;
/// How far a ring reaches past a box's horizontal half extent.
const BOX_MARGIN: i32 = 20;

fn npc_name(content: &ZoneContent, npc: NpcId) -> Option<&str> {
    content.npc(npc).map(|npc| npc.name.as_str())
}

/// What `interaction` does, named after its object where the content names it.
fn describe(
    interaction: &Interaction,
    snapshot: &ZoneSnapshot,
    content: &ZoneContent,
    quests: &[QuestEntry],
) -> String {
    let verb = interaction.label();
    let named = |name: Option<&str>| match name.filter(|name| !name.is_empty()) {
        Some(name) => format!("{verb} {name}"),
        None => verb.to_owned(),
    };
    let command = match interaction {
        Interaction::Loot(_) => return verb.to_owned(),
        Interaction::Talk { npc, .. } => {
            return named(
                npc_name(content, *npc)
                    .map(|name| format!("to {name}"))
                    .as_deref(),
            );
        }
        Interaction::Command(command) => *command,
    };
    match command {
        ZoneCommand::QuestAction { npc } => {
            crate::quest::quest_action_label_at(content, quests, npc)
                .unwrap_or_else(|| named(npc_name(content, npc)))
        }
        ZoneCommand::Operate { mechanism } => named(
            content
                .mechanism(mmorpg_core::MechanismId::new(mechanism))
                .map(|mechanism| mechanism.name.as_str()),
        ),
        ZoneCommand::RaidPrepare { prep } => match prep {
            RaidPrep::Investigate => "Read the tracks".to_owned(),
            RaidPrep::Report => content
                .raid()
                .and_then(|site| npc_name(content, site.lookout))
                .map_or_else(
                    || "Report the tracks".to_owned(),
                    |name| format!("Report the tracks to {name}"),
                ),
            RaidPrep::Brace(_) => named(content.raid().map(|site| site.name.as_str())),
        },
        ZoneCommand::Inspect { spot } => named(
            content
                .evidence_spot(mmorpg_core::EvidenceId::new(spot))
                .map(|spot| spot.name.as_str()),
        ),
        ZoneCommand::Lift {
            source: Some(source),
        } => named(content.load_spot(source).map(|spot| spot.name.as_str())),
        ZoneCommand::Lift { source: None } => match own_load(snapshot) {
            Some(load) => format!("{verb} the {}", load.kind.name().replace('_', " ")),
            None => verb.to_owned(),
        },
        ZoneCommand::SetDown => match viewer_load(snapshot) {
            Some(kind) => format!("{verb} the {}", kind.name().replace('_', " ")),
            None => verb.to_owned(),
        },
        ZoneCommand::Skin { creature } => named(
            snapshot
                .entities
                .iter()
                .find(|entity| entity.entity() == EntityRef::Creature(creature))
                .and_then(|corpse| {
                    content
                        .creature_template(mmorpg_core::CreatureTemplateId::new(corpse.appearance))
                })
                .map(|template| template.name.as_str()),
        ),
        ZoneCommand::UseDoor { .. } => format!("{verb} door"),
        ZoneCommand::Sit { .. } => "Sit down".to_owned(),
        ZoneCommand::Repair { piece } => named(
            piece
                .and_then(|piece| {
                    content
                        .pieces()
                        .iter()
                        .find(|candidate| candidate.id == piece)
                })
                .map(|piece| piece.name.as_str()),
        ),
        ZoneCommand::RaidAid { task } => {
            match aid_task(snapshot, content, task).map(|task| task.kind) {
                Some(mmorpg_core::AidKind::TendGuard(npc)) => npc_name(content, npc).map_or_else(
                    || "Tend the injured guard".to_owned(),
                    |name| format!("Tend {name}"),
                ),
                Some(mmorpg_core::AidKind::MendBreach) => "Mend the breach".to_owned(),
                None => verb.to_owned(),
            }
        }
        ZoneCommand::Gather { node } => named(
            content
                .gather_nodes()
                .get(usize::try_from(node).unwrap_or(usize::MAX))
                .and_then(|node| mmorpg_core::item_template(node.item))
                .map(|item| item.name),
        ),
        _ => verb.to_owned(),
    }
}

fn viewer_load(snapshot: &ZoneSnapshot) -> Option<mmorpg_core::LoadKind> {
    snapshot
        .entities
        .iter()
        .find(|entity| entity.entity() == EntityRef::Player(snapshot.viewer_id))
        .and_then(|viewer| viewer.flags.load)
}

/// The viewer's own set-down load, which a sourceless lift takes; the nearest when there are
/// several.
fn own_load(snapshot: &ZoneSnapshot) -> Option<&mmorpg_core::LoadView> {
    let at = snapshot
        .entities
        .iter()
        .find(|entity| entity.entity() == EntityRef::Player(snapshot.viewer_id))?
        .position;
    snapshot
        .loads
        .iter()
        .filter(|load| load.own)
        .min_by_key(|load| {
            let (dx, dz) = (
                i64::from(load.at[0]) - i64::from(at[0]),
                i64::from(load.at[2]) - i64::from(at[2]),
            );
            dx * dx + dz * dz
        })
}

fn aid_task(
    snapshot: &ZoneSnapshot,
    content: &ZoneContent,
    task: u32,
) -> Option<mmorpg_core::AidTask> {
    let viewer = snapshot
        .entities
        .iter()
        .find(|entity| entity.entity() == EntityRef::Player(snapshot.viewer_id))?;
    let (_, site) = content.raid_near([viewer.position[0], viewer.position[2]])?;
    site.tasks().get(usize::try_from(task).ok()?).copied()
}

/// A unit anchor, only for a unit the projection shows: a selection out of sight has no cue.
fn projected(snapshot: &ZoneSnapshot, entity: EntityRef) -> Option<Anchor> {
    snapshot
        .entities
        .iter()
        .any(|candidate| candidate.entity() == entity)
        .then_some(Anchor::Unit(entity))
}

fn spot(at: [i32; 2], height: Option<i32>, radius: i32) -> Option<Anchor> {
    Some(Anchor::Spot { at, height, radius })
}

/// The object `interaction` acts on; `None` without one (setting a load down) or when marking it
/// would reveal what the zone keeps hidden (a hidden evidence spot).
fn cue(
    interaction: &Interaction,
    snapshot: &ZoneSnapshot,
    content: &ZoneContent,
) -> Option<Anchor> {
    let command = match interaction {
        Interaction::Loot(creature) => return projected(snapshot, EntityRef::Creature(*creature)),
        Interaction::Talk { npc, .. } => return projected(snapshot, EntityRef::Npc(*npc)),
        Interaction::Command(command) => *command,
    };
    match command {
        ZoneCommand::QuestAction { npc } => projected(snapshot, EntityRef::Npc(npc)),
        ZoneCommand::Skin { creature } => projected(snapshot, EntityRef::Creature(creature)),
        ZoneCommand::Operate { mechanism } => content
            .mechanism(mmorpg_core::MechanismId::new(mechanism))
            .and_then(|it| spot([it.at[0], it.at[2]], Some(it.at[1]), PROP_RADIUS)),
        ZoneCommand::RaidPrepare { prep } => {
            let site = content.raid()?;
            match prep {
                RaidPrep::Investigate => spot(site.tracks, None, TRACKS_RADIUS),
                RaidPrep::Report => projected(snapshot, EntityRef::Npc(site.lookout)),
                RaidPrep::Brace(index) => site
                    .braces
                    .get(usize::try_from(index).ok()?)
                    .and_then(|&at| spot(at, None, PROP_RADIUS)),
            }
        }
        ZoneCommand::Inspect { spot: id } => content
            .evidence_spot(mmorpg_core::EvidenceId::new(id))
            .filter(|it| !it.hidden())
            .and_then(|it| spot([it.at[0], it.at[2]], Some(it.at[1]), PROP_RADIUS)),
        ZoneCommand::Lift {
            source: Some(source),
        } => content
            .load_spot(source)
            .and_then(|it| spot([it.at[0], it.at[2]], Some(it.at[1]), PROP_RADIUS)),
        ZoneCommand::Lift { source: None } => own_load(snapshot)
            .and_then(|it| spot([it.at[0], it.at[2]], Some(it.at[1]), PROP_RADIUS)),
        ZoneCommand::UseDoor { door, .. } => content.door(door).and_then(|door| {
            let leaf = door.closed;
            spot(
                [leaf.position[0], leaf.position[2]],
                Some(leaf.position[1] - leaf.half_extents[1]),
                leaf.half_extents[0].max(leaf.half_extents[2]) + BOX_MARGIN,
            )
        }),
        ZoneCommand::Sit { seat } => content
            .seat(seat?)
            .and_then(|seat| spot(seat.root, None, SEAT_RADIUS)),
        ZoneCommand::Repair { piece } => {
            let piece = content.pieces().iter().find(|it| Some(it.id) == piece)?;
            spot(
                [piece.position[0], piece.position[2]],
                Some(piece.position[1] - piece.half_extents[1]),
                piece.half_extents[0].max(piece.half_extents[2]) + BOX_MARGIN,
            )
        }
        ZoneCommand::RaidAid { task } => {
            let task = aid_task(snapshot, content, task)?;
            match task.kind {
                mmorpg_core::AidKind::TendGuard(npc) => projected(snapshot, EntityRef::Npc(npc))
                    .or_else(|| spot(task.at, None, PROP_RADIUS)),
                mmorpg_core::AidKind::MendBreach => spot(task.at, None, PROP_RADIUS),
            }
        }
        ZoneCommand::Gather { node } => content
            .gather_nodes()
            .get(usize::try_from(node).ok()?)
            .and_then(|node| spot(node.at, None, VEIN_RADIUS)),
        // A load set down in the arms, or anything else, marks nothing.
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interaction::{Press, press};
    use mmorpg_core::{EntityFlags, EntitySnapshot, MAX_QUEST_OBJECTIVES, greyhaven_vale};

    const VIEWER: u32 = 7;

    fn unit(kind: EntityKind, id: u32, position: [i32; 3]) -> EntitySnapshot {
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

    fn viewer_at(at: [i32; 3]) -> ZoneSnapshot {
        let mut snapshot = crate::test_support::snapshot(VIEWER, 1);
        snapshot.entities = vec![unit(EntityKind::Player, VIEWER, at)];
        snapshot
    }

    /// The prompt names what a press does now, and its interaction is the one the press sends.
    fn agrees(snapshot: &ZoneSnapshot, content: &ZoneContent, quests: &[QuestEntry]) -> Prompt {
        let prompt = prompt(snapshot, content, quests).expect("something to interact with");
        match press(snapshot, content, quests) {
            Press::Interact(pressed) => {
                assert!(!prompt.blocked);
                assert_eq!(pressed, prompt.interaction);
            }
            Press::SheatheFirst => assert!(prompt.blocked),
            Press::Nothing => panic!("a prompt for a press that does nothing"),
        }
        prompt
    }

    #[test]
    fn a_door_and_a_selected_npc_beside_it_each_name_and_mark_their_own_object() {
        let content = greyhaven_vale::content();
        let door = &content.doors()[0];
        let at = door.closed.position;
        let npc = &content.npcs()[0];
        let mut snapshot = viewer_at(at);
        snapshot.entities.push(unit(
            EntityKind::Npc,
            npc.id.get(),
            [at[0] + 50, at[1], at[2]],
        ));
        let opens = agrees(&snapshot, &content, &[]);
        assert_eq!(opens.action, "Open door");
        assert_eq!(opens.line(Some("E")), "E \u{2014} Open door");
        assert_eq!(
            opens.cue.map(|cue| cue.anchor),
            Some(Anchor::Spot {
                at: [at[0], at[2]],
                height: Some(at[1] - door.closed.half_extents[1]),
                radius: door.closed.half_extents[0].max(door.closed.half_extents[2]) + BOX_MARGIN,
            })
        );
        // Selecting the NPC beside the door moves the prompt and the cue to it together.
        snapshot.viewer.target = Some(EntityRef::Npc(npc.id));
        let talks = agrees(&snapshot, &content, &[]);
        assert_eq!(talks.action, format!("Talk to {}", npc.name));
        assert_eq!(talks.key, PromptKey::Interact);
        assert_eq!(
            talks.cue,
            Some(Cue {
                anchor: Anchor::Unit(EntityRef::Npc(npc.id)),
                blocked: false
            })
        );
        // A rebound key names itself; an unbound one leaves the bare action.
        assert_eq!(
            talks.line(Some("F")),
            format!("F \u{2014} Talk to {}", npc.name)
        );
        assert_eq!(talks.line(None), talks.action);
        // An open door closes.
        snapshot.viewer.target = None;
        snapshot.doors = vec![mmorpg_core::DoorView {
            door: door.id,
            open: true,
        }];
        assert_eq!(agrees(&snapshot, &content, &[]).action, "Close door");
    }

    #[test]
    fn a_drawn_weapon_blocks_with_its_reason_and_nothing_in_reach_shows_nothing() {
        let content = greyhaven_vale::content();
        let node = &content.gather_nodes()[0];
        let mut snapshot = viewer_at([node.at[0] + 100, 0, node.at[1]]);
        let mines = agrees(&snapshot, &content, &[]);
        let ore = mmorpg_core::item_template(node.item).unwrap().name;
        assert_eq!(mines.action, format!("Mine {ore}"));
        snapshot.viewer.weapon_drawn = true;
        let blocked = agrees(&snapshot, &content, &[]);
        assert_eq!(blocked.action, SHEATHE_TO_INTERACT);
        assert_eq!(blocked.key, PromptKey::Sheathe);
        assert_eq!(blocked.interaction, mines.interaction);
        assert_eq!(
            blocked.cue,
            mines.cue.map(|cue| Cue {
                blocked: true,
                ..cue
            })
        );
        // The press would still ask to sheathe, but there is nothing to prompt for or mark.
        let mut nowhere = viewer_at([i32::MAX / 2, 0, i32::MAX / 2]);
        nowhere.viewer.weapon_drawn = true;
        assert_eq!(prompt(&nowhere, &content, &[]), None);
    }

    #[test]
    fn evidence_is_named_and_marked_unless_hidden() {
        use greyhaven_vale::quests::{quest_named, spot_named};
        let content = greyhaven_vale::content();
        let sacks = content.evidence_spot(spot_named("the cut sacks")).unwrap();
        let [x, y, z] = sacks.at;
        let snapshot = viewer_at([x + 20, y + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1], z]);
        let mut progress = [0; MAX_QUEST_OBJECTIVES];
        progress[..3].copy_from_slice(&[0, 0, 0]);
        let open = [QuestEntry {
            quest: quest_named("Cut Sacks, Red Rags"),
            progress,
        }];
        let inspects = agrees(&snapshot, &content, &open);
        assert_eq!(inspects.action, "Inspect the cut sacks");
        assert_eq!(
            inspects.cue.map(|cue| cue.anchor),
            Some(Anchor::Spot {
                at: [x, z],
                height: Some(y),
                radius: PROP_RADIUS
            })
        );
        let hidden = content
            .evidence()
            .iter()
            .find(|spot| spot.hidden())
            .expect("Greyhaven hides some evidence");
        let inspect = Interaction::Command(ZoneCommand::Inspect {
            spot: hidden.id.get(),
        });
        assert_eq!(cue(&inspect, &snapshot, &content), None);
    }

    #[test]
    fn setting_a_load_down_marks_nothing() {
        let content = greyhaven_vale::content();
        let mut snapshot = viewer_at([i32::MAX / 2, 0, i32::MAX / 2]);
        snapshot.entities[0].flags.load = Some(mmorpg_core::LoadKind::WaterJug);
        let sets_down = agrees(&snapshot, &content, &[]);
        assert_eq!(sets_down.action, "Set down the water jug");
        assert_eq!(sets_down.cue, None);
    }

    #[test]
    fn a_cue_survives_its_words() {
        for cue in [
            Cue {
                anchor: Anchor::Unit(EntityRef::Npc(NpcId::new(12))),
                blocked: false,
            },
            Cue {
                anchor: Anchor::Unit(EntityRef::Creature(mmorpg_core::CreatureId::new(40))),
                blocked: true,
            },
            Cue {
                anchor: Anchor::Spot {
                    at: [-1_200, 3_400],
                    height: None,
                    radius: 90,
                },
                blocked: false,
            },
            Cue {
                anchor: Anchor::Spot {
                    at: [5, -6],
                    height: Some(-250),
                    radius: 60,
                },
                blocked: true,
            },
        ] {
            assert_eq!(Cue::from_words(&cue.words()), Some(cue));
        }
        assert_eq!(Cue::from_words(&[]), None);
    }
}
