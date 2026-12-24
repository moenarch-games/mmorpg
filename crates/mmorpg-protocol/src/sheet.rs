//! Sheets (#544): the parts of a player projection that rarely change, sent only until the
//! client acknowledges them (docs/PROTOCOL.md).
//!
//! A sheet's revision is a hash of its encoded bytes, so equal contents always share a
//! revision, on any host. A projection carries a sheet only while the client's acknowledged
//! revision differs from the current one; the client echoes the revisions it holds in its
//! command datagrams ([`encode_acknowledged_command`]).

use std::borrow::Cow;

use mmorpg_core::{
    AbilityId, AppearanceView, AuraKind, AuraView, Cooldown, EntityRef, Equipment, Face,
    FacialHair, HairColour, HairStyle, Inventory, LootView, MAX_AURAS, MAX_COOLDOWNS, PlayerLook,
    QuestSheet, SheetStamp, SheetStamps, ZoneSnapshot, ability_by_id,
};

use crate::ProtocolError;
use crate::inventory::{
    EQUIPMENT_RECORD_BYTES, INVENTORY_RECORD_BYTES, decode_equipment, decode_inventory,
    encode_equipment, encode_inventory,
};
use crate::wire::{
    ENTITY_REF_BYTES, decode_entity_ref, decode_u8_count, encode_entity_ref, encode_u8_count,
    ensure_fully_consumed, read_bool, read_u8, take,
};

/// The sheets in wire order; a projection's sheet mask has bit `index` for each one it carries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Sheet {
    /// Inventory revision, bag, equipment and its stat totals.
    Inventory,
    /// Quest log, turned-in quests and NPC markers.
    Quests,
    /// The selected corpse's loot, or none.
    Loot,
    /// The viewer's cooldowns and auras and its target's auras.
    Abilities,
    /// The viewer's party roster or pending invite (#404).
    Party,
    /// The viewer's copy of the boss loot pool, or none (#404).
    DepthsLoot,
    /// The zone's doors, its pieces that are not intact and the night raid's signal, if near
    /// (#158, #305, #530, #882).
    World,
    /// The viewer's unlocked waystones (#145, #882) and discovered areas (#916, #983), its
    /// recorded rares (#1388) and the limited vendor offers bought from this period (#1589).
    Waystones,
    /// The public looks of the projected players, the viewer's among them (#1371): sent when a
    /// look changes or a player comes into view, never every tick.
    Looks,
    /// The face detail of the viewer and its nearest players (#1372, `MAX_FACE_DETAILS`): sent
    /// like the looks, for each nearby look whose detail is not the default.
    Faces,
}

impl Sheet {
    pub(crate) const ALL: [Self; SHEET_COUNT] = [
        Self::Inventory,
        Self::Quests,
        Self::Loot,
        Self::Abilities,
        Self::Party,
        Self::DepthsLoot,
        Self::World,
        Self::Waystones,
        Self::Looks,
        Self::Faces,
    ];

