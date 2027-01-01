//! Canonical snapshots an earlier release wrote (#1357, ADR 0015).
//!
//! A persistent world's checkpoint holds one canonical snapshot in the layout of the release
//! that wrote it, named by that layout's derived [`PROTOCOL_ID`] (ADR 0012). A release reads
//! its own layout and, for an upgrade at a stopped world's checkpoint boundary, the earlier
//! layouts listed in [`PREVIOUS_LAYOUTS`]: each entry decodes the bytes that release wrote
//! into the current shape. An ID neither names fails closed.
//!
//! A change to the canonical layout either keeps every listed layout decoding its committed
//! fixture (`fixtures/persistence/greyhaven-<id>/`) or retires the oldest entry with its
//! fixture; a world saved under a retired layout upgrades through an intermediate release.
//! Commands and player projections are never upgraded: a journal suffix replays only under
//! the release that wrote it, and clients run the world's release.

use mmorpg_core::{CanonicalZoneSnapshot, ZoneId};

use crate::{PROTOCOL_ID, ProtocolError};

/// How one canonical layout differs from the current one. Declared newest first, which the decoders
/// compare by: `layout < Layout::PreX` is every layout written since the change `X`.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Layout {
    Current,
    /// Before the aim apart from the heading (#2098): a fighter not at rest carried one look, which
    /// movement and fight commands both set. Its yaw is the heading, and the look is the aim of a
    /// fighter that was attacking; the rest reads as [`Layout::Current`] reads it.
    PreFightAim,
    /// Before the players' capsule trims (#1951): the snapshot closed with its pursuits. Each
    /// capsule starts low and grows into the room it finds; the rest reads as [`Layout::Current`]
    /// reads it.
    PreTrims,
    /// Before creatures gave up on targets they cannot reach (#1882): the snapshot closed with
    /// its foes, without the pursuits that follow them now. Every chase just begins and no spot is
    /// given up on; the rest reads as [`Layout::Current`] reads it.
    PrePursuits,
    /// Before creatures fought as foes (#1916): the snapshot closed with its fighters and their
    /// shots' tokens, without the foes that follow them now. Every creature stands at rest as a foe;
    /// the rest reads as [`Layout::Current`] reads it.
    PreFoes,
    /// Before the equipped fight weapon (#1908): a fighter not at rest carried the fight weapon
    /// it had taken in hand after where it looks (a `u8`, 255 for none). It is read past, since
    /// a fighter now holds what its equipped items say, and a fighter at rest but for it stays
    /// at rest; the rest reads as [`Layout::Current`] reads it. A queued intent that takes a
    /// weapon in hand, which only a sandbox fight in progress could hold and no world saves,
    /// names an input that no longer exists and is refused.
    PreEquippedWeapon,
    /// Before the fighter's skeleton (#1904): the snapshot closed with the pacing of the first
    /// fresh rules (#1896) instead of whole fighters and their shots' tokens. No fighter plays
    /// by those rules any more, so each stands at rest; the rest reads as [`Layout::Current`]
    /// reads it.
    PreSkeleton,
    /// Before the fresh fighting rules (#1896): the snapshot ended at its winded creatures,
    /// without fighters' pacing, and no intent or command was a fighting input; the rest reads
    /// as [`Layout::Current`] reads it.
    PreFight,
    /// Before winded creatures (#1770): the snapshot ended at its footings, without the
    /// creatures standing winded after a missed charge; the rest reads as [`Layout::Current`]
    /// reads it.
    PreWinded,
    /// Before footings (#1763): the snapshot ended at its action tails, every walk still; the
    /// rest reads as [`Layout::Current`] reads it.
    PreFooting,
    /// Before action tails (#1692): the snapshot ended at its running reactions, without the
    /// rolls and landings bodies were still drawn finishing; the rest reads as
    /// [`Layout::Current`] reads it.
    PreTrackTails,
    /// Before zone-owned hit reactions (#1627): the snapshot ended at its purchase counts,
    /// without running reactions; the rest reads as [`Layout::Current`] reads it.
    PreHitReactions,
    /// Before first-contact strikes (#1618): a pending basic strike carried no units struck;
    /// the rest reads as [`Layout::Current`] reads it.
    PreFirstContact,
    /// Before vendor stock limits (#1589): the snapshot ended at its smoke clouds, without
    /// purchase counts; the rest reads as [`Layout::PreFirstContact`] reads it.
    PreVendorLimits,
    /// Before Reset Character's cooldown (#1588): a player ended at its rares or its training
    /// session, ready to reset.
    PreResetCooldown,
    /// Before Reset Character (#1525): only the commands gained one; canonical bytes read as
    /// [`Layout::PreResetCooldown`] reads them.
    PreResetCharacter,
    PreEncounterClaim,
    PreApprenticeship,
    PreTraining,
    /// Before the face detail (#1372): a player's look ended at its facial hair.
    PreFaceDetail,
    /// Before the rare enemies' journal (#1388): a player's record ended at its look.
    PreRare,
    /// Before facial hair (#1373): a player's look ended at its face.
    PreFacialHair,
    /// Before the durable appearance (#1371): a player carried its physique alone.
    PreAppearance,
}

