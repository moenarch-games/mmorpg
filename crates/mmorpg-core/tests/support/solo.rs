//! One player driving a zone: commands with their sequence, ticks and what the player saw. A test
//! file names its own driver with [`solo!`] and adds its moves to it.
#![allow(dead_code, unused_macros, unused_imports)]

use std::sync::Arc;

use mmorpg_core::{
    AbilityId, CanonicalPlayerSnapshot, CanonicalZoneSnapshot, EntityRef, ZoneCommand, ZoneContent,
    ZoneEvent, ZoneId, ZoneSimulation,
};

use super::{arena, classes, restored};

pub struct Solo {
    pub zone: ZoneSimulation,
    pub sequence: u32,
    /// Every event the player saw.
    pub events: Vec<ZoneEvent>,
}

impl Solo {
    pub fn new(zone: ZoneSimulation) -> Self {
        Self {
            zone,
            sequence: 0,
            events: Vec::new(),
        }
    }

    /// Player 1 of `class` at `level`, facing `facing` from the spawn slot, or from `at` (XZ).
    pub fn hero(
        content: Arc<ZoneContent>,
        class: u8,
        level: u8,
        at: Option<[f32; 2]>,
        facing: u16,
    ) -> Self {
        let mut zone = ZoneSimulation::with_content(ZoneId::new(9), content).unwrap();
        zone.add_player(1).unwrap();
        let mut solo = Self::new(classes::at_level(zone, 1, level));
        if let Some([x, z]) = at {
            solo.restore(|state| state.players[0].position = [x, 90.0, z]);
        }
        solo.send(ZoneCommand::ChooseClass { class, sex: 0 });
        solo.send(arena::stand(facing));
        solo.tick();
        solo
    }

    /// A level-2 hero (a Warden has Shield Bash) at rest at the spawn slot, with a full resource.
    pub fn level_two(content: Arc<ZoneContent>, class: u8, facing: u16) -> Self {
        let mut solo = Self::hero(content, class, 2, None, facing);
        solo.ticks(mmorpg_core::golden::t30(20));
        solo.charged()
    }

    /// With a full resource: enough rage or mana for every test ability.
    pub fn charged(mut self) -> Self {
        self.restore(|state| state.players[0].combat.abilities.resource = 100);
        self
    }

    pub fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    /// [`Self::send`] after observing tick `observed` (#415).
    pub fn send_observed(&mut self, command: ZoneCommand, observed: u64) {
        self.sequence += 1;
        self.zone
            .apply_observed_command(1, self.sequence, command, observed)
            .unwrap();
    }

    /// Advances a tick and returns what the player saw of it.
    pub fn tick(&mut self) -> Vec<ZoneEvent> {
        self.zone.advance_tick().unwrap();
        let events = self.zone.snapshot_for_player(1).unwrap().events;
        self.events.extend(events.iter().cloned());
        events
    }

    pub fn ticks(&mut self, count: impl TryInto<u64, Error: std::fmt::Debug>) {
        for _ in 0..count.try_into().unwrap() {
            self.tick();
        }
    }

    /// Restores the zone from its edited canonical snapshot, running the same action graph.
    pub fn restore(&mut self, edit: impl FnOnce(&mut CanonicalZoneSnapshot)) {
        let graph = self.zone.action_graph();
        self.zone = restored(&self.zone, edit);
        self.zone.set_action_graph(graph).unwrap();
    }

    pub fn use_ability(&mut self, ability: AbilityId, target: Option<EntityRef>) {
        self.send(ZoneCommand::UseAbility {
            ability: ability.get(),
            target,
            facing: None,
        });
    }

    /// The player's canonical record.
    pub fn player(&self) -> CanonicalPlayerSnapshot {
        self.zone.snapshot().unwrap().players.remove(0)
    }
}

/// A file's own driver over [`Solo`].
macro_rules! solo {
    ($vis:vis $name:ident) => {
        $vis struct $name($vis crate::support::solo::Solo);

        impl std::ops::Deref for $name {
            type Target = crate::support::solo::Solo;

            fn deref(&self) -> &Self::Target {
                &self.0
            }
        }

        impl std::ops::DerefMut for $name {
            fn deref_mut(&mut self) -> &mut Self::Target {
                &mut self.0
            }
        }
    };
}
pub(crate) use solo;