    /// The slot of a sheet the core stamps (#1056), in [`SheetStamps`] field order.
    pub(crate) const fn stamp_slot(self) -> Option<usize> {
        match self {
            Self::Inventory => Some(0),
            Self::Quests => Some(1),
            Self::World => Some(2),
            Self::Waystones => Some(3),
            Self::Loot
            | Self::Abilities
            | Self::Party
            | Self::DepthsLoot
            | Self::Looks
            | Self::Faces => None,
        }
    }

    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

pub(crate) const SHEET_COUNT: usize = 10;
// The projection's sheet mask and the acknowledgement's held mask are `u16` (#897).
const _: () = assert!(SHEET_COUNT <= 16);

/// The most an acknowledgement echoes: the `u16` held mask and a `u32` revision per sheet.
pub const SHEET_REVISIONS_BYTES: usize = 2 + SHEET_COUNT * 4;

/// Inventory revision (`u64`), bag, equipment and four `u16` stat totals.
const MAX_INVENTORY_SHEET_BYTES: usize =
    8 + INVENTORY_RECORD_BYTES + EQUIPMENT_RECORD_BYTES + 4 * 2;
/// Presence byte, then the claim and rewards.
const MAX_LOOT_SHEET_BYTES: usize = 1 + crate::loot::MAX_LOOT_SHEET_BYTES;
/// Ability ID (`u32`) and the `u16` tick it ends.
const COOLDOWN_RECORD_BYTES: usize = 4 + 2;
/// Ability ID (`u32`), aura kind, the `u16` tick it ends and amount.
const AURA_RECORD_BYTES: usize = 4 + 1 + 2 + 2;
/// The target the target auras belong to, then the cooldown, aura and target aura lists.
const MAX_ABILITY_SHEET_BYTES: usize = ENTITY_REF_BYTES
    + 1
    + MAX_COOLDOWNS * COOLDOWN_RECORD_BYTES
    + 2 * (1 + MAX_AURAS * AURA_RECORD_BYTES);
/// The bag, corpse loot, ability and boss loot sheets at their largest; a tick without events or
/// chat carries them all at once.
pub(crate) const MAX_OTHER_SHEETS_BYTES: usize = MAX_INVENTORY_SHEET_BYTES
    + MAX_LOOT_SHEET_BYTES
    + MAX_ABILITY_SHEET_BYTES
    + crate::depths::MAX_DEPTHS_LOOT_SHEET_BYTES;
/// The party sheet fits such a tick by itself (#882); the quest, world and waystone sheets are
/// bounded by the packet budget alone (#862, #882):
/// each fits what a tick without events or chat leaves, so it goes out once no other sheet is
/// waiting beside it. Content whose fullest such sheet (every quest turned in, a full log and
/// every quest NPC marked; every door and piece listed beside the raid signal; every waystone
/// unlocked and area discovered) outgrows it fails to encode.
pub(crate) const MAX_BUDGETED_SHEET_BYTES: usize =
    crate::MAX_PLAYER_PROJECTION_BYTES - crate::projection::MAX_QUIET_TICK_BYTES;
// The quest sheet always holds a full log beside its three counts.
const _: () = assert!(
    MAX_BUDGETED_SHEET_BYTES >= 5 + mmorpg_core::MAX_QUEST_LOG * crate::quest::QUEST_ENTRY_BYTES
);
// A full party sheet waits for a tick with room for it alone.
const _: () = assert!(crate::party::MAX_PARTY_SHEET_BYTES <= MAX_BUDGETED_SHEET_BYTES);
// So does a full looks sheet (#1371), which reaches past every record a projection packs.
const _: () = assert!(MAX_LOOKS_SHEET_BYTES <= MAX_BUDGETED_SHEET_BYTES);

/// A look on the wire (#1371, #1373): player ID (`u32`), the hair byte (style in the low five
/// bits, colour in the high three), the facial hair byte (option in the low nibble, its own colour
/// in the high one, 0 following the hair), the four face codes two bits each, the four cosmetic
/// morphs to a byte and the skin tone byte (#1372), seen from afar.
const LOOK_RECORD_BYTES: usize = 4 + 3 + 4 + 1;
/// A face detail on the wire (#1372): player ID (`u32`), the iris code in the low nibble and the
/// age code in the high one, then the face controls and marks a byte each.
const FACE_RECORD_BYTES: usize = 4 + 1 + mmorpg_core::FACE_CONTROLS + mmorpg_core::MARKS;
const _: () = assert!(mmorpg_core::Iris::ALL.len() <= 16 && mmorpg_core::Age::ALL.len() <= 16);
/// The count byte and the detail of every player that carries one.
const MAX_FACES_SHEET_BYTES: usize = 1 + mmorpg_core::MAX_FACE_DETAILS * FACE_RECORD_BYTES;
// A full faces sheet fits a tick without events or chat, like the looks sheet.
const _: () = assert!(MAX_FACES_SHEET_BYTES <= MAX_BUDGETED_SHEET_BYTES);
// Every code fits its field.
const _: () = assert!(
    HairStyle::ALL.len() <= 32
        && HairColour::ALL.len() <= 8
        && FacialHair::ALL.len() <= 16
        && HairColour::ALL.len() < 16
);
const _: () = {
    let mut feature = 0;
    while feature < mmorpg_core::FACE_FEATURES {
        assert!(mmorpg_core::FaceFeature::ALL[feature].options().len() <= 4);
        feature += 1;
    }
};
/// The count byte and every look a projection lists.
const MAX_LOOKS_SHEET_BYTES: usize = 1 + mmorpg_core::MAX_PROJECTED_LOOKS * LOOK_RECORD_BYTES;
const _: () = assert!(mmorpg_core::MAX_PROJECTED_LOOKS >= crate::projection::MAX_WIRE_ENTITIES);

/// The sheet revisions a client holds, `0` for a sheet it has none of. A host sends a sheet
/// only while the client's revision differs from the current one.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct SheetRevisions([u32; SHEET_COUNT]);

impl SheetRevisions {
    pub(crate) const fn get(self, sheet: Sheet) -> u32 {
        self.0[sheet.index()]
    }

    pub(crate) fn set(&mut self, sheet: Sheet, revision: u32) {
        self.0[sheet.index()] = revision;
    }

    /// The held mask (`u16`, bit `index` for each sheet held), then each held sheet's
    /// revision in sheet order.
    pub(crate) fn encode(self, payload: &mut Vec<u8>) {
        let held = Sheet::ALL
            .into_iter()
            .filter(|sheet| self.get(*sheet) != 0)
            .fold(0_u16, |mask, sheet| mask | 1 << sheet.index());
        payload.extend_from_slice(&held.to_be_bytes());
        for sheet in Sheet::ALL {
            let revision = self.get(sheet);
            if revision != 0 {
                payload.extend_from_slice(&revision.to_be_bytes());
            }
        }
    }

    pub(crate) fn decode(payload: &[u8], offset: &mut usize) -> Result<Self, ProtocolError> {
        let held = u16::from_be_bytes(take(payload, offset)?);
        if u32::from(held) >> SHEET_COUNT != 0 {
            return Err(ProtocolError::new("unknown sheet in the acknowledgement"));
        }
        let mut revisions = Self::default();
        for sheet in Sheet::ALL {
            if held & (1 << sheet.index()) != 0 {
                let revision = u32::from_be_bytes(take(payload, offset)?);
                if revision == 0 {
                    return Err(ProtocolError::new("acknowledged sheet revision is 0"));
                }
                revisions.set(sheet, revision);
            }
        }
        Ok(revisions)
    }
}

/// FNV-1a over a sheet's bytes; `0` stays reserved for "none held".
pub(crate) fn revision(bytes: &[u8]) -> u32 {
    let hash = bytes.iter().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    });
    hash.max(1)
}

