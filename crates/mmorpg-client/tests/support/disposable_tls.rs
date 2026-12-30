//! Disposable TLS and an OS-assigned port for a real WebTransport zone host in a test.
use game_server::{BrowserRoutePrefix, MatchHostWebTransportConfig};

/// The host configuration, and the directory its certificate and key are deleted with.
pub(super) fn host_config() -> (tempfile::TempDir, MatchHostWebTransportConfig) {
    let temporary = tempfile::tempdir().unwrap();
    let certificate_pem = temporary.path().join("cert.pem");
    let private_key_pem = temporary.path().join("key.pem");
    let identity = wtransport::Identity::self_signed(["localhost", "127.0.0.1"]).unwrap();
    std::fs::write(
        &certificate_pem,
        identity.certificate_chain().as_slice()[0].to_pem(),
    )
    .unwrap();
    let mut key_options = std::fs::OpenOptions::new();
    key_options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        key_options.mode(0o600);
    }
    use std::io::Write;
    key_options
        .open(&private_key_pem)
        .unwrap()
        .write_all(identity.private_key().to_secret_pem().as_bytes())
        .unwrap();
    // The shared host accepts a port rather than a pre-bound endpoint. Select an
    // OS-assigned disposable port, releasing it immediately before host startup.
    let reservation = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let config = MatchHostWebTransportConfig {
        bind_ip: None,
        port: reservation.local_addr().unwrap().port(),
        certificate_pem,
        private_key_pem,
        route_prefix: BrowserRoutePrefix::new("/game").unwrap(),
        allowed_origins: None,
        drain_grace: std::time::Duration::from_millis(10),
    };
    (temporary, config)
}
