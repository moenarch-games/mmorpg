//! Presentation geometry shared by predicted and confirmed hits. A contact carries
//! no damage or timing and cannot begin an attack.
use sim_combat::hurt::{BodyPart, MAX_VOLUMES, SegmentContact};

/// Keep body labels in the order of the placed capsules, without placing the body again.
pub(crate) struct ContactParts([BodyPart; MAX_VOLUMES]);

impl Default for ContactParts {
    fn default() -> Self {
        Self([BodyPart::Torso; MAX_VOLUMES])
    }
}

impl ContactParts {
    pub(crate) fn set(&mut self, index: usize, part: BodyPart) {
        self.0[index] = part;
    }

    pub(crate) fn at(&self, index: usize, point: [i32; 3]) -> SegmentContact {
        SegmentContact {
            point,
            part: self.0[index],
        }
    }
}

/// Spatial contact in the existing StrikeContact representation. Prediction uses the same
/// geometry encoding, but never turns its estimate into a zone event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BladeContact {
    pub offset: [i16; 3],
    pub part: sim_combat::hurt::BodyPart,
    pub yaw: u16,
    pub rise: i8,
}

impl BladeContact {
    pub(crate) fn from_witness(
        centre: crate::physics::Vec3i,
        facing: u16,
        (contact, travel): (sim_combat::hurt::SegmentContact, [i32; 3]),
    ) -> Self {
        let offset = [
            contact.point[0] - centre.x,
            contact.point[1] - centre.y,
            contact.point[2] - centre.z,
        ]
        .map(|v| i16::try_from(v.clamp(-255, 255)).unwrap_or(0));
        let [dx, dy, dz] = travel;
        let yaw = crate::trig::yaw_from_vector(dx, dz).unwrap_or(facing) / 64;
        let across = i32::try_from(crate::trig::xz_length(dx, dz)).unwrap_or(i32::MAX);
        #[allow(clippy::cast_possible_wrap)]
        let rise = crate::trig::yaw_from_vector(dy, across).map_or(0, |angle| angle as i16) / 512;
        Self {
            offset,
            part: contact.part,
            yaw,
            rise: i8::try_from(rise.clamp(-31, 31)).unwrap_or(0),
        }
    }
}

impl BladeContact {
    /// The existing presentation record. The replay viewer uses this conversion locally
    /// without publishing a strike event in a fighter's zone.
    #[must_use]
    pub const fn event(
        self,
        player: crate::PlayerId,
        target: crate::EntityRef,
    ) -> crate::ZoneEvent {
        crate::ZoneEvent::StrikeContact {
            source: crate::EntityRef::Player(player),
            target,
            offset: self.offset,
            part: self.part,
            yaw: self.yaw,
            rise: self.rise,
        }
    }
}