/// One player's last sheet encodings and their revisions, held by whoever publishes that
/// player's projections and dropped with the player; a cold cache encodes exactly as the
/// stateless [`crate::pack_snapshot_acknowledged`] does.
///
/// A publisher that projects with [`mmorpg_core::ZoneSimulation::project_for_publish`] and
/// [`Self::held`] keeps the bag, quest, world and waystone sheets by the core's stamps (#1056):
/// the core builds and this cache encodes one only when its stamp changed. Packing a plain
/// snapshot ([`crate::pack_snapshot_cached`]) reuses the bag sheet while the viewer, its
/// inventory revision and its bag and equipment all match the cached ones (#1007), so a
/// revision reused for different state (a replaced or restored character) still re-encodes.
#[derive(Debug, Default)]
pub struct SheetEncodingCache {
    inventory: Option<CachedInventorySheet>,
    /// The bag, quest, world and waystone sheets by [`Sheet::stamp_slot`].
    stamped: [Option<StampedSheet>; STAMPED_SHEETS],
    /// Inventory sheet encodings this cache performed.
    #[cfg(test)]
    pub(crate) inventory_encodes: usize,
    /// Stamped sheet encodings this cache performed.
    #[cfg(test)]
    pub(crate) stamped_encodes: usize,
}

/// The sheets the core stamps: the bag, quests, world and waystones.
const STAMPED_SHEETS: usize = 4;

/// A stamped sheet's encoding and the core stamp it was built from (#1056).
#[derive(Debug)]
struct StampedSheet {
    stamp: SheetStamp,
    bytes: Vec<u8>,
    revision: u32,
}

#[derive(Debug)]
struct CachedInventorySheet {
    viewer: mmorpg_core::PlayerId,
    inventory_revision: u64,
    inventory: Inventory,
    equipment: Equipment,
    bytes: Vec<u8>,
    revision: u32,
}

impl SheetEncodingCache {
    /// The stamps of the sheet encodings held, to pass to
    /// [`mmorpg_core::ZoneSimulation::project_for_publish`].
    #[must_use]
    pub fn held(&self) -> SheetStamps {
        let held = |slot: usize| self.stamped[slot].as_ref().map(|entry| entry.stamp);
        SheetStamps {
            bag: held(0),
            quests: held(1),
            world: held(2),
            waystones: held(3),
        }
    }

    fn inventory_sheet(
        &mut self,
        viewer: mmorpg_core::PlayerId,
        inventory_revision: u64,
        inventory: &Inventory,
        equipment: &Equipment,
    ) -> (Cow<'_, [u8]>, u32) {
        let fresh = self.inventory.as_ref().is_some_and(|cached| {
            cached.viewer == viewer
                && cached.inventory_revision == inventory_revision
                && cached.equipment == *equipment
                && cached.inventory == *inventory
        });
        if !fresh {
            self.inventory = None;
        }
        let cached = self.inventory.get_or_insert_with(|| {
            #[cfg(test)]
            {
                self.inventory_encodes += 1;
            }
            let bytes = encode_inventory_sheet(inventory_revision, inventory, equipment);
            CachedInventorySheet {
                viewer,
                inventory_revision,
                inventory: inventory.clone(),
                equipment: *equipment,
                revision: revision(&bytes),
                bytes,
            }
        });
        (Cow::Borrowed(&cached.bytes), cached.revision)
    }
}

/// A sheet's bytes and their revision.
pub(crate) type EncodedSheet<'c> = (Cow<'c, [u8]>, u32);

/// The core's sheet stamps for one publication (#1056): what each stamped sheet was built
/// from, and what the publisher held when it asked for the projection.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PublishStamps<'a> {
    pub(crate) current: &'a SheetStamps,
    pub(crate) held: &'a SheetStamps,
}