impl Layout {
    /// The layout whose decoder reads this one's bytes after its header.
    pub(crate) const fn decodes_as(self) -> Self {
        match self {
            Self::PreFightAim
            | Self::PreTrims
            | Self::PrePursuits
            | Self::PreFoes
            | Self::PreEquippedWeapon
            | Self::PreSkeleton
            | Self::PreFight
            | Self::PreWinded
            | Self::PreFooting
            | Self::PreTrackTails
            | Self::PreHitReactions => Self::Current,
            Self::PreVendorLimits => Self::PreFirstContact,
            Self::PreResetCharacter => Self::PreResetCooldown,
            other => other,
        }
    }

    pub(crate) const fn protocol_id(self) -> u32 {
        match self {
            Self::Current => PROTOCOL_ID,
            Self::PreFightAim => 0x0085_1bd1,
            Self::PreTrims => 0x000f_a530,
            Self::PrePursuits => 0x00d1_942c,
            Self::PreFoes => 0x006e_fc39,
            Self::PreEquippedWeapon => 0x0000_c942,
            Self::PreSkeleton => 0x00c1_59ec,
            Self::PreFight => 0x001c_c8f1,
            Self::PreWinded => 0x00dc_dff3,
            Self::PreFooting => 0x0033_4547,
            Self::PreTrackTails => 0x007d_0044,
            Self::PreHitReactions => 0x00d6_7487,
            Self::PreFirstContact => 0x00b8_7e12,
            Self::PreVendorLimits => 0x007d_5ec4,
            Self::PreResetCooldown => 0x00d9_5323,
            Self::PreResetCharacter => 0x0042_35a0,
            Self::PreEncounterClaim => 0x0003_8785,
            Self::PreApprenticeship => 0x00c7_6b3f,
            Self::PreTraining => 0x00fe4dd1,
            Self::PreFaceDetail => 0x0011_bed9,
            Self::PreRare => 0x009f_142a,
            Self::PreFacialHair => 0x00e2_05cd,
            Self::PreAppearance => 0x0036_5e56,
        }
    }
}

/// An earlier release's canonical layout this release still reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreviousLayout {
    /// The layout's derived protocol ID.
    pub protocol_id: u32,
    /// The change that left it, for diagnostics.
    pub left_by: &'static str,
    layout: Layout,
}

/// Every earlier canonical layout this release upgrades from, newest first.
pub const PREVIOUS_LAYOUTS: &[PreviousLayout] = &[
    // A bit of a foe's flags that was always 0 says that it is braced (#2145): every other byte is
    // as before, and no foe of a world saved then is braced.
    PreviousLayout {
        protocol_id: 0x00be_0d8d,
        left_by: "#2145 braced heavy foes",
        layout: Layout::Current,
    },
    PreviousLayout {
        protocol_id: Layout::PreFightAim.protocol_id(),
        left_by: "#2098 the aim apart from the heading",
        layout: Layout::PreFightAim,
    },
    PreviousLayout {
        protocol_id: Layout::PreTrims.protocol_id(),
        left_by: "#1951 saved capsule trims",
        layout: Layout::PreTrims,
    },
    // The events alone changed (#1912): the canonical layout before and after is the same.
    PreviousLayout {
        protocol_id: 0x006b_028f,
        left_by: "#1912 mutual impacts",
        layout: Layout::PreTrims,
    },
    PreviousLayout {
        protocol_id: Layout::PrePursuits.protocol_id(),
        left_by: "#1882 creatures giving up on targets",
        layout: Layout::PrePursuits,
    },
    PreviousLayout {
        protocol_id: Layout::PreFoes.protocol_id(),
        left_by: "#1916 creatures fighting as foes",
        layout: Layout::PreFoes,
    },
    PreviousLayout {
        protocol_id: Layout::PreEquippedWeapon.protocol_id(),
        left_by: "#1908 the equipped fight weapon",
        layout: Layout::PreEquippedWeapon,
    },
    PreviousLayout {
        protocol_id: Layout::PreSkeleton.protocol_id(),
        left_by: "#1904 fighters on their skeleton",
        layout: Layout::PreSkeleton,
    },
    PreviousLayout {
        protocol_id: Layout::PreFight.protocol_id(),
        left_by: "#1896 fresh fighting rules",
        layout: Layout::PreFight,
    },
    PreviousLayout {
        protocol_id: Layout::PreWinded.protocol_id(),
        left_by: "#1770 winded creatures",
        layout: Layout::PreWinded,
    },
    PreviousLayout {
        protocol_id: Layout::PreFooting.protocol_id(),
        left_by: "#1763 movement feel footings",
        layout: Layout::PreFooting,
    },
    PreviousLayout {
        protocol_id: Layout::PreTrackTails.protocol_id(),
        left_by: "#1692 action tails",
        layout: Layout::PreTrackTails,
    },
    PreviousLayout {
        protocol_id: Layout::PreHitReactions.protocol_id(),
        left_by: "#1627 zone-owned hit reactions",
        layout: Layout::PreHitReactions,
    },
    PreviousLayout {
        protocol_id: Layout::PreFirstContact.protocol_id(),
        left_by: "#1618 first-contact strikes",
        layout: Layout::PreFirstContact,
    },
    PreviousLayout {
        protocol_id: Layout::PreVendorLimits.protocol_id(),
        left_by: "#1589 vendor stock limits",
        layout: Layout::PreVendorLimits,
    },
    PreviousLayout {
        protocol_id: Layout::PreResetCooldown.protocol_id(),
        left_by: "#1588 Reset Character cooldown",
        layout: Layout::PreResetCooldown,
    },
    PreviousLayout {
        protocol_id: Layout::PreResetCharacter.protocol_id(),
        left_by: "#1525 Reset Character command",
        layout: Layout::PreResetCharacter,
    },
    PreviousLayout {
        protocol_id: Layout::PreEncounterClaim.protocol_id(),
        left_by: "#1513 ordinary PvE encounter classification",
        layout: Layout::PreEncounterClaim,
    },
    PreviousLayout {
        protocol_id: Layout::PreApprenticeship.protocol_id(),
        left_by: "#1251 trainer-taught abilities",
        layout: Layout::PreApprenticeship,
    },
    PreviousLayout {
        protocol_id: Layout::PreTraining.protocol_id(),
        left_by: "#1466 training yard",
        layout: Layout::PreTraining,
    },
    PreviousLayout {
        protocol_id: Layout::PreFaceDetail.protocol_id(),
        left_by: "#1372 face detail",
        layout: Layout::PreFaceDetail,
    },
    PreviousLayout {
        protocol_id: Layout::PreRare.protocol_id(),
        left_by: "#1388 rare enemies' journal",
        layout: Layout::PreRare,
    },
    PreviousLayout {
        protocol_id: Layout::PreFacialHair.protocol_id(),
        left_by: "#1373 facial hair",
        layout: Layout::PreFacialHair,
    },
    PreviousLayout {
        protocol_id: Layout::PreAppearance.protocol_id(),
        left_by: "#1371 durable appearance",
        layout: Layout::PreAppearance,
    },
];

