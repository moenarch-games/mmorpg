//! The page's per-tick projection frame (#1084).
//!
//! Before #1084 every ingested projection crossed to the page as one complete plain object built
//! through `serde-wasm-bindgen`: each visible unit an object with nested position, velocity and
//! flag objects, beside every projectile, piece of debris, trap, chat line and event, although the
//! page reads only the units and a few panel answers (the presenters read the rest from the
//! session's [`crate::projections::ProjectionStore`]). Now the page's view
//! ([`crate::wire::ProjectionPage`]) carries only the viewer's own state, its sheets and the
//! events its panels answer, and the units cross as one `Int32Array` of fixed-stride records laid
//! out here and read by `web/src/projected-units.ts`: the JS objects a tick materialises no longer
//! grow with the units projected (`page-frame` in `.performance/contract.json`).

use mmorpg_core as core;

use crate::wire::{
    EntityKind, EntityState, GreatWeapon, HitReaction, LoadKind, NamedWeapon, PostureView,
    Traversal, WeaponFamily,
};

/// Words in one unit record.
pub const UNIT_WORDS: usize = 15;

/// Word offsets within one unit record; `web/src/projected-units.ts` mirrors them.
pub mod word {
    /// Kind code: its index in `EntityKind::ALL` (0 player, 1 creature, 2 npc, 3 minion).
    pub const KIND: usize = 0;
    /// Entity id, a `u32` stored bit for bit.
    pub const ID: usize = 1;
    /// Appearance, a `u32` stored bit for bit.
    pub const APPEARANCE: usize = 2;
    /// Position x, y, z in units.
    pub const POSITION: usize = 3;
    /// Presentation velocity x, y, z in units per tick.
    pub const VELOCITY: usize = 6;
    pub const FACING: usize = 9;
    pub const LEVEL: usize = 10;
    pub const HEALTH_PERCENT: usize = 11;
    /// The boolean flags, as [`super::flag`] bits.
    pub const FLAGS: usize = 12;
    /// One byte each, 0 for none or 1 + the index in the wire enum's `ALL`: weapon family (bits
    /// 0–7), named weapon (8–15), great weapon (16–23) and carried load (24–31).
    pub const GEAR: usize = 13;
    /// Traversal index (bits 0–7) and posture index (8–15) in their wire enums' `ALL`, and the
    /// hit reaction (16–23, #1627): 0 for none, else 1 + its index in `ALL` times 32 plus the ticks
    /// since its blow.
    pub const POSE: usize = 14;
}

/// The bits of [`word::FLAGS`]; `web/src/projected-units.ts` mirrors them.
pub mod flag {
    pub const DEAD: i32 = 1;
    pub const IN_COMBAT: i32 = 1 << 1;
    pub const WEAPON_DRAWN: i32 = 1 << 2;
    pub const SHAPESHIFTED: i32 = 1 << 3;
    pub const HOSTILE: i32 = 1 << 4;
    pub const ATTACKABLE: i32 = 1 << 5;
    pub const TAPPED_BY_OTHER: i32 = 1 << 6;
    pub const EVADING: i32 = 1 << 7;
    pub const TARGETS_VIEWER: i32 = 1 << 8;
    pub const LOOTABLE: i32 = 1 << 9;
    pub const AIRBORNE: i32 = 1 << 10;
    pub const OFF_HAND: i32 = 1 << 11;
}

/// Reads one boolean flag of a unit.
type FlagRead = fn(&core::EntityFlags) -> bool;

/// The flag bits paired with their record fields, in bit order.
const FLAGS: [(i32, FlagRead); 12] = [
    (flag::DEAD, |flags| flags.dead),
    (flag::IN_COMBAT, |flags| flags.in_combat),
    (flag::WEAPON_DRAWN, |flags| flags.weapon_drawn),
    (flag::SHAPESHIFTED, |flags| flags.shapeshifted),
    (flag::HOSTILE, |flags| flags.hostile),
    (flag::ATTACKABLE, |flags| flags.attackable),
    (flag::TAPPED_BY_OTHER, |flags| flags.tapped_by_other),
    (flag::EVADING, |flags| flags.evading),
    (flag::TARGETS_VIEWER, |flags| flags.targets_viewer),
    (flag::LOOTABLE, |flags| flags.lootable),
    (flag::AIRBORNE, |flags| flags.airborne),
    (flag::OFF_HAND, |flags| flags.off_hand),
];

