//! Each basic strike's blade sweep (#1249), measured from the clip that shows it with its
//! family's weapon. Generated: `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client
//! blade_sweeps` measures the clips again; do not edit by hand.

use super::{BladeSweep, StrikeVariant, WeaponFamily};

/// The sweep of `family`'s `variant`.
#[must_use]
pub const fn blade_sweep(family: WeaponFamily, variant: StrikeVariant) -> BladeSweep {
    use StrikeVariant::{Finisher, First, Jumping, Running, Second};
    use WeaponFamily::{Bow, Dagger, Mace, Spear, Staff, Sword, TwoHanded, Unarmed};
    match (family, variant) {
        // Unarmed_Jab
        (Unarmed, First) => BladeSweep::new(77, 10, 139, 142),
        // Unarmed_Cross
        (Unarmed, Second) => BladeSweep::new(77, 15, 138, 139),
        // Unarmed_Hook
        (Unarmed, Finisher) => BladeSweep::new(57, 54, 138, 145),
        // Unarmed_Run_Strike
        (Unarmed, Running) => BladeSweep::new(26, 12, 119, 146),
        // Unarmed_Jump_Strike
        (Unarmed, Jumping) => BladeSweep::new(73, 25, 97, 163),
        // Sword_Regular_A
        (Sword, First) => BladeSweep::new(125, 39, 50, 221),
        // Sword_Regular_B
        (Sword, Second) => BladeSweep::new(128, 74, 125, 188),
        // Sword_Regular_C
        (Sword, Finisher) => BladeSweep::new(143, 24, 35, 243),
        // Sword_Run_Strike
        (Sword, Running) => BladeSweep::new(125, 52, 75, 226),
        // Sword_Jump_Strike
        (Sword, Jumping) => BladeSweep::new(126, 42, 36, 229),
        // Mace_Swing_A
        (Mace, First) => BladeSweep::new(103, 33, 59, 211),
        // Mace_Swing_B
        (Mace, Second) => BladeSweep::new(100, 57, 102, 178),
        // Mace_Swing_C
        (Mace, Finisher) => BladeSweep::new(108, 16, 54, 227),
        // Mace_Run_Strike
        (Mace, Running) => BladeSweep::new(105, 30, 70, 213),
        // Mace_Jump_Strike
        (Mace, Jumping) => BladeSweep::new(100, 16, 28, 224),
        // Dagger_Stab_R
        (Dagger, First) => BladeSweep::new(106, 22, 119, 122),
        // Dagger_Slash_L
        (Dagger, Second) => BladeSweep::new(85, 65, 74, 174),
        // Dagger_Sinister
        (Dagger, Finisher) => BladeSweep::new(100, 24, 121, 123),
        // Dagger_Run_Strike
        (Dagger, Running) => BladeSweep::new(102, 26, 112, 117),
        // Dagger_Jump_Strike
        (Dagger, Jumping) => BladeSweep::new(86, 27, 54, 203),
        // Staff_Strike_A
        (Staff, First) => BladeSweep::new(162, 10, 156, 162),
        // Staff_Strike_B
        (Staff, Second) => BladeSweep::new(79, 87, 24, 206),
        // Staff_Strike_C
        (Staff, Finisher) => BladeSweep::new(154, 10, 30, 238),
        // Staff_Run_Strike
        (Staff, Running) => BladeSweep::new(157, 83, 115, 208),
        // Staff_Jump_Strike
        (Staff, Jumping) => BladeSweep::new(156, 64, -6, 243),
        // Spear_Thrust_A
        (Spear, First) => BladeSweep::new(192, 4, 112, 125),
        // Spear_Thrust_A
        (Spear, Second) => BladeSweep::new(192, 4, 112, 125),
        // Spear_Thrust_B
        (Spear, Finisher) => BladeSweep::new(212, 7, 126, 154),
        // Spear_Run_Strike
        (Spear, Running) => BladeSweep::new(176, 8, 124, 150),
        // Spear_Jump_Strike
        (Spear, Jumping) => BladeSweep::new(122, 7, -17, 94),
        // Bow_Bash_A
        (Bow, First) => BladeSweep::new(91, 61, 179, 200),
        // Bow_Bash_A
        (Bow, Second) => BladeSweep::new(91, 61, 179, 200),
        // Bow_Bash_B
        (Bow, Finisher) => BladeSweep::new(78, 72, 181, 200),
        // Bow_Run_Strike
        (Bow, Running) => BladeSweep::new(84, 56, 59, 207),
        // Bow_Jump_Strike
        (Bow, Jumping) => BladeSweep::new(86, 18, 31, 101),
        // TwoHand_Swing_A
        (TwoHanded, First) => BladeSweep::new(155, 29, 3, 256),
        // TwoHand_Swing_B
        (TwoHanded, Second) => BladeSweep::new(163, 81, 103, 143),
        // TwoHand_Swing_C
        (TwoHanded, Finisher) => BladeSweep::new(170, 14, -4, 282),
        // TwoHand_Sword_Run_Strike
        (TwoHanded, Running) => BladeSweep::new(188, 86, 91, 218),
        // TwoHand_Jump_Strike
        (TwoHanded, Jumping) => BladeSweep::new(156, 18, -18, 279),
    }
}
