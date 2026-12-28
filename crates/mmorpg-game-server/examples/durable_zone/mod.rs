//! The durable Greyhaven zone the commit and write-ahead log evidence measure: admitted
//! characters at rest on the spawn line.
use game_server::{MatchRuntime, ReconnectToken, SessionLease};
use mmorpg_core::{CharacterId, ClassChoice, ZoneCommand, ZoneId, ZoneSimulation};
use mmorpg_game_server::ZoneGameServerAdapter;
use mmorpg_greyhaven::greyhaven_vale;

pub const ZONE: ZoneId = ZoneId::new(1);
/// Ticks newly admitted characters get to come to rest on the spawn line.
const SETTLE_TICKS: u32 = 300;

pub type Error = Box<dyn std::error::Error>;

pub struct Zone {
    pub runtime: MatchRuntime<ZoneGameServerAdapter>,
    pub sessions: Vec<SessionLease>,
    sequence: u32,
}

impl Zone {
    /// An empty zone on the runtime `start` builds from its adapter and reconnect grace.
    pub fn new(
        start: fn(ZoneGameServerAdapter, u64) -> MatchRuntime<ZoneGameServerAdapter>,
    ) -> Result<Self, Error> {
        // The workload runs on Greyhaven's rules (#1633).
        mmorpg_greyhaven::install();
        let mut adapter = ZoneGameServerAdapter::with_content(ZONE, greyhaven_vale::content())?;
        adapter.zone_mut().enable_reward_tracking(4096, 256)?;
        adapter.require_durable_character_claims();
        Ok(Self {
            runtime: start(adapter, 600),
            sessions: Vec::new(),
            sequence: 0,
        })
    }

    /// Admits durable characters `worker-0`, `worker-1` … until `players` are in the zone.
    pub fn admit_until(&mut self, players: usize) -> Result<(), Error> {
        while self.sessions.len() < players {
            let index = u32::try_from(self.sessions.len())?;
            let mut token = [0; 16];
            token[..4].copy_from_slice(&(index + 1).to_be_bytes());
            let lease = self.runtime.admit(ReconnectToken(token))?;
            let record = {
                let mut scratch = ZoneSimulation::with_content(ZONE, greyhaven_vale::content())?;
                let class = ClassChoice::from_appearance(4).ok_or("no such class")?;
                scratch.create_character(1, class)?;
                scratch.capture_character(1, CharacterId::new(format!("worker-{index}"))?)?
            };
            let input = ZoneGameServerAdapter::character_admission_input(&record)?;
            self.runtime.submit_host_input(lease.player_id, &input)?;
            self.sessions.push(lease);
        }
        // Everyone settles on the ground before the baseline commit.
        for _ in 0..SETTLE_TICKS {
            self.runtime.advance_tick()?;
        }
        Ok(())
    }

    pub fn command(&mut self, lease: SessionLease, command: ZoneCommand) -> Result<(), Error> {
        self.sequence += 1;
        self.runtime.submit_command(
            lease.player_id,
            lease.connection_epoch,
            self.sequence,
            &mmorpg_protocol::encode_command(command),
        )?;
        Ok(())
    }
}