/// `value`'s index in `all`.
fn code<T: PartialEq>(all: &[T], value: &T) -> i32 {
    let index = all
        .iter()
        .position(|candidate| candidate == value)
        .unwrap_or(0);
    i32::try_from(index).unwrap_or(0)
}

/// 0 for none, otherwise 1 + `value`'s index in `all`.
fn optional_code<T: PartialEq>(all: &[T], value: Option<T>) -> i32 {
    value.map_or(0, |value| 1 + code(all, &value))
}

/// The entry of `all` a code names: index `code`, or with `optional` none for 0 and index
/// `code - 1` otherwise.
fn decode<T: Copy>(all: &[T], code: i32, optional: bool, what: &str) -> Result<Option<T>, String> {
    let index = if optional {
        match code {
            0 => return Ok(None),
            code => code - 1,
        }
    } else {
        code
    };
    usize::try_from(index)
        .ok()
        .and_then(|index| all.get(index).copied())
        .map(Some)
        .ok_or_else(|| format!("unit record: no {what} with code {code}"))
}

/// Appends `unit`'s record to `out`.
pub fn push_unit(unit: &core::EntitySnapshot, out: &mut Vec<i32>) {
    let flags = &unit.flags;
    let bits = FLAGS
        .iter()
        .filter(|(_, set)| set(flags))
        .fold(0, |bits, (bit, _)| bits | bit);
    let gear = optional_code(WeaponFamily::ALL, flags.weapon.map(WeaponFamily::from))
        | (optional_code(NamedWeapon::ALL, flags.named_weapon.map(NamedWeapon::from)) << 8)
        | (optional_code(GreatWeapon::ALL, flags.great_weapon.map(GreatWeapon::from)) << 16)
        | (optional_code(LoadKind::ALL, flags.load.map(LoadKind::from)) << 24);
    let reaction = flags.reaction.map_or(0, |view| {
        (code(HitReaction::ALL, &view.reaction.into()) + 1) * 32 + i32::from(view.elapsed)
    });
    let pose = code(Traversal::ALL, &flags.traversal.into())
        | (code(PostureView::ALL, &flags.posture.into()) << 8)
        | (reaction << 16);
    let [x, y, z] = unit.position;
    let [vx, vy, vz] = unit.velocity;
    out.extend_from_slice(&[
        code(EntityKind::ALL, &unit.kind.into()),
        unit.id.cast_signed(),
        unit.appearance.cast_signed(),
        x,
        y,
        z,
        i32::from(vx),
        i32::from(vy),
        i32::from(vz),
        i32::from(unit.facing),
        i32::from(unit.level),
        i32::from(unit.health_percent),
        bits,
        gear,
        pose,
    ]);
}

/// `units`' records, one after another.
#[must_use]
pub fn pack_units(units: &[core::EntitySnapshot]) -> Vec<i32> {
    let mut out = Vec::with_capacity(units.len() * UNIT_WORDS);
    for unit in units {
        push_unit(unit, &mut out);
    }
    out
}