/// Each sheet's bytes at `snapshot.tick`; the bag and quest sheets are absent when the
/// projection has none to send. A budgeted sheet that outgrows its budget fails.
///
/// With `stamps`, a stamped sheet whose stamp matches the cached encoding's reuses it without
/// encoding or hashing, and a freshly encoded one replaces it (#1056); a sheet the core left
/// out must have its encoding cached. Without them only the bag reuses an equal encoding.
pub(crate) fn encode_sheets<'c>(
    snapshot: &ZoneSnapshot,
    stamps: Option<PublishStamps<'_>>,
    cache: &'c mut SheetEncodingCache,
) -> Result<[Option<EncodedSheet<'c>>; SHEET_COUNT], ProtocolError> {
    let hashed = |bytes: Vec<u8>| {
        let hash = revision(&bytes);
        (Cow::Owned(bytes), hash)
    };
    let Some(stamps) = stamps else {
        let mut sheets = [const { None }; SHEET_COUNT];
        for sheet in Sheet::ALL {
            if sheet != Sheet::Inventory {
                sheets[sheet.index()] = encode_sheet(sheet, snapshot)?.map(hashed);
            }
        }
        // Checked like `encode_sheet` does, before the cache is touched.
        let bag = bag(snapshot)?;
        sheets[Sheet::Inventory.index()] = bag.map(|(inventory, equipment)| {
            cache.inventory_sheet(
                snapshot.viewer_id,
                snapshot.inventory_revision,
                inventory,
                equipment,
            )
        });
        return Ok(sheets);
    };
    let mut fresh: [Option<Vec<u8>>; SHEET_COUNT] = [const { None }; SHEET_COUNT];
    for sheet in Sheet::ALL {
        let Some(slot) = sheet.stamp_slot() else {
            fresh[sheet.index()] = encode_sheet(sheet, snapshot)?;
            continue;
        };
        let current = stamp(stamps.current, slot);
        let cached = cache.stamped[slot]
            .as_ref()
            .is_some_and(|entry| Some(entry.stamp) == current);
        if cached {
            continue;
        }
        if current.is_some() && current == stamp(stamps.held, slot) {
            return Err(ProtocolError::new(
                "the projection left out a sheet whose encoding is not cached",
            ));
        }
        let bytes = encode_sheet(sheet, snapshot)?;
        match (current, bytes) {
            (Some(stamp), Some(bytes)) => {
                #[cfg(test)]
                {
                    cache.stamped_encodes += 1;
                }
                cache.stamped[slot] = Some(StampedSheet {
                    stamp,
                    revision: revision(&bytes),
                    bytes,
                });
            }
            (_, bytes) => {
                cache.stamped[slot] = None;
                fresh[sheet.index()] = bytes;
            }
        }
    }
    let cache: &'c SheetEncodingCache = cache;
    let mut sheets = [const { None }; SHEET_COUNT];
    for (sheet, bytes) in Sheet::ALL.into_iter().zip(fresh) {
        sheets[sheet.index()] = match (bytes, sheet.stamp_slot()) {
            (Some(bytes), _) => Some(hashed(bytes)),
            (None, Some(slot)) => cache.stamped[slot]
                .as_ref()
                .map(|entry| (Cow::Borrowed(entry.bytes.as_slice()), entry.revision)),
            (None, None) => None,
        };
    }
    Ok(sheets)
}

/// The projection's bag and equipment, present together or not at all.
fn bag(snapshot: &ZoneSnapshot) -> Result<Option<(&Inventory, &Equipment)>, ProtocolError> {
    match (&snapshot.inventory, &snapshot.equipment) {
        (Some(inventory), Some(equipment)) => Ok(Some((inventory, equipment))),
        (None, None) => Ok(None),
        _ => Err(ProtocolError::new(
            "the bag sheet needs both the bag and the equipment",
        )),
    }
}

/// One sheet's freshly encoded bytes; `None` for a bag, quest, party or boss loot sheet the
/// projection has none of.
fn encode_sheet(sheet: Sheet, snapshot: &ZoneSnapshot) -> Result<Option<Vec<u8>>, ProtocolError> {
    let budgeted = |bytes: Vec<u8>| {
        if bytes.len() > MAX_BUDGETED_SHEET_BYTES {
            return Err(ProtocolError::new(
                "a world or waystone sheet exceeds its packet budget",
            ));
        }
        Ok(Some(bytes))
    };
    match sheet {
        Sheet::Inventory => Ok(bag(snapshot)?.map(|(inventory, equipment)| {
            encode_inventory_sheet(snapshot.inventory_revision, inventory, equipment)
        })),
        Sheet::Quests => match &snapshot.quests {
            Some(quests) => {
                let mut bytes = Vec::new();
                crate::quest::encode_sheet(&mut bytes, quests)?;
                Ok(Some(bytes))
            }
            None => Ok(None),
        },
        Sheet::Loot => {
            let mut loot = vec![u8::from(snapshot.loot.is_some())];
            if let Some(view) = snapshot.loot {
                crate::loot::encode_claim(&mut loot, view.claim);
                crate::loot::encode_rewards(&mut loot, view.rewards);
            }
            Ok(Some(loot))
        }
        Sheet::Abilities => {
            let mut abilities = Vec::new();
            encode_entity_ref(&mut abilities, snapshot.viewer.target);
            abilities.push(encode_u8_count(
                snapshot.cooldowns.len(),
                MAX_COOLDOWNS,
                "player projection has too many cooldowns",
            )?);
            let now = tick_bits(snapshot.tick);
            for cooldown in &snapshot.cooldowns {
                abilities.extend_from_slice(&cooldown.ability.get().to_be_bytes());
                abilities.extend_from_slice(&now.wrapping_add(cooldown.remaining).to_be_bytes());
            }
            encode_auras(&mut abilities, now, &snapshot.auras)?;
            encode_auras(&mut abilities, now, &snapshot.target_detail.auras)?;
            Ok(Some(abilities))
        }
        Sheet::Party => snapshot
            .party
            .as_ref()
            .map(crate::party::encode_party_state)
            .transpose(),
        Sheet::DepthsLoot => snapshot
            .depths_loot
            .as_ref()
            .map(crate::depths::encode_loot_sheet)
            .transpose(),
        Sheet::World => {
            let mut world = Vec::new();
            crate::wire::encode_doors(&mut world, &snapshot.doors)?;
            crate::wire::encode_piece_views(&mut world, &snapshot.pieces)?;
            crate::raid::encode_view(&mut world, snapshot.raid.as_ref())?;
            crate::wire::encode_u32_set(
                &mut world,
                &snapshot.depleted_veins.iter().copied().collect(),
                "too many spent veins",
            )?;
            crate::wire::encode_shrine_views(&mut world, &snapshot.seals, &snapshot.wards)?;
            budgeted(world)
        }
        Sheet::Waystones => {
            let mut waystones = Vec::new();
            crate::wire::encode_waystones(&mut waystones, &snapshot.viewer.waystones)?;
            crate::wire::encode_discoveries(&mut waystones, &snapshot.viewer.discoveries)?;
            crate::wire::encode_rares(&mut waystones, &snapshot.viewer.rares)?;
            crate::wire::encode_vendor_limits(&mut waystones, &snapshot.viewer.vendor_limits)?;
            budgeted(waystones)
        }
        // Absent without a classed player in view, like the party sheet.
        Sheet::Looks if snapshot.looks.is_empty() => Ok(None),
        Sheet::Looks => encode_looks(&snapshot.looks).map(Some),
        // Absent with the looks; present, even empty, beside them, so a client never keeps a
        // detail that reverted to the default.
        Sheet::Faces if snapshot.looks.is_empty() => Ok(None),
        Sheet::Faces => encode_faces(&snapshot.looks).map(Some),
    }
}

