//! Public native landing contract, shared by host emission and both native join routes.
use game_server::MatchId;
use url::Url;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JoinInvite {
    pub lobby_id: String,
    pub match_id: MatchId,
}

impl JoinInvite {
    pub fn parse(value: &str) -> Result<Self, String> {
        let invalid = || {
            "Invalid invitation. Paste the full moenarch.com invitation supplied by the host."
                .to_owned()
        };
        if !value.starts_with("https://moenarch.com/native.html?")
            || value.trim() != value
            || value.bytes().any(|b| b.is_ascii_control())
        {
            return Err(invalid());
        }
        let url = Url::parse(value).map_err(|_| invalid())?;
        if url.origin().ascii_serialization() != "https://moenarch.com"
            || url.path() != "/native.html"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid());
        }
        let mut lobby = None;
        let mut matched = None;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "lobbyId" if lobby.is_none() => lobby = Some(value.into_owned()),
                "matchId" if matched.is_none() => matched = Some(value.into_owned()),
                _ => return Err(invalid()),
            }
        }
        let lobby_id = lobby.ok_or_else(invalid)?;
        if lobby_id.len() != 12
            || !lobby_id
                .bytes()
                .all(|b| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&b))
        {
            return Err(invalid());
        }
        let match_id = MatchId::new(matched.ok_or_else(invalid)?).map_err(|_| invalid())?;
        Ok(Self { lobby_id, match_id })
    }

    #[must_use]
    pub fn url(&self) -> String {
        format!(
            "https://moenarch.com/native.html?lobbyId={}&matchId={}",
            self.lobby_id,
            self.match_id.as_str()
        )
    }
}

/// How long `invite` opens a dedicated world to new guests when the owner names no
/// duration, and the longest it may.
pub const DEFAULT_INVITATION_SECONDS: u64 = 24 * 60 * 60;
pub const MAX_INVITATION_SECONDS: u64 = 30 * 24 * 60 * 60;
/// New (unknown-key) admission requests a dedicated world accepts per minute while its
/// invitation is open; further requests are refused at once. Known keys are not counted.
pub const NEW_GUEST_REQUESTS_PER_MINUTE: usize = 12;

/// A dedicated world's owner-issued invitation (#1353): the window in which *new*
/// guest keys may ask the owner for admission through the world's link. It never
/// admits by itself (the owner still approves each key), and closing it, by revocation
/// or expiry, refuses only new keys: admitted guests keep playing and returning
/// (Atlas 3.1.i145-5); removing one guest is the separate per-key action.
#[derive(Clone, Default)]
pub struct Invitations(std::sync::Arc<std::sync::Mutex<Window>>);

#[derive(Default)]
struct Window {
    open_until_ms: Option<u64>,
    recent_requests_ms: std::collections::VecDeque<u64>,
}

/// The owner's view of the invitation, in Unix milliseconds.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvitationView {
    pub open: bool,
    pub expires_at: Option<u64>,
}

#[must_use]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(u64::MAX, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

impl Invitations {
    /// Opens (or extends/shortens) the invitation for `seconds` from now; returns its expiry.
    pub fn issue(&self, seconds: u64) -> Result<u64, String> {
        self.issue_at(seconds, now_ms())
    }

    fn issue_at(&self, seconds: u64, now: u64) -> Result<u64, String> {
        if !(1..=MAX_INVITATION_SECONDS).contains(&seconds) {
            return Err(format!(
                "An invitation lasts 1 to {MAX_INVITATION_SECONDS} seconds."
            ));
        }
        let mut window = self.0.lock().map_err(|_| "Invitation unavailable")?;
        let expires = now.saturating_add(seconds.saturating_mul(1000));
        window.open_until_ms = Some(expires);
        Ok(expires)
    }

    /// Closes the invitation to new guests. Admitted guests are unaffected.
    pub fn revoke(&self) {
        if let Ok(mut window) = self.0.lock() {
            window.open_until_ms = None;
        }
    }

    #[must_use]
    pub fn view(&self) -> InvitationView {
        self.view_at(now_ms())
    }

    fn view_at(&self, now: u64) -> InvitationView {
        let Ok(window) = self.0.lock() else {
            return InvitationView::default();
        };
        let expires_at = window.open_until_ms.filter(|until| now < *until);
        InvitationView {
            open: expires_at.is_some(),
            expires_at,
        }
    }

    /// Whether one more unknown key may ask for admission now; counts it if so.
    /// Fails closed when the invitation is revoked, expired or saturated.
    #[must_use]
    pub fn admit_new_request(&self) -> bool {
        self.admit_new_request_at(now_ms())
    }

