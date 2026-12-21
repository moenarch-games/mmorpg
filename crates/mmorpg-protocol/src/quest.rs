//! Quest records (#25): the canonical log and the self sheet's quest part.
//! The turned-in quests are a count and their IDs in ascending order, as many as content
//! defines (#862); entries are a quest ID and one progress byte per objective slot; the
//! sheet adds the viewer's NPC markers, as many as the packet budget holds (see
//! [`crate::sheet::MAX_BUDGETED_SHEET_BYTES`]). Quest and NPC IDs are `u32` (#882). Whether
//! content defines a quest is for core (recovery) and clients (catalog) to decide.

use std::collections::BTreeSet;

use mmorpg_core::{
    MAX_QUEST_LOG, MAX_QUEST_OBJECTIVES, NpcId, NpcMarker, QuestEntry, QuestId, QuestLog,
    QuestMarker, QuestSheet,
};

use crate::ProtocolError;
use crate::wire::{
    decode_quest, decode_u8_count, decode_u16_count, encode_u8_count, encode_u16_count, read_u8,
    take,
};

/// Quest ID and one progress byte per objective slot.
pub(crate) const QUEST_ENTRY_BYTES: usize = 4 + MAX_QUEST_OBJECTIVES;

/// How wide a record's quest IDs are: `u32` now, one byte in character records before #882.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum QuestIdWidth {
    Byte,
    Word,
}

impl QuestIdWidth {
    fn read(self, payload: &[u8], offset: &mut usize) -> Result<QuestId, ProtocolError> {
        decode_quest(match self {
            Self::Byte => u32::from(read_u8(payload, offset)?),
            Self::Word => u32::from_be_bytes(take(payload, offset)?),
        })
    }
}

/// Turned-in quests: `count u16 · count × quest u32`, ascending; quest IDs are never `0`.
fn encode_completed(
    payload: &mut Vec<u8>,
    completed: &BTreeSet<QuestId>,
) -> Result<(), ProtocolError> {
    payload.extend_from_slice(
        &encode_u16_count(
            completed.len(),
            usize::from(u16::MAX),
            "too many quests are turned in",
        )?
        .to_be_bytes(),
    );
    for quest in completed {
        if quest.get() == 0 {
            return Err(ProtocolError::new("quest id is out of range"));
        }
        payload.extend_from_slice(&quest.get().to_be_bytes());
    }
    Ok(())
}

/// Distinct in-range IDs in strictly ascending order; before #882 the count and IDs were bytes.
fn decode_completed(
    payload: &[u8],
    offset: &mut usize,
    width: QuestIdWidth,
) -> Result<BTreeSet<QuestId>, ProtocolError> {
    let message = "too many quests are turned in";
    let count = match width {
        QuestIdWidth::Byte => decode_u8_count(payload, offset, usize::from(u8::MAX), message)?,
        QuestIdWidth::Word => decode_u16_count(payload, offset, usize::from(u16::MAX), message)?,
    };
    let mut completed = BTreeSet::new();
    for _ in 0..count {
        let quest = width.read(payload, offset)?;
        if completed.last().is_some_and(|last| *last >= quest) {
            return Err(ProtocolError::new("turned-in quests are not ordered"));
        }
        completed.insert(quest);
    }
    Ok(completed)
}

/// The `u32` mask character records stored before #862 (bit `id - 1`).
pub(crate) fn decode_completed_mask(
    payload: &[u8],
    offset: &mut usize,
) -> Result<BTreeSet<QuestId>, ProtocolError> {
    let mask = u32::from_be_bytes(take(payload, offset)?);
    Ok((1..=32_u32)
        .filter(|id| mask & (1 << (id - 1)) != 0)
        .map(QuestId::new)
        .collect())
}

fn encode_entries(payload: &mut Vec<u8>, entries: &[QuestEntry]) -> Result<(), ProtocolError> {
    payload.push(encode_u8_count(
        entries.len(),
        MAX_QUEST_LOG,
        "quest log exceeds its capacity",
    )?);
    for entry in entries {
        payload.extend_from_slice(&entry.quest.get().to_be_bytes());
        payload.extend_from_slice(&entry.progress);
    }
    Ok(())
}