/// A stamped sheet's stamp by [`Sheet::stamp_slot`].
const fn stamp(stamps: &SheetStamps, slot: usize) -> Option<SheetStamp> {
    match slot {
        0 => stamps.bag,
        1 => stamps.quests,
        2 => stamps.world,
        _ => stamps.waystones,
    }
}

fn encode_inventory_sheet(revision: u64, inventory: &Inventory, equipment: &Equipment) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(MAX_INVENTORY_SHEET_BYTES);
    bytes.extend_from_slice(&revision.to_be_bytes());
    encode_inventory(&mut bytes, inventory);
    encode_equipment(&mut bytes, equipment);
    let totals = equipment.totals();
    for total in [
        totals.stamina,
        totals.strength,
        totals.agility,
        totals.intellect,
    ] {
        bytes.extend_from_slice(&total.to_be_bytes());
    }
    bytes
}

/// Timers travel as the low 16 bits of the tick they end, so a sheet stays unchanged while
/// they run down; every timer is shorter than 2^16 ticks.
const fn tick_bits(tick: u64) -> u16 {
    let bytes = tick.to_be_bytes();
    u16::from_be_bytes([bytes[6], bytes[7]])
}

fn encode_auras(payload: &mut Vec<u8>, now: u16, auras: &[AuraView]) -> Result<(), ProtocolError> {
    payload.push(encode_u8_count(
        auras.len(),
        MAX_AURAS,
        "player projection has too many auras",
    )?);
    for aura in auras {
        payload.extend_from_slice(&aura.ability.get().to_be_bytes());
        payload.push(aura.kind.code());
        payload.extend_from_slice(&now.wrapping_add(aura.remaining).to_be_bytes());
        payload.extend_from_slice(&aura.amount.to_be_bytes());
    }
    Ok(())
}

/// Reads one sheet's bytes from a projection, validating them on the way.
pub(crate) fn read_sheet<'a>(
    sheet: Sheet,
    payload: &'a [u8],
    offset: &mut usize,
    tick: u64,
) -> Result<&'a [u8], ProtocolError> {
    let start = *offset;
    match sheet {
        Sheet::Inventory => {
            read_inventory_sheet(payload, offset)?;
        }
        Sheet::Quests => {
            crate::quest::decode_sheet(payload, offset)?;
        }
        Sheet::Loot => {
            read_loot_sheet(payload, offset)?;
        }
        Sheet::Abilities => {
            read_ability_sheet(payload, offset, tick, tick)?;
        }
        Sheet::Party => {
            crate::party::decode_state(payload, offset)?;
        }
        Sheet::DepthsLoot => {
            crate::depths::read_loot_sheet(payload, offset)?;
        }
        Sheet::World => {
            read_world_sheet(payload, offset)?;
        }
        Sheet::Waystones => {
            crate::wire::decode_waystones(payload, offset)?;
            crate::wire::decode_discoveries(payload, offset)?;
            crate::wire::decode_rares(payload, offset)?;
            crate::wire::decode_vendor_limits(payload, offset)?;
        }
        Sheet::Looks => {
            read_looks(payload, offset)?;
        }
        Sheet::Faces => {
            read_faces(payload, offset)?;
        }
    }
    Ok(&payload[start..*offset])
}

