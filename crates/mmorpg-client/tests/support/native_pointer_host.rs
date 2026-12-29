//! Disposable real TLS/WebTransport zone host, matching connected_world.rs.
use game_server::{MatchHost, MatchHostServer, MatchRuntime};
use mmorpg_core::ZoneId;
use mmorpg_game_server::zone_match_id;
use std::path::PathBuf;

#[path = "disposable_tls.rs"]
mod disposable_tls;

/// A real WebTransport zone host on an OS-assigned port with disposable TLS.
pub(super) struct LocalHost {
    _temporary: tempfile::TempDir,
    pub(super) certificate: PathBuf,
    pub(super) url: String,
    _shutdown: tokio::sync::mpsc::Sender<()>,
    task: tokio::task::JoinHandle<Result<(), game_server::MatchHostServerError>>,
}

impl LocalHost {
    pub(super) fn start<S: game_server::GameSimulation>(simulation: S, zone_id: ZoneId) -> Self {
        let mut host = MatchHost::new(1).unwrap();
        host.insert(
            zone_match_id(zone_id).unwrap(),
            MatchRuntime::new(simulation, 120),
        )
        .map_err(|failure| failure.into_parts().0)
        .unwrap();
        let (temporary, config) = disposable_tls::host_config();
        let (certificate, port) = (config.certificate_pem.clone(), config.port);
        let (shutdown, receiver) = tokio::sync::mpsc::channel(1);
        let task = tokio::spawn(
            MatchHostServer::new(host, config)
                .shutdown(receiver)
                .serve(),
        );
        Self {
            _temporary: temporary,
            certificate,
            url: format!(
                "https://localhost:{port}/game/matches/zone-{}",
                zone_id.get()
            ),
            _shutdown: shutdown,
            task,
        }
    }
}
impl Drop for LocalHost {
    fn drop(&mut self) {
        self.task.abort();
    }
}