    fn admit_new_request_at(&self, now: u64) -> bool {
        let Ok(mut window) = self.0.lock() else {
            return false;
        };
        if !window.open_until_ms.is_some_and(|until| now < until) {
            return false;
        }
        let minute_ago = now.saturating_sub(60_000);
        while window
            .recent_requests_ms
            .front()
            .is_some_and(|at| *at <= minute_ago)
        {
            window.recent_requests_ms.pop_front();
        }
        if window.recent_requests_ms.len() >= NEW_GUEST_REQUESTS_PER_MINUTE {
            return false;
        }
        window.recent_requests_ms.push_back(now);
        true
    }
}

/// Proof is public key plus a signature bound to this authenticated signaling participant.
#[must_use]
pub fn admission_message(lobby: &str, participant: &str, matched: &str) -> Vec<u8> {
    format!("mmorpg-guest-v1\0{lobby}\0{participant}\0{matched}").into_bytes()
}

/// Production is fixed to the same-origin service. The opt-in real-process test may
/// address only a loopback HTTP service; this is never accepted from invitation text.
pub fn setup_config() -> Result<game_server::webrtc_transport::SetupConfig, String> {
    let endpoint = match std::env::var(crate::settings::hooks::TEST_SETUP_ENDPOINT) {
        Ok(value) => {
            let parsed = Url::parse(&value).map_err(|_| "Invalid loopback test setup endpoint")?;
            if parsed.scheme() != "http"
                || !matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
            {
                return Err("Test setup endpoint must be loopback HTTP".into());
            }
            value
        }
        Err(std::env::VarError::NotPresent) => "https://moenarch.com".into(),
        Err(_) => return Err("Invalid test setup endpoint".into()),
    };
    game_server::webrtc_transport::SetupConfig::new(&endpoint, "https://moenarch.com")
        .map_err(|e| e.to_string())
}

pub fn bind_ip() -> Result<String, String> {
    if let Ok(value) = std::env::var(crate::settings::hooks::WEBRTC_BIND_IP) {
        let ip: std::net::IpAddr = value
            .parse()
            .map_err(|_| "Invalid WebRTC interface address")?;
        if ip.is_unspecified() || ip.is_multicast() {
            return Err("Choose an actual local WebRTC interface address".into());
        }
        return Ok(ip.to_string());
    }
    if std::env::var_os(crate::settings::hooks::TEST_SETUP_ENDPOINT).is_some() {
        return Ok("127.0.0.1".into());
    }
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket
        .connect("1.1.1.1:53")
        .map_err(|_| "No network route. Connect to a network and retry Host World.")?;
    Ok(socket
        .local_addr()
        .map_err(|e| e.to_string())?
        .ip()
        .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_landing_contract_and_canonical_emission() {
        let url = "https://moenarch.com/native.html?lobbyId=0123456789AB&matchId=zone-1";
        assert_eq!(JoinInvite::parse(url).unwrap().url(), url);
        for suffix in [
            "&api=http://evil",
            "&matchId=other",
            "#secret",
            "&participantToken=secret",
        ] {
            assert!(JoinInvite::parse(&format!("{url}{suffix}")).is_err());
        }
        for bad in [
            url.replace("moenarch.com", "evil.example"),
            url.replace("0123456789AB", "0123456789ab"),
            url.replace("native.html", "index.html"),
        ] {
            assert!(JoinInvite::parse(&bad).is_err());
        }
    }

    #[test]
    fn invitations_start_closed_expire_revoke_and_rate_limit_new_guests() {
        let invitations = Invitations::default();
        assert!(!invitations.view_at(0).open);
        assert!(!invitations.admit_new_request_at(0), "closed until issued");
        assert!(invitations.issue_at(0, 0).is_err());
        assert!(invitations.issue_at(MAX_INVITATION_SECONDS + 1, 0).is_err());

        assert_eq!(invitations.issue_at(120, 1_000).unwrap(), 121_000);
        assert_eq!(
            invitations.view_at(2_000),
            InvitationView {
                open: true,
                expires_at: Some(121_000)
            }
        );
        for _ in 0..NEW_GUEST_REQUESTS_PER_MINUTE {
            assert!(invitations.admit_new_request_at(2_000));
        }
        assert!(
            !invitations.admit_new_request_at(2_000),
            "a burst of new keys is refused, not queued"
        );
        assert!(
            invitations.admit_new_request_at(62_001),
            "the minute's requests age out"
        );
        assert!(!invitations.admit_new_request_at(121_000), "expired");
        assert!(!invitations.view_at(121_000).open);

        invitations.issue_at(3_600, 100_000).unwrap();
        assert!(invitations.admit_new_request_at(100_000));
        invitations.revoke();
        assert!(!invitations.admit_new_request_at(100_001), "revoked");
        assert_eq!(invitations.view_at(100_001), InvitationView::default());
    }
}
