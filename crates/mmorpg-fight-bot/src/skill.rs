//! How well a bot plays.

/// A bot's skill: how late it sees, how its hand wanders, how many blows it escapes, how often
/// it decides and how often it decides right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skill {
    /// Seconds before what an enemy does is seen: what the bot knows of it is this old.
    pub react: f32,
    /// Degrees its aim wanders round where it means to point.
    pub aim: f32,
    /// The share of the blows it saw coming in time that it rolls out of, from 0 to 1.
    pub dodge: f32,
    /// Seconds between its decisions.
    pub think: f32,
    /// How often it picks the right ability at the right moment, and how well it leads a
    /// moving enemy, from 0 to 1.
    pub wits: f32,
}

impl Skill {
    pub const NOVICE: Self = Self {
        react: 0.45,
        aim: 8.0,
        dodge: 0.15,
        think: 0.30,
        wits: 0.40,
    };
    pub const AVERAGE: Self = Self {
        react: 0.28,
        aim: 4.0,
        dodge: 0.45,
        think: 0.18,
        wits: 0.70,
    };
    pub const EXPERT: Self = Self {
        react: 0.17,
        aim: 1.5,
        dodge: 0.85,
        think: 0.10,
        wits: 0.95,
    };

    /// The named skills, weakest first.
    pub const PRESETS: [(&'static str, Self); 3] = [
        ("novice", Self::NOVICE),
        ("average", Self::AVERAGE),
        ("expert", Self::EXPERT),
    ];

    /// The preset `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::PRESETS
            .iter()
            .find(|(preset, _)| *preset == name)
            .map(|&(_, skill)| skill)
    }

    /// This skill when its values are ones a bot can play by.
    ///
    /// # Errors
    /// A value that is not a number or lies outside its range.
    pub fn checked(self) -> Result<Self, String> {
        let within = |name: &str, value: f32, low: f32, high: f32| {
            if value.is_finite() && (low..=high).contains(&value) {
                Ok(())
            } else {
                Err(format!("a bot's {name} lies between {low} and {high}"))
            }
        };
        within("reaction time", self.react, 0.0, 2.0)?;
        within("aim wander", self.aim, 0.0, 45.0)?;
        within("dodge share", self.dodge, 0.0, 1.0)?;
        within("thinking time", self.think, 0.02, 2.0)?;
        within("wits", self.wits, 0.0, 1.0)?;
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_named_and_a_value_out_of_range_is_refused() {
        assert_eq!(Skill::named("expert"), Some(Skill::EXPERT));
        assert_eq!(Skill::named("master"), None);
        for (_, skill) in Skill::PRESETS {
            assert_eq!(skill.checked(), Ok(skill));
        }
        assert!(
            Skill {
                dodge: 1.5,
                ..Skill::AVERAGE
            }
            .checked()
            .is_err()
        );
        assert!(
            Skill {
                think: 0.0,
                ..Skill::AVERAGE
            }
            .checked()
            .is_err()
        );
        assert!(
            Skill {
                aim: f32::NAN,
                ..Skill::AVERAGE
            }
            .checked()
            .is_err()
        );
    }
}
