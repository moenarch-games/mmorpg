use game_server::ReplayLog;

/// game-server's replay record header: kind, tick and body length.
const RECORD_HEADER_BYTES: usize = 1 + 8 + 4;

/// The journal segment after the first `from` records of `log`, as the durable host hands
/// a batch's journal to its storage worker (game-server keeps that slice crate-private).
pub fn suffix(log: &ReplayLog, from: usize) -> Result<ReplayLog, Box<dyn std::error::Error>> {
    let bytes = log.encode()?;
    let header = ReplayLog::default().encode()?.len();
    let mut offset = header;
    for _ in 0..from {
        let length = bytes
            .get(offset + 9..offset + RECORD_HEADER_BYTES)
            .ok_or("truncated replay")?;
        offset += RECORD_HEADER_BYTES + usize::try_from(u32::from_be_bytes(length.try_into()?))?;
    }
    let mut segment = bytes[..header].to_vec();
    segment.extend_from_slice(bytes.get(offset..).ok_or("truncated replay")?);
    let journal = ReplayLog::decode(&segment)?;
    assert!(
        journal.records() == &log.records()[from..],
        "the segment holds exactly the batch's records"
    );
    Ok(journal)
}