/// The looks sheet (#1371): a count, then each look in ascending player ID; see
/// [`LOOK_RECORD_BYTES`].
fn encode_looks(looks: &[PlayerLook]) -> Result<Vec<u8>, ProtocolError> {
    let mut bytes = Vec::with_capacity(1 + looks.len() * LOOK_RECORD_BYTES);
    bytes.push(encode_u8_count(
        looks.len(),
        mmorpg_core::MAX_PROJECTED_LOOKS,
        "player projection has too many looks",
    )?);
    let mut last = None;
    for PlayerLook { player, look } in looks {
        if last.is_some_and(|last| last >= *player) {
            return Err(ProtocolError::new("looks are not in player order"));
        }
        last = Some(*player);
        bytes.extend_from_slice(&player.to_be_bytes());
        bytes.push(look.hair.code() | look.hair_colour.code() << 5);
        bytes.push(
            look.facial_hair.code() | HairColour::optional_code(look.facial_hair_colour) << 4,
        );
        let [face, eyes, nose, mouth] = look.face.codes();
        bytes.push(face | eyes << 2 | nose << 4 | mouth << 6);
        bytes.extend_from_slice(&look.morphs);
        bytes.push(look.skin_tone);
    }
    Ok(bytes)
}

/// The faces sheet (#1372): a count, then the detail of each look in `looks` (ascending player ID)
/// whose detail is not the default; see [`FACE_RECORD_BYTES`]. The core keeps the detail of its
/// nearest players only (`mmorpg_core::MAX_FACE_DETAILS`).
fn encode_faces(looks: &[PlayerLook]) -> Result<Vec<u8>, ProtocolError> {
    let detailed: Vec<&PlayerLook> = looks
        .iter()
        .filter(|look| look.look.detail != mmorpg_core::FaceDetail::DEFAULT)
        .collect();
    let mut bytes = Vec::with_capacity(1 + detailed.len() * FACE_RECORD_BYTES);
    bytes.push(encode_u8_count(
        detailed.len(),
        mmorpg_core::MAX_FACE_DETAILS,
        "player projection has too many face details",
    )?);
    for PlayerLook { player, look } in detailed {
        let detail = &look.detail;
        bytes.extend_from_slice(&player.to_be_bytes());
        bytes.push(detail.iris.code() | detail.age.code() << 4);
        bytes.extend_from_slice(&detail.controls);
        bytes.extend_from_slice(&detail.marks);
    }
    Ok(bytes)
}

/// A face detail of the faces sheet: the player and its detail.
type PlayerFace = (u32, mmorpg_core::FaceDetail);

fn read_faces(payload: &[u8], offset: &mut usize) -> Result<Vec<PlayerFace>, ProtocolError> {
    let count = decode_u8_count(
        payload,
        offset,
        mmorpg_core::MAX_FACE_DETAILS,
        "snapshot has too many face details",
    )?;
    let unknown = || ProtocolError::new("face detail option is unknown");
    let mut faces: Vec<PlayerFace> = Vec::with_capacity(count);
    for _ in 0..count {
        let player = u32::from_be_bytes(take(payload, offset)?);
        if faces.last().is_some_and(|(last, _)| *last >= player) {
            return Err(ProtocolError::new("face details are not in player order"));
        }
        let codes = read_u8(payload, offset)?;
        let detail = mmorpg_core::FaceDetail {
            iris: mmorpg_core::Iris::from_code(codes & 0x0f).ok_or_else(unknown)?,
            age: mmorpg_core::Age::from_code(codes >> 4).ok_or_else(unknown)?,
            controls: take(payload, offset)?,
            marks: take(payload, offset)?,
        };
        faces.push((player, detail));
    }
    Ok(faces)
}

/// The faces sheet's details laid onto `looks` (#1372): a detail whose player has no look (a sheet
/// held from before the player left) is dropped; a look without one keeps the default.
pub(crate) fn apply_faces_sheet(
    bytes: &[u8],
    looks: &mut [PlayerLook],
) -> Result<(), ProtocolError> {
    let mut offset = 0;
    let faces = read_faces(bytes, &mut offset)?;
    ensure_fully_consumed(bytes, offset)?;
    for (player, detail) in faces {
        if let Ok(at) = looks.binary_search_by_key(&player, |look| look.player) {
            looks[at].look.detail = detail;
        }
    }
    Ok(())
}

fn read_looks(payload: &[u8], offset: &mut usize) -> Result<Vec<PlayerLook>, ProtocolError> {
    let count = decode_u8_count(
        payload,
        offset,
        mmorpg_core::MAX_PROJECTED_LOOKS,
        "snapshot has too many looks",
    )?;
    let unknown = || ProtocolError::new("look option is unknown");
    let mut looks: Vec<PlayerLook> = Vec::with_capacity(count);
    for _ in 0..count {
        let player = u32::from_be_bytes(take(payload, offset)?);
        if looks.last().is_some_and(|last| last.player >= player) {
            return Err(ProtocolError::new("looks are not in player order"));
        }
        let hair = read_u8(payload, offset)?;
        let facial = read_u8(payload, offset)?;
        let face = read_u8(payload, offset)?;
        let morphs: [u8; 4] = take(payload, offset)?;
        let skin_tone = read_u8(payload, offset)?;
        let look = AppearanceView {
            hair: HairStyle::from_code(hair & 0x1f).ok_or_else(unknown)?,
            hair_colour: HairColour::from_code(hair >> 5).ok_or_else(unknown)?,
            facial_hair: FacialHair::from_code(facial & 0x0f).ok_or_else(unknown)?,
            facial_hair_colour: HairColour::from_optional_code(facial >> 4).ok_or_else(unknown)?,
            face: Face::from_codes([face & 3, face >> 2 & 3, face >> 4 & 3, face >> 6])
                .map_err(|_| unknown())?,
            morphs,
            skin_tone,
            detail: mmorpg_core::FaceDetail::DEFAULT,
        };
        looks.push(PlayerLook { player, look });
    }
    Ok(looks)
}