/// What a canonical snapshot leads with, read without decoding the rest.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CanonicalHeader {
    pub protocol_id: u32,
    pub zone_id: ZoneId,
    pub tick: u64,
    pub content_revision: u64,
}

/// The header of a canonical snapshot any release wrote.
pub fn canonical_header(payload: &[u8]) -> Result<CanonicalHeader, ProtocolError> {
    let truncated = || ProtocolError::new("canonical snapshot header is truncated");
    let header: &[u8; 24] = payload
        .get(..24)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(truncated)?;
    if header[3] != crate::wire::CANONICAL_SNAPSHOT_SCOPE {
        return Err(ProtocolError::new("not a canonical snapshot"));
    }
    let word = |at: usize| {
        u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let long = |at: usize| u64::from_be_bytes(header[at..at + 8].try_into().unwrap_or_default());
    Ok(CanonicalHeader {
        protocol_id: u32::from_be_bytes([0, header[0], header[1], header[2]]),
        zone_id: ZoneId::new(word(4)),
        tick: long(8),
        content_revision: long(16),
    })
}

/// Whether this release reads canonical snapshots `protocol_id` wrote: its own, or a
/// [`PREVIOUS_LAYOUTS`] one.
#[must_use]
pub fn reads_canonical_layout(protocol_id: u32) -> bool {
    protocol_id == PROTOCOL_ID
        || PREVIOUS_LAYOUTS
            .iter()
            .any(|previous| previous.protocol_id == protocol_id)
}

/// A canonical snapshot this release or an earlier one ([`PREVIOUS_LAYOUTS`]) wrote, in the
/// current shape. Its content revision is the one it was written with: carrying it onto
/// changed content is `mmorpg_core`'s ([`mmorpg_core::ZoneSimulation::carried_from`]).
pub fn decode_upgradable_canonical_snapshot(
    payload: &[u8],
) -> Result<CanonicalZoneSnapshot, ProtocolError> {
    let header = canonical_header(payload)?;
    let layout = if header.protocol_id == PROTOCOL_ID {
        Layout::Current
    } else {
        PREVIOUS_LAYOUTS
            .iter()
            .find(|previous| previous.protocol_id == header.protocol_id)
            .map(|previous| previous.layout)
            .ok_or_else(|| unsupported(header.protocol_id))?
    };
    // Releases that share a layout still wrote IDs of their own.
    crate::canonical::decode_canonical_in(payload, layout, header.protocol_id)
}

fn unsupported(protocol_id: u32) -> ProtocolError {
    let known: Vec<String> = PREVIOUS_LAYOUTS
        .iter()
        .map(|previous| format!("{:06x} ({})", previous.protocol_id, previous.left_by))
        .collect();
    ProtocolError::new(format!(
        "this release (protocol {PROTOCOL_ID:06x}) cannot upgrade a world saved under protocol \
         {protocol_id:06x}; it upgrades from {}. Upgrade through an intermediate release, or \
         restore that release's backup",
        if known.is_empty() {
            "no earlier protocol".to_owned()
        } else {
            known.join(", ")
        }
    ))
}