/// The unit one record describes, for the rare page read of a whole record.
///
/// # Errors
///
/// When `record` is not one record or names no such kind, weapon, load or pose.
pub fn unpack_unit(record: &[i32]) -> Result<EntityState, String> {
    let record: &[i32; UNIT_WORDS] = record
        .try_into()
        .map_err(|_| format!("unit record: {} words, not {UNIT_WORDS}", record.len()))?;
    let narrow = |at: usize| {
        u8::try_from(record[at]).map_err(|_| format!("unit record: word {at} out of range"))
    };
    let tiny = |at: usize| {
        i8::try_from(record[at]).map_err(|_| format!("unit record: word {at} out of range"))
    };
    let byte = |word: i32, shift: u32| (word >> shift) & 0xff;
    let gear = record[word::GEAR];
    let pose = record[word::POSE];
    let bits = record[word::FLAGS];
    let set = |bit: i32| bits & bit != 0;
    Ok(EntityState {
        kind: decode(EntityKind::ALL, record[word::KIND], false, "kind")?
            .unwrap_or(EntityKind::Player),
        entity_id: record[word::ID].cast_unsigned(),
        appearance: record[word::APPEARANCE].cast_unsigned(),
        position: [
            record[word::POSITION],
            record[word::POSITION + 1],
            record[word::POSITION + 2],
        ],
        velocity: [
            tiny(word::VELOCITY)?,
            tiny(word::VELOCITY + 1)?,
            tiny(word::VELOCITY + 2)?,
        ],
        facing: u16::try_from(record[word::FACING])
            .map_err(|_| "unit record: facing out of range".to_owned())?,
        level: narrow(word::LEVEL)?,
        health_percent: narrow(word::HEALTH_PERCENT)?,
        flags: crate::wire::EntityFlags {
            dead: set(flag::DEAD),
            in_combat: set(flag::IN_COMBAT),
            weapon_drawn: set(flag::WEAPON_DRAWN),
            weapon: decode(WeaponFamily::ALL, byte(gear, 0), true, "weapon")?,
            named_weapon: decode(NamedWeapon::ALL, byte(gear, 8), true, "named weapon")?,
            great_weapon: decode(GreatWeapon::ALL, byte(gear, 16), true, "great weapon")?,
            shapeshifted: set(flag::SHAPESHIFTED),
            airborne: set(flag::AIRBORNE),
            off_hand: set(flag::OFF_HAND),
            load: decode(LoadKind::ALL, byte(gear, 24), true, "load")?,
            hostile: set(flag::HOSTILE),
            attackable: set(flag::ATTACKABLE),
            tapped_by_other: set(flag::TAPPED_BY_OTHER),
            evading: set(flag::EVADING),
            targets_viewer: set(flag::TARGETS_VIEWER),
            lootable: set(flag::LOOTABLE),
            traversal: decode(Traversal::ALL, byte(pose, 0), false, "traversal")?
                .unwrap_or(Traversal::Free),
            posture: decode(PostureView::ALL, byte(pose, 8), false, "posture")?
                .unwrap_or(PostureView::Free),
            reaction: decode(HitReaction::ALL, byte(pose, 16) / 32, true, "hit reaction")?.map(
                |reaction| crate::wire::ReactionState {
                    reaction,
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    elapsed: (byte(pose, 16) % 32) as u8,
                },
            ),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(kind: core::EntityKind, id: u32, flags: core::EntityFlags) -> core::EntitySnapshot {
        core::EntitySnapshot {
            kind,
            id,
            appearance: u32::MAX - 3,
            position: [-12_345, 678, i32::MIN + 1],
            velocity: [-128, 0, 127],
            facing: u16::MAX,
            level: 60,
            health_percent: 1,
            flags,
        }
    }

    #[test]
    fn every_field_survives_a_record() {
        let plain = core::EntityFlags::default();
        let mut decked = core::EntityFlags {
            dead: true,
            in_combat: true,
            weapon_drawn: true,
            weapon: WeaponFamily::ALL.last().copied().map(Into::into),
            named_weapon: NamedWeapon::ALL.last().copied().map(Into::into),
            great_weapon: GreatWeapon::ALL.last().copied().map(Into::into),
            shapeshifted: true,
            airborne: true,
            off_hand: true,
            load: LoadKind::ALL.last().copied().map(Into::into),
            hostile: true,
            attackable: true,
            tapped_by_other: true,
            evading: true,
            targets_viewer: true,
            lootable: true,
            ..plain
        };
        decked.traversal = (*Traversal::ALL.last().unwrap_or(&Traversal::Free)).into();
        decked.posture = (*PostureView::ALL.last().unwrap_or(&PostureView::Free)).into();
        let units = [
            unit(core::EntityKind::Player, 1, plain),
            unit(core::EntityKind::Minion, u32::MAX, decked),
        ];
        let words = pack_units(&units);
        assert_eq!(words.len(), units.len() * UNIT_WORDS);
        for (record, unit) in words.chunks(UNIT_WORDS).zip(&units) {
            let unpacked = unpack_unit(record).expect("a packed record unpacks");
            assert_eq!(core::EntitySnapshot::from(&unpacked), *unit);
        }
    }

    #[test]
    fn kind_codes_match_the_unit_layout() {
        for kind in EntityKind::ALL {
            assert_eq!(
                code(EntityKind::ALL, kind).cast_unsigned(),
                crate::unit_layout::kind_code((*kind).into())
            );
        }
    }

    #[test]
    fn a_malformed_record_is_refused() {
        assert!(unpack_unit(&[0; UNIT_WORDS - 1]).is_err());
        let mut record =
            pack_units(&[unit(core::EntityKind::Npc, 7, core::EntityFlags::default())]);
        record[word::KIND] = 99;
        assert!(unpack_unit(&record).is_err());
    }
}