pub(crate) fn decode_looks_sheet(bytes: &[u8]) -> Result<Vec<PlayerLook>, ProtocolError> {
    let mut offset = 0;
    let looks = read_looks(bytes, &mut offset)?;
    ensure_fully_consumed(bytes, offset)?;
    Ok(looks)
}

/// The bag sheet: inventory revision, bag and equipment.
pub(crate) fn decode_inventory_sheet(
    bytes: &[u8],
) -> Result<(u64, Inventory, Equipment), ProtocolError> {
    let mut offset = 0;
    let sheet = read_inventory_sheet(bytes, &mut offset)?;
    ensure_fully_consumed(bytes, offset)?;
    Ok(sheet)
}

fn read_inventory_sheet(
    payload: &[u8],
    offset: &mut usize,
) -> Result<(u64, Inventory, Equipment), ProtocolError> {
    let revision = u64::from_be_bytes(take(payload, offset)?);
    if revision == 0 {
        return Err(ProtocolError::new("inventory revision must be nonzero"));
    }
    let inventory = decode_inventory(payload, offset)?;
    let equipment = decode_equipment(payload, offset)?;
    let totals = equipment.totals();
    let mut wire = [0_u16; 4];
    for total in &mut wire {
        *total = u16::from_be_bytes(take(payload, offset)?);
    }
    if wire
        != [
            totals.stamina,
            totals.strength,
            totals.agility,
            totals.intellect,
        ]
    {
        return Err(ProtocolError::new("stat totals do not match the equipment"));
    }
    Ok((revision, inventory, equipment))
}

/// The world sheet: doors, pieces that are not intact, the raid signal, the spent ore veins
/// (#917) and the shrine's seals and wards (#1019).
pub(crate) type WorldSheet = (
    Vec<mmorpg_core::DoorView>,
    Vec<mmorpg_core::PieceView>,
    Option<mmorpg_core::RaidView>,
    Vec<u32>,
    (Vec<mmorpg_core::SealView>, Vec<mmorpg_core::WardView>),
);

pub(crate) fn decode_world_sheet(bytes: &[u8]) -> Result<WorldSheet, ProtocolError> {
    let mut offset = 0;
    let sheet = read_world_sheet(bytes, &mut offset)?;
    ensure_fully_consumed(bytes, offset)?;
    Ok(sheet)
}

fn read_world_sheet(payload: &[u8], offset: &mut usize) -> Result<WorldSheet, ProtocolError> {
    Ok((
        crate::wire::decode_doors(payload, offset)?,
        crate::wire::decode_piece_views(payload, offset)?,
        crate::raid::decode_view(payload, offset)?,
        crate::wire::decode_u32_set(payload, offset, "spent veins are malformed")?
            .into_iter()
            .collect(),
        crate::wire::decode_shrine_views(payload, offset)?,
    ))
}

/// The waystone sheet: unlocked waystones, then discovered areas (#983), then the rares the
/// viewer recorded in its journal (#1388), then the limited vendor offers it or
/// everyone bought from this refill period (#1589).
pub(crate) type WaystoneSheet = (
    mmorpg_core::WaystoneSet,
    std::collections::BTreeSet<mmorpg_core::AreaId>,
    std::collections::BTreeSet<u32>,
    Vec<mmorpg_core::VendorLimitView>,
);

pub(crate) fn decode_waystone_sheet(bytes: &[u8]) -> Result<WaystoneSheet, ProtocolError> {
    let mut offset = 0;
    let sheet = (
        crate::wire::decode_waystones(bytes, &mut offset)?,
        crate::wire::decode_discoveries(bytes, &mut offset)?,
        crate::wire::decode_rares(bytes, &mut offset)?,
        crate::wire::decode_vendor_limits(bytes, &mut offset)?,
    );
    ensure_fully_consumed(bytes, offset)?;
    Ok(sheet)
}

pub(crate) fn decode_quest_sheet(bytes: &[u8]) -> Result<QuestSheet, ProtocolError> {
    let mut offset = 0;
    let sheet = crate::quest::decode_sheet(bytes, &mut offset)?;
    ensure_fully_consumed(bytes, offset)?;
    Ok(sheet)
}

pub(crate) fn decode_loot_sheet(bytes: &[u8]) -> Result<Option<LootView>, ProtocolError> {
    let mut offset = 0;
    let sheet = read_loot_sheet(bytes, &mut offset)?;
    ensure_fully_consumed(bytes, offset)?;
    Ok(sheet)
}

