//! Greyhaven Outpost's combat practice yard (#1466).
use crate::greyhaven_vale::units::templates;
use crate::{CreatureId, CreatureTemplateId, EntityRef, PlayerId, ZoneSimulation};

/// A stationary creature prop and the scale of its settlement scarecrow model (thousandths).
pub struct Dummy {
    pub id: CreatureId,
    pub template: CreatureTemplateId,
    pub position: [i32; 2],
    pub scale: u16,
}

/// Facing the keep from the plaza, the small dummy is on the left.
pub const DUMMIES: [Dummy; 3] = [
    Dummy {
        id: CreatureId::new(905),
        template: templates::SMALL_DUMMY,
        position: [-1_570, 1_240],
        scale: 650,
    },
    Dummy {
        id: CreatureId::new(906),
        template: templates::TALL_DUMMY,
        position: [-1_400, 1_240],
        scale: 1200,
    },
    Dummy {
        id: CreatureId::new(907),
        template: templates::ARMORED_DUMMY,
        position: [-1_210, 1_240],
        scale: 900,
    },
];

/// The yard between the keep and the square, in centimetres.
pub const fn within_yard([x, y, z]: [i32; 3]) -> bool {
    x >= -1_880 && x <= -960 && z >= 900 && z <= 1_780 && y >= 0 && y <= 550
}

impl ZoneSimulation {
    pub(crate) fn is_training_dummy(&self, unit: EntityRef) -> bool {
        let EntityRef::Creature(id) = unit else {
            return false;
        };
        self.content
            .creature_spawn(id)
            .and_then(|spawn| self.content.creature_template(spawn.template))
            .is_some_and(|template| template.prop() == Some(crate::PropKind::TrainingDummy))
    }

    /// The authority checks the character and the zone's content, including on hosted joins.
    #[must_use]
    pub fn in_training_yard(&self, player: PlayerId) -> bool {
        self.player_position(player)
            .is_ok_and(|at| within_yard([at.x, at.y, at.z]))
            && self.is_training_dummy(EntityRef::Creature(DUMMIES[1].id))
    }
}