/// Entries with in-range IDs in strictly ascending order.
pub(crate) fn decode_entries(
    payload: &[u8],
    offset: &mut usize,
    width: QuestIdWidth,
) -> Result<Vec<QuestEntry>, ProtocolError> {
    let count = decode_u8_count(
        payload,
        offset,
        MAX_QUEST_LOG,
        "quest log exceeds its capacity",
    )?;
    let mut entries: Vec<QuestEntry> = Vec::with_capacity(count);
    for _ in 0..count {
        let quest = width.read(payload, offset)?;
        let progress = take(payload, offset)?;
        if entries.last().is_some_and(|last| last.quest >= quest) {
            return Err(ProtocolError::new("quest log entries are not ordered"));
        }
        entries.push(QuestEntry { quest, progress });
    }
    Ok(entries)
}

/// Ordered, stable catalog identities of permanently taught techniques.
pub(crate) fn encode_taught(
    payload: &mut Vec<u8>,
    taught: &std::collections::BTreeSet<mmorpg_core::AbilityId>,
) -> Result<(), ProtocolError> {
    let count =
        u8::try_from(taught.len()).map_err(|_| ProtocolError::new("too many taught abilities"))?;
    payload.push(count);
    for id in taught {
        payload.extend_from_slice(&id.get().to_be_bytes());
    }
    Ok(())
}

pub(crate) fn decode_taught(
    payload: &[u8],
    offset: &mut usize,
) -> Result<std::collections::BTreeSet<mmorpg_core::AbilityId>, ProtocolError> {
    let mut taught = std::collections::BTreeSet::new();
    for _ in 0..read_u8(payload, offset)? {
        let id = mmorpg_core::AbilityId::new(u32::from_be_bytes(take(payload, offset)?));
        if id.get() == 0 || taught.last().is_some_and(|last| *last >= id) {
            return Err(ProtocolError::new("invalid taught ability order"));
        }
        taught.insert(id);
    }
    Ok(taught)
}

/// Canonical and durable: turned-in quests, then entries.
/// The canonical log: turned-in quests, entries, then the decisions' outcomes (#1019): `count u16 ·
/// count × (quest u32 · option u8)`, in ascending quest order.
pub(crate) fn encode_log(payload: &mut Vec<u8>, log: &QuestLog) -> Result<(), ProtocolError> {
    encode_completed(payload, &log.completed)?;
    encode_entries(payload, &log.entries)?;
    payload.extend_from_slice(
        &encode_u16_count(
            log.outcomes.len(),
            usize::from(u16::MAX),
            "too many quest outcomes",
        )?
        .to_be_bytes(),
    );
    for (quest, outcome) in &log.outcomes {
        payload.extend_from_slice(&quest.get().to_be_bytes());
        payload.push(*outcome);
    }
    Ok(())
}

/// A log; character records before #1019 have no outcomes (`outcomes` false).
pub(crate) fn decode_log(
    payload: &[u8],
    offset: &mut usize,
    width: QuestIdWidth,
    outcomes: bool,
) -> Result<QuestLog, ProtocolError> {
    let completed = decode_completed(payload, offset, width)?;
    let entries = decode_entries(payload, offset, width)?;
    let mut log = QuestLog {
        taught: Default::default(),
        entries,
        completed,
        outcomes: std::collections::BTreeMap::new(),
    };
    if outcomes {
        let count = decode_u16_count(
            payload,
            offset,
            usize::from(u16::MAX),
            "too many quest outcomes",
        )?;
        for _ in 0..count {
            let quest = decode_quest(u32::from_be_bytes(take(payload, offset)?))?;
            if log
                .outcomes
                .last_key_value()
                .is_some_and(|(last, _)| *last >= quest)
            {
                return Err(ProtocolError::new("quest outcomes are not ordered"));
            }
            log.outcomes.insert(quest, read_u8(payload, offset)?);
        }
    }
    Ok(log)
}