fn read_loot_sheet(payload: &[u8], offset: &mut usize) -> Result<Option<LootView>, ProtocolError> {
    if !read_bool(payload, offset)? {
        return Ok(None);
    }
    Ok(Some(LootView {
        claim: crate::loot::decode_claim(payload, offset)?,
        rewards: crate::loot::decode_rewards(payload, offset)?,
    }))
}

/// The ability sheet as of `tick`: timers received at `received` keep running down, and the
/// ones that ended are gone.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Abilities {
    /// The target the target auras belong to.
    pub(crate) target: Option<EntityRef>,
    pub(crate) cooldowns: Vec<Cooldown>,
    pub(crate) auras: Vec<AuraView>,
    pub(crate) target_auras: Vec<AuraView>,
}

pub(crate) fn decode_ability_sheet(
    bytes: &[u8],
    received: u64,
    tick: u64,
) -> Result<Abilities, ProtocolError> {
    let mut offset = 0;
    let sheet = read_ability_sheet(bytes, &mut offset, received, tick)?;
    ensure_fully_consumed(bytes, offset)?;
    Ok(sheet)
}

/// Ticks a timer ending at `end` still runs at `tick`, given it ran `0 < left <= limit` ticks
/// when received; `None` once it ended.
fn time_left(
    end: u16,
    received: u64,
    tick: u64,
    limit: u16,
    error: &'static str,
) -> Result<Option<u16>, ProtocolError> {
    let left = end.wrapping_sub(tick_bits(received));
    if left == 0 || left > limit {
        return Err(ProtocolError::new(error));
    }
    let elapsed = tick.saturating_sub(received);
    Ok(u64::from(left)
        .checked_sub(elapsed)
        .filter(|left| *left > 0)
        .and_then(|left| u16::try_from(left).ok()))
}

fn read_ability_sheet(
    payload: &[u8],
    offset: &mut usize,
    received: u64,
    tick: u64,
) -> Result<Abilities, ProtocolError> {
    let target = decode_entity_ref(payload, offset)?;
    let count = decode_u8_count(
        payload,
        offset,
        MAX_COOLDOWNS,
        "snapshot has too many cooldowns",
    )?;
    let mut cooldowns = Vec::with_capacity(count);
    let mut last: Option<AbilityId> = None;
    for _ in 0..count {
        let ability = AbilityId::new(u32::from_be_bytes(take(payload, offset)?));
        let end = u16::from_be_bytes(take(payload, offset)?);
        let catalog = ability_by_id(ability)
            .filter(|_| last.is_none_or(|last| last < ability))
            .ok_or_else(|| ProtocolError::new("cooldown record is inconsistent"))?;
        last = Some(ability);
        if let Some(remaining) = time_left(
            end,
            received,
            tick,
            catalog.cooldown,
            "cooldown record is inconsistent",
        )? {
            cooldowns.push(Cooldown { ability, remaining });
        }
    }
    let auras = read_auras(payload, offset, received, tick)?;
    let target_auras = read_auras(payload, offset, received, tick)?;
    if target.is_none() && !target_auras.is_empty() {
        return Err(ProtocolError::new("target detail needs a target"));
    }
    Ok(Abilities {
        target,
        cooldowns,
        auras,
        target_auras,
    })
}

/// Auras name catalog abilities with their aura kind and time left.
fn read_auras(
    payload: &[u8],
    offset: &mut usize,
    received: u64,
    tick: u64,
) -> Result<Vec<AuraView>, ProtocolError> {
    let count = decode_u8_count(payload, offset, MAX_AURAS, "snapshot has too many auras")?;
    let mut auras = Vec::with_capacity(count);
    for _ in 0..count {
        let ability = AbilityId::new(u32::from_be_bytes(take(payload, offset)?));
        let kind = AuraKind::from_code(read_u8(payload, offset)?);
        let end = u16::from_be_bytes(take(payload, offset)?);
        let amount = u16::from_be_bytes(take(payload, offset)?);
        let spec = ability_by_id(ability).and_then(|catalog| catalog.aura());
        let (Some(spec), Some(kind)) = (spec, kind) else {
            return Err(ProtocolError::new("aura record is inconsistent"));
        };
        if spec.kind != kind {
            return Err(ProtocolError::new("aura record is inconsistent"));
        }
        if let Some(remaining) = time_left(
            end,
            received,
            tick,
            spec.duration,
            "aura record is inconsistent",
        )? {
            auras.push(AuraView {
                ability,
                kind,
                remaining,
                amount,
            });
        }
    }
    Ok(auras)
}

/// `command` (plain or observed bytes from [`crate::encode_command`] or
/// [`crate::encode_observed_command`]) with the sheet revisions the client holds: the protocol
/// byte, the acknowledgement tag, the `u16` held mask and one `u32` revision per held sheet
/// (#897), then the command's tag and fields.
#[must_use]
pub fn encode_acknowledged_command(revisions: SheetRevisions, command: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(2 + SHEET_REVISIONS_BYTES + command.len());
    payload.extend_from_slice(&[
        crate::command::PROTOCOL_BYTE,
        crate::command::ACKNOWLEDGED_TAG,
    ]);
    revisions.encode(&mut payload);
    payload.extend_from_slice(command.get(1..).unwrap_or_default());
    payload
}