/// Fails when the sheet outgrows [`crate::sheet::MAX_BUDGETED_SHEET_BYTES`], what the packet
/// budget leaves a quiet tick.
pub(crate) fn encode_sheet(payload: &mut Vec<u8>, sheet: &QuestSheet) -> Result<(), ProtocolError> {
    let start = payload.len();
    payload.push((sheet.level << 4) | sheet.class.map_or(0, |class| class.code() + 1));
    encode_completed(payload, &sheet.completed)?;
    encode_entries(payload, &sheet.entries)?;
    payload.extend_from_slice(
        &encode_u16_count(
            sheet.markers.len(),
            usize::from(u16::MAX),
            "quest sheet has too many markers",
        )?
        .to_be_bytes(),
    );
    for marker in &sheet.markers {
        payload.extend_from_slice(&marker.npc.get().to_be_bytes());
        payload.push(marker.marker.code());
    }
    if payload.len() - start > crate::sheet::MAX_BUDGETED_SHEET_BYTES {
        return Err(ProtocolError::new("quest sheet exceeds its packet budget"));
    }
    Ok(())
}

/// A sheet: no active quest is also turned in, and markers name distinct
/// NPCs in ascending order with known codes.
pub(crate) fn decode_sheet(
    payload: &[u8],
    offset: &mut usize,
) -> Result<QuestSheet, ProtocolError> {
    let qualification = read_u8(payload, offset)?;
    let level = qualification >> 4;
    let class = (qualification & 15)
        .checked_sub(1)
        .map(|code| {
            mmorpg_core::PlayerClass::from_code(code)
                .ok_or_else(|| ProtocolError::new("invalid quest class"))
        })
        .transpose()?;
    let completed = decode_completed(payload, offset, QuestIdWidth::Word)?;
    let entries = decode_entries(payload, offset, QuestIdWidth::Word)?;
    if entries.iter().any(|entry| completed.contains(&entry.quest)) {
        return Err(ProtocolError::new("an active quest is also turned in"));
    }
    let count = decode_u16_count(
        payload,
        offset,
        usize::from(u16::MAX),
        "quest sheet has too many markers",
    )?;
    let mut markers: Vec<NpcMarker> = Vec::with_capacity(count);
    for _ in 0..count {
        let npc = NpcId::new(u32::from_be_bytes(take(payload, offset)?));
        let marker = QuestMarker::from_code(read_u8(payload, offset)?)
            .ok_or_else(|| ProtocolError::new("unknown quest marker"))?;
        if markers.last().is_some_and(|last| last.npc >= npc) {
            return Err(ProtocolError::new("quest markers are not ordered"));
        }
        markers.push(NpcMarker { npc, marker });
    }
    Ok(QuestSheet {
        class,
        level,
        completed,
        entries,
        markers,
    })
}

#[cfg(test)]
mod tests {
    use mmorpg_core::{NpcMarker, QuestMarker};
    use mmorpg_greyhaven::greyhaven_vale;

    use super::*;

    /// Every Greyhaven quest turned in, a full log and every quest NPC marked: the sheet still
    /// fits the packet budget, and a turned-in set reads back as written.
    #[test]
    fn greyhavens_fullest_quest_sheet_fits_its_budget() {
        let quests = greyhaven_vale::quests::quests();
        let mut npcs: Vec<NpcId> = quests
            .iter()
            .flat_map(|quest| [quest.giver, quest.ender])
            .collect();
        npcs.sort_unstable();
        npcs.dedup();
        let sheet = QuestSheet {
            class: Default::default(),
            level: Default::default(),
            completed: quests.iter().map(|quest| quest.id).collect(),
            entries: (1..=MAX_QUEST_LOG)
                .map(|quest| QuestEntry {
                    quest: QuestId::new(u32::try_from(quest).unwrap()),
                    progress: [u8::MAX; MAX_QUEST_OBJECTIVES],
                })
                .collect(),
            markers: npcs
                .into_iter()
                .map(|npc| NpcMarker {
                    npc,
                    marker: QuestMarker::Complete,
                })
                .collect(),
        };
        let mut payload = Vec::new();
        encode_sheet(&mut payload, &sheet).unwrap();
        assert!(payload.len() <= crate::sheet::MAX_BUDGETED_SHEET_BYTES);

        let first = sheet.completed.first().copied().unwrap();
        let log = QuestLog {
            taught: Default::default(),
            entries: Vec::new(),
            completed: sheet.completed,
            outcomes: [(first, 2)].into(),
        };
        let mut payload = Vec::new();
        encode_log(&mut payload, &log).unwrap();
        assert_eq!(
            decode_log(&payload, &mut 0, QuestIdWidth::Word, true).unwrap(),
            log
        );
    }
}
