//! The zone host's settings (#1556): every `MMORPG_*` variable `mmorpg-zone-host` reads,
//! parsed once in its `main` into [`HostSettings`], with every problem reported together.
//!
//! The settings stay environment-first. Each default is one named constant below. A value
//! is parsed here once; checks that only one host mode makes (a database URL a mode
//! requires, a timeout a mode needs positive, a range) stay with that mode's code, so a
//! variable keeps exactly the rules it had per mode. Two variables mean different things
//! per mode, and say so in one place: [`HostSettings::durable_transfer_link`] /
//! [`HostSettings::handoff_transfer_link`] and [`HostSettings::upgrade_checkpoint_dir`] /
//! [`HostSettings::handoff_checkpoint_dir`].
//!
//! `--local-world` never reads these (its configuration is isolated from developer
//! overrides; it takes [`HostSettings::defaults`]). The process hooks in [`hooks`] are read
//! where they are used, since the native client's Host World reads them too.
use crate::accounts::OidcSettings;
use crate::diagnostics::{DiagnosticsConfig, label};
use crate::handoff_host::ZoneRoute;
use game_server::{BrowserOriginAllowlist, BrowserRoutePrefix};
use mmorpg_core::{ZoneId, long_ticks_from_ms};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::net::IpAddr;
use std::path::PathBuf;
use std::str::FromStr;

const DEFAULT_ZONE_IDS: &str = "1";
const DEFAULT_PORT: u16 = 4433;
const DEFAULT_STATUS_PORT: u16 = game_server::DEFAULT_HOST_STATUS_PORT;
const DEFAULT_BIND_IP: &str = "127.0.0.1";
/// A disconnected player keeps its unit this long (20 s) before it leaves the zone.
const DEFAULT_RECONNECT_GRACE_TICKS: u64 = long_ticks_from_ms(20_000) as u64;
const DEFAULT_DRAIN_GRACE_MS: u64 = 500;
const DEFAULT_CERT_PEM: &str = "cert.pem";
const DEFAULT_KEY_PEM: &str = "key.pem";
const DEFAULT_ROUTE_PREFIX: &str = "/game";
const DEFAULT_ROUTES_PORT: u16 = 8443;
const DEFAULT_START_ZONE: u32 = 1;
const DEFAULT_TRANSFER_LINK: &str = "127.0.0.1:4500";
const DEFAULT_HANDOFF_TIMEOUT_MS: u64 = 2_000;
const DEFAULT_DEPTHS_GRACE_MS: u64 = mmorpg_control_plane::instance::DEFAULT_RUN_GRACE_MS;
const DEFAULT_GRANT_TTL_MS: u64 = 30_000;
const DEFAULT_GRANT_RENEW_MS: u64 = 10_000;
const DEFAULT_PERSISTENCE_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_COMMIT_TIMEOUT_MS: u64 = 25_000;
/// How often a zone snapshots (ADR 0023): 10 s, 600 ticks at 60 Hz.
const DEFAULT_CHECKPOINT_INTERVAL_TICKS: u64 = long_ticks_from_ms(10_000) as u64;
const DEFAULT_MAX_UNCOMMITTED_MS: u64 = game_server::DEFAULT_MAX_UNCOMMITTED.as_millis() as u64;
const DEFAULT_CHECKPOINT_MAX_SNAPSHOT_BYTES: usize =
    game_server::DEFAULT_MAX_CHECKPOINT_SNAPSHOT_BYTES;
const DEFAULT_WAL_SYNC_MS: u64 = 100;
/// How often `selective` logs transient state (ADR 0023, #1548): 5 s, 300 ticks at 60 Hz.
const DEFAULT_WAL_TRANSIENT_TICKS: u64 = long_ticks_from_ms(5_000) as u64;
const DEFAULT_HOST_HEARTBEAT_TTL_MS: u64 = 15_000;
const DEFAULT_CHECKPOINT_S3_REGION: &str = "us-east-1";
const DEFAULT_CHECKPOINT_MAX_COMPRESSED_BYTES: usize = 16 * 1024 * 1024;
const DEFAULT_CHECKPOINT_MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_CHECKPOINT_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_JOURNAL_MAX_BATCH_BYTES: u64 = 16 * 1024 * 1024;
const DEFAULT_JOURNAL_MAX_RETAINED_BYTES: u64 = 64 * 1024 * 1024;
const DEFAULT_JOURNAL_MAX_BATCHES: u64 = 900;
/// 30 s, 1800 ticks at 60 Hz.
const DEFAULT_JOURNAL_MAX_REPLAY_TICKS: u64 = long_ticks_from_ms(30_000) as u64;
/// Reward bookkeeping bounds derive from the zone's player capacity (#1112).
const DEFAULT_MAX_REWARD_RECEIPTS: u32 = mmorpg_core::DEFAULT_MAX_KNOWN_RECEIPTS;
const DEFAULT_MAX_TICK_GRANTS: u16 = mmorpg_core::DEFAULT_MAX_TICK_GRANTS;

/// Variables read where they are used rather than through [`HostSettings`]: the native
/// client's Host World and `--local-world` read them, and a managed local world inherits
/// exactly these from its launcher (`local_world`). All are test or installation hooks.
pub mod hooks {
    /// Where the installed host art lives, instead of `assets/ambient` beside the executable.
    pub const SHARED_ART_DIR: &str = "MMORPG_SHARED_ART_DIR";
    /// A loopback HTTP signaling service for the opt-in real-process test.
    pub const TEST_SETUP_ENDPOINT: &str = "MMORPG_TEST_SETUP_ENDPOINT";
    /// The local WebRTC interface address a hosted world announces.
    pub const WEBRTC_BIND_IP: &str = "MMORPG_WEBRTC_BIND_IP";
    /// Keeps a hosted world from registering with the signaling service (tests).
    pub const TEST_OFFLINE_HOST: &str = "MMORPG_TEST_OFFLINE_HOST";
    /// A named crash point a debug build aborts at (`crash_point`).
    pub const CRASH_AT: &str = "MMORPG_CRASH_AT";
}

/// A variable's default as an operator would write it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnvDefault {
    /// Unset: the setting is off, or the mode that needs it refuses to start without it.
    Unset,
    Text(&'static str),
    Number(u64),
}

impl fmt::Display for EnvDefault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unset => formatter.write_str("-"),
            Self::Text(text) => formatter.write_str(text),
            Self::Number(number) => write!(formatter, "{number}"),
        }
    }
}

/// What kind of variable it is, for a deployment deciding what it may pass through.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnvKind {
    /// A setting [`HostSettings`] reads.
    Setting,
    /// A setting that carries a credential (a database URL with its password): it belongs
    /// in a secrets file, never in a config, a log or a listing of values.
    Secret,
    /// A process hook from [`hooks`], read where it is used.
    Hook,
}

impl fmt::Display for EnvKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Setting => "setting",
            Self::Secret => "secret",
            Self::Hook => "hook",
        })
    }
}

/// One `MMORPG_*` variable the zone host reads.
#[derive(Clone, Copy, Debug)]
pub struct EnvSetting {
    pub name: &'static str,
    pub default: EnvDefault,
    pub kind: EnvKind,
    /// One line for an operator.
    pub about: &'static str,
}

const fn setting(name: &'static str, default: EnvDefault, about: &'static str) -> EnvSetting {
    EnvSetting {
        name,
        default,
        kind: EnvKind::Setting,
        about,
    }
}

const fn secret(name: &'static str, about: &'static str) -> EnvSetting {
    EnvSetting {
        name,
        default: EnvDefault::Unset,
        kind: EnvKind::Secret,
        about,
    }
}

const fn hook(name: &'static str, about: &'static str) -> EnvSetting {
    EnvSetting {
        name,
        default: EnvDefault::Unset,
        kind: EnvKind::Hook,
        about,
    }
}

use EnvDefault::{Number, Text, Unset};

/// Every variable `mmorpg-zone-host` reads (#1567), with the defaults above. A test keeps
/// it equal to what [`HostSettings::from_lookup`] and [`hooks`] read, and keeps
/// `deploy/greyhaven/host-env.txt` (what `greyhavenctl` passes through) generated from it.
pub const HOST_ENV: &[EnvSetting] = &[
    // Serving.
    setting(
        "MMORPG_ZONE_IDS",
        Text(DEFAULT_ZONE_IDS),
        "comma-separated zones this host serves",
    ),
    setting(
        "MMORPG_PORT",
        Number(DEFAULT_PORT as u64),
        "WebTransport UDP port",
    ),
    setting(
        "MMORPG_STATUS_PORT",
        Number(DEFAULT_STATUS_PORT as u64),
        "HTTP status port (/healthz, /readyz, /status)",
    ),
    setting(
        "MMORPG_BIND_IP",
        Text(DEFAULT_BIND_IP),
        "address the WebTransport and status ports listen on",
    ),
    setting(
        "MMORPG_RECONNECT_GRACE_TICKS",
        Number(DEFAULT_RECONNECT_GRACE_TICKS),
        "ticks a disconnected player's unit stays in the zone",
    ),
    setting(
        "MMORPG_DRAIN_GRACE_MS",
        Number(DEFAULT_DRAIN_GRACE_MS),
        "graceful-stop drain before the final checkpoint",
    ),
    setting(
        "MMORPG_CERT_PEM",
        Text(DEFAULT_CERT_PEM),
        "WebTransport certificate (PEM)",
    ),
    setting(
        "MMORPG_KEY_PEM",
        Text(DEFAULT_KEY_PEM),
        "WebTransport private key (PEM)",
    ),
    setting(
        "MMORPG_ROUTE_PREFIX",
        Text(DEFAULT_ROUTE_PREFIX),
        "browser session route prefix",
    ),
    setting(
        "MMORPG_ALLOWED_ORIGINS",
        Unset,
        "comma-separated browser origins an account host admits",
    ),
    setting(
        "MMORPG_RECOVERY_DIR",
        Unset,
        "file development host: recovery directory",
    ),
    setting(
        "MMORPG_CHARACTER_DIR",
        Unset,
        "file development host: character directory",
    ),
    setting(
        "MMORPG_WORLD_INVITES",
        Unset,
        "a dedicated world's invitation directory (#1353)",
    ),
    setting(
        "MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS",
        Unset,
        "1: accept unauthenticated character claims (#1141)",
    ),
    setting(
        "MMORPG_OIDC_ISSUER",
        Unset,
        "account sign-in issuer, with MMORPG_OIDC_AUDIENCE (ADR 0017)",
    ),
    setting(
        "MMORPG_OIDC_AUDIENCE",
        Unset,
        "account sign-in audience, with MMORPG_OIDC_ISSUER",
    ),
    setting(
        "MMORPG_OIDC_JWKS_URI",
        Unset,
        "account sign-in key set, instead of the issuer's discovery",
    ),
    // Which host, its databases and operator commands.
    setting(
        "MMORPG_PERSISTENCE_MODE",
        Unset,
        "the durable host's mode (bootstrap, recover, migrate, retire, ...)",
    ),
    secret(
        "MMORPG_HANDOFF_DATABASE_URL",
        "the trusted-LAN handoff host's database",
    ),
    secret("MMORPG_COORDINATOR_DATABASE_URL", "zone directory database"),
    secret("MMORPG_ZONE_DATABASE_URL", "zone journal database"),
    secret("MMORPG_MIGRATION_DATABASE_URL", "schema migration login"),
    setting(
        "MMORPG_DIRECTORY_RESET",
        Unset,
        "1: repair-directories resets the directory",
    ),
    secret("MMORPG_COORDINATOR_STANDBY_URL", "zone directory standby"),
    secret(
        "MMORPG_CHARACTER_STANDBY_URL",
        "character standby (profile)",
    ),
    secret("MMORPG_ZONE_STANDBY_URL", "zone journal standby"),
    setting(
        "MMORPG_PROFILE_CHARACTER",
        Unset,
        "the character the profile step reads",
    ),
    setting(
        "MMORPG_EXPECTED_ZONE_EPOCH",
        Unset,
        "the grant epoch the retire step fences on",
    ),
    // The route service.
    secret(
        "MMORPG_ROUTES_DATABASE_URL",
        "route service's directory login (#1356)",
    ),
    setting(
        "MMORPG_ROUTES_PORT",
        Number(DEFAULT_ROUTES_PORT as u64),
        "route service port",
    ),
    setting(
        "MMORPG_START_ZONE",
        Number(DEFAULT_START_ZONE as u64),
        "the zone the route service sends new characters to",
    ),
    // Durable hosts: grants and handoff.
    setting(
        "MMORPG_HOST_ID",
        Unset,
        "this host's identity in the zone directory (durable hosts require it)",
    ),
    setting(
        "MMORPG_GRANT_TTL_MS",
        Number(DEFAULT_GRANT_TTL_MS),
        "zone grant lifetime",
    ),
    setting(
        "MMORPG_GRANT_RENEW_MS",
        Number(DEFAULT_GRANT_RENEW_MS),
        "zone grant renewal interval",
    ),
    setting(
        "MMORPG_CONFIRM_SOURCE_STOPPED",
        Unset,
        "1: the operator confirms the old host stopped (retire)",
    ),
    setting(
        "MMORPG_ZONE_ROUTES",
        Unset,
        "zone=link@session,...: each peer zone's transfer link and session route",
    ),
    setting(
        "MMORPG_HANDOFF_TIMEOUT_MS",
        Number(DEFAULT_HANDOFF_TIMEOUT_MS),
        "cross-zone handoff timeout",
    ),
    setting(
        "MMORPG_DEPTHS_GRACE_MS",
        Number(DEFAULT_DEPTHS_GRACE_MS),
        "how long an emptied Redbrand Depths run stays resumable",
    ),
    setting(
        "MMORPG_TRANSFER_LINK",
        Text(DEFAULT_TRANSFER_LINK),
        "handoff transfer link (the durable host: unset is no handoff)",
    ),
    setting(
        "MMORPG_CHECKPOINT_DIR",
        Unset,
        "file checkpoints (handoff host, upgrade)",
    ),
    // Storage and pacing.
    setting(
        "MMORPG_MAX_UNCOMMITTED_MS",
        Number(DEFAULT_MAX_UNCOMMITTED_MS),
        "how far a zone's storage may fall behind its ticks (#1449)",
    ),
    setting(
        "MMORPG_DIAGNOSTICS_DIR",
        Unset,
        "playtest diagnostics directory (#1496); the other DIAGNOSTICS settings need it",
    ),
    setting(
        "MMORPG_DIAGNOSTICS_AUTO",
        Text("1"),
        "0: incident bundles only on an operator mark",
    ),
    setting(
        "MMORPG_DIAGNOSTICS_CPU_STACKS",
        Text("1"),
        "0: incident bundles without CPU stacks",
    ),
    setting(
        "MMORPG_DIAGNOSTICS_SCENARIO",
        Unset,
        "label recorded in incident bundles",
    ),
    setting(
        "MMORPG_DIAGNOSTICS_REPLAY",
        Text("0"),
        "1: private journal slices for replay",
    ),
    setting(
        "MMORPG_PERSISTENCE_TIMEOUT_MS",
        Number(DEFAULT_PERSISTENCE_TIMEOUT_MS),
        "storage operation timeout",
    ),
    setting(
        "MMORPG_COMMIT_TIMEOUT_MS",
        Number(DEFAULT_COMMIT_TIMEOUT_MS),
        "journal commit timeout",
    ),
    setting(
        "MMORPG_CHECKPOINT_INTERVAL_TICKS",
        Number(DEFAULT_CHECKPOINT_INTERVAL_TICKS),
        "how often a zone snapshots (ADR 0023)",
    ),
    setting(
        "MMORPG_EMPTY_ZONE_GRACE_MS",
        Unset,
        "grace before an empty zone suspends",
    ),
    setting(
        "MMORPG_OPERATOR_DIR",
        Unset,
        "the operator control's directory (#1358)",
    ),
    setting(
        "MMORPG_CHECKPOINT_MAX_SNAPSHOT_BYTES",
        Number(DEFAULT_CHECKPOINT_MAX_SNAPSHOT_BYTES as u64),
        "largest canonical zone snapshot a checkpoint holds",
    ),
    setting(
        "MMORPG_CRASH_LOSS",
        Unset,
        "what a crash may lose: selective (unset), snapshot, events or wal (ADR 0023)",
    ),
    setting(
        "MMORPG_WAL_DIR",
        Unset,
        "the local write-ahead log of MMORPG_CRASH_LOSS=selective (the default) and wal",
    ),
    setting(
        "MMORPG_WAL_SYNC_MS",
        Number(DEFAULT_WAL_SYNC_MS),
        "write-ahead log sync interval",
    ),
    setting(
        "MMORPG_WAL_TRANSIENT_TICKS",
        Number(DEFAULT_WAL_TRANSIENT_TICKS),
        "how often selective logs position and other transient state",
    ),
    setting(
        "MMORPG_PUBLIC_URL",
        Unset,
        "the session URL the route service sends clients to (#1356)",
    ),
    setting(
        "MMORPG_HOST_HEARTBEAT_TTL_MS",
        Number(DEFAULT_HOST_HEARTBEAT_TTL_MS),
        "route service host heartbeat lifetime",
    ),
    setting(
        "MMORPG_CHECKPOINT_S3_ENDPOINT",
        Unset,
        "S3 checkpoint endpoint",
    ),
    setting("MMORPG_CHECKPOINT_S3_BUCKET", Unset, "S3 checkpoint bucket"),
    setting(
        "MMORPG_CHECKPOINT_S3_REGION",
        Text(DEFAULT_CHECKPOINT_S3_REGION),
        "S3 checkpoint region",
    ),
    setting(
        "MMORPG_CHECKPOINT_ALLOW_HTTP",
        Unset,
        "1: the S3 endpoint may be plain HTTP",
    ),
    setting(
        "MMORPG_CHECKPOINT_MAX_COMPRESSED_BYTES",
        Number(DEFAULT_CHECKPOINT_MAX_COMPRESSED_BYTES as u64),
        "largest compressed checkpoint object",
    ),
    setting(
        "MMORPG_CHECKPOINT_MAX_DECODED_BYTES",
        Number(DEFAULT_CHECKPOINT_MAX_DECODED_BYTES as u64),
        "largest decoded checkpoint",
    ),
    setting(
        "MMORPG_CHECKPOINT_TIMEOUT_MS",
        Number(DEFAULT_CHECKPOINT_TIMEOUT_MS),
        "checkpoint upload timeout",
    ),
    setting(
        "MMORPG_JOURNAL_MAX_BATCH_BYTES",
        Number(DEFAULT_JOURNAL_MAX_BATCH_BYTES),
        "largest journal batch",
    ),
    setting(
        "MMORPG_JOURNAL_MAX_RETAINED_BYTES",
        Number(DEFAULT_JOURNAL_MAX_RETAINED_BYTES),
        "journal bytes kept after a checkpoint",
    ),
    setting(
        "MMORPG_JOURNAL_MAX_BATCHES",
        Number(DEFAULT_JOURNAL_MAX_BATCHES),
        "journal batches kept after a checkpoint",
    ),
    setting(
        "MMORPG_JOURNAL_MAX_REPLAY_TICKS",
        Number(DEFAULT_JOURNAL_MAX_REPLAY_TICKS),
        "ticks of journal replayed after a checkpoint",
    ),
    setting(
        "MMORPG_MAX_REWARD_RECEIPTS",
        Number(DEFAULT_MAX_REWARD_RECEIPTS as u64),
        "reward receipts a zone remembers (#1112)",
    ),
    setting(
        "MMORPG_MAX_TICK_GRANTS",
        Number(DEFAULT_MAX_TICK_GRANTS as u64),
        "reward grants per tick (#1112)",
    ),
    // Process hooks.
    hook(
        hooks::SHARED_ART_DIR,
        "installed host art, instead of assets/ambient beside the executable",
    ),
    hook(
        hooks::TEST_SETUP_ENDPOINT,
        "loopback signaling service for real-process tests",
    ),
    hook(
        hooks::WEBRTC_BIND_IP,
        "the interface WebRTC guests reach (default: the default route's)",
    ),
    hook(
        hooks::TEST_OFFLINE_HOST,
        "keeps a hosted world from registering with signaling (tests)",
    ),
    hook(
        hooks::CRASH_AT,
        "a named crash point a debug build aborts at",
    ),
];

/// Every problem `from_env` found, reported together.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsError(pub Vec<String>);

impl fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0.join("; "))
    }
}

impl std::error::Error for SettingsError {}

/// The zone host's settings. Database URLs may carry passwords: never log this.
#[derive(Clone)]
pub struct HostSettings {
    // Serving: every host mode.
    /// `MMORPG_ZONE_IDS`, comma-separated (default `1`).
    pub zone_ids: Vec<ZoneId>,
    /// `MMORPG_PORT`: the WebTransport UDP port.
    pub port: u16,
    /// `MMORPG_STATUS_PORT`: the host status TCP port.
    pub status_port: u16,
    /// `MMORPG_RECONNECT_GRACE_TICKS`.
    pub reconnect_grace_ticks: u64,
    /// `MMORPG_DRAIN_GRACE_MS`.
    pub drain_grace_ms: u64,
    /// `MMORPG_CERT_PEM` / `MMORPG_KEY_PEM`.
    pub certificate_pem: PathBuf,
    pub private_key_pem: PathBuf,
    /// `MMORPG_ROUTE_PREFIX`.
    pub route_prefix: BrowserRoutePrefix,
    /// `MMORPG_BIND_IP`: loopback unless it names an address (#1141).
    pub bind_ip: IpAddr,
    /// `MMORPG_RECOVERY_DIR` / `MMORPG_CHARACTER_DIR`: the file development hosts.
    pub recovery_dir: Option<PathBuf>,
    pub character_dir: Option<PathBuf>,
    /// `MMORPG_WORLD_INVITES`: a dedicated world's invitation directory (#1353).
    pub world_invites: Option<PathBuf>,
    /// `MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS=1` (#1141).
    pub allow_unauthenticated_claims: bool,
    /// `MMORPG_OIDC_ISSUER` and `MMORPG_OIDC_AUDIENCE` together, or neither;
    /// `MMORPG_OIDC_JWKS_URI` optionally (#1354, ADR 0017). Validated.
    pub oidc: Option<OidcSettings>,
    /// `MMORPG_ALLOWED_ORIGINS`, comma-separated: the browser origins an account host admits.
    pub allowed_origins: Option<BrowserOriginAllowlist>,

    // Which host: the production durable host, the trusted-LAN handoff host, or a file host.
    /// `MMORPG_PERSISTENCE_MODE`, as written (an empty value is refused by the durable host).
    pub persistence_mode: Option<String>,
    /// `MMORPG_HANDOFF_DATABASE_URL`: the trusted-LAN handoff host's one database.
    pub handoff_database_url: Option<String>,

    // Databases and operator commands.
    /// `MMORPG_COORDINATOR_DATABASE_URL`.
    pub coordinator_database_url: Option<String>,
    /// `MMORPG_ZONE_DATABASE_URL`.
    pub zone_database_url: Option<String>,
    /// `MMORPG_MIGRATION_DATABASE_URL`, as written (the steps refuse an empty one).
    pub migration_database_url: Option<String>,
    /// `MMORPG_DIRECTORY_RESET=1` (`repair-directories`).
    pub directory_reset: bool,
    /// `MMORPG_COORDINATOR_STANDBY_URL` / `MMORPG_CHARACTER_STANDBY_URL` /
    /// `MMORPG_ZONE_STANDBY_URL`, as written.
    pub coordinator_standby_url: Option<String>,
    pub character_standby_url: Option<String>,
    pub zone_standby_url: Option<String>,
    /// `MMORPG_PROFILE_CHARACTER` / `MMORPG_EXPECTED_ZONE_EPOCH`, as written.
    pub profile_character: Option<String>,
    pub expected_zone_epoch: Option<String>,

    // The route service (`--route-service`, #1356).
    /// `MMORPG_ROUTES_DATABASE_URL`.
    pub routes_database_url: Option<String>,
    /// `MMORPG_ROUTES_PORT`.
    pub routes_port: u16,
    /// `MMORPG_START_ZONE`.
    pub start_zone: ZoneId,

    // Durable hosts: grants and handoff.
    /// `MMORPG_HOST_ID`, as written.
    pub host_id: Option<String>,
    /// `MMORPG_GRANT_TTL_MS` (the production host also requires it positive).
    pub grant_ttl_ms: u64,
    /// `MMORPG_GRANT_RENEW_MS` (production host).
    pub grant_renew_ms: u64,
    /// `MMORPG_CONFIRM_SOURCE_STOPPED=1`.
    pub confirm_source_stopped: bool,
    /// `MMORPG_ZONE_ROUTES`: `zone=link@session,…`, each peer zone's transfer link and the
    /// session route its clients connect to.
    pub zone_routes: BTreeMap<ZoneId, ZoneRoute>,
    /// `MMORPG_HANDOFF_TIMEOUT_MS`.
    pub handoff_timeout_ms: u64,
    /// `MMORPG_DEPTHS_GRACE_MS`: how long an emptied Redbrand Depths run stays resumable.
    pub depths_grace_ms: u64,
    /// `MMORPG_TRANSFER_LINK`, as written: see the two accessors.
    transfer_link: Option<String>,
    /// `MMORPG_CHECKPOINT_DIR`, as given: see the two accessors.
    checkpoint_dir: Option<OsString>,

    /// What both durable hosts' storage reads.
    pub durable: DurableSettings,
}

/// What both durable hosts' storage and pacing read (`persistence::serving`), the
/// production host's and the trusted-LAN handoff host's alike.
#[derive(Clone)]
pub struct DurableSettings {
    /// `MMORPG_PERSISTENCE_TIMEOUT_MS` (durable hosts require it positive; the route
    /// service does not).
    pub persistence_timeout_ms: u64,
    /// `MMORPG_COMMIT_TIMEOUT_MS`.
    pub commit_timeout_ms: u64,
    /// `MMORPG_CHECKPOINT_INTERVAL_TICKS`: how often a zone snapshots (ADR 0023).
    pub checkpoint_interval_ticks: u64,
    /// `MMORPG_EMPTY_ZONE_GRACE_MS`: a proposed grace before an empty zone suspends.
    pub empty_zone_grace_ms: Option<u64>,
    /// `MMORPG_OPERATOR_DIR`: the operator control's directory (#1358).
    pub operator_dir: Option<PathBuf>,
    /// `MMORPG_MAX_UNCOMMITTED_MS` (#1449): checked against `outbox::MAX_UNCOMMITTED` by
    /// the host.
    pub max_uncommitted_ms: u64,
    /// `MMORPG_CHECKPOINT_MAX_SNAPSHOT_BYTES` (range-checked by the host).
    pub checkpoint_max_snapshot_bytes: usize,
    /// `MMORPG_CRASH_LOSS`, as written (ADR 0023; parsed by the host).
    pub crash_loss: Option<String>,
    /// `MMORPG_WAL_DIR` / `MMORPG_WAL_SYNC_MS` (`selective` and `wal`) and
    /// `MMORPG_WAL_TRANSIENT_TICKS` (`selective`).
    pub wal_dir: Option<PathBuf>,
    pub wal_sync_ms: u64,
    pub wal_transient_ticks: u64,
    /// `MMORPG_PUBLIC_URL` / `MMORPG_HOST_HEARTBEAT_TTL_MS`: global routing (#1356).
    pub public_url: Option<String>,
    pub host_heartbeat_ttl_ms: u64,
    /// `MMORPG_CHECKPOINT_S3_ENDPOINT` / `_BUCKET` as written, `_REGION`, and
    /// `MMORPG_CHECKPOINT_ALLOW_HTTP=1`.
    pub checkpoint_s3_endpoint: Option<String>,
    pub checkpoint_s3_bucket: Option<String>,
    pub checkpoint_s3_region: String,
    pub checkpoint_allow_http: bool,
    /// `MMORPG_CHECKPOINT_MAX_COMPRESSED_BYTES` / `_MAX_DECODED_BYTES` / `_TIMEOUT_MS`.
    pub checkpoint_max_compressed_bytes: usize,
    pub checkpoint_max_decoded_bytes: usize,
    pub checkpoint_timeout_ms: u64,
    /// `MMORPG_JOURNAL_MAX_BATCH_BYTES` / `_MAX_RETAINED_BYTES` / `_MAX_BATCHES` /
    /// `_MAX_REPLAY_TICKS`.
    pub journal_max_batch_bytes: u64,
    pub journal_max_retained_bytes: u64,
    pub journal_max_batches: u64,
    pub journal_max_replay_ticks: u64,
    /// `MMORPG_MAX_REWARD_RECEIPTS` / `MMORPG_MAX_TICK_GRANTS` (#1112).
    pub max_reward_receipts: u32,
    pub max_tick_grants: u16,
    /// `MMORPG_DIAGNOSTICS_*` (#1496): `None` unless `MMORPG_DIAGNOSTICS_DIR` is set.
    pub diagnostics: Option<DiagnosticsConfig>,
}

impl HostSettings {
    /// The host's settings from its environment.
    pub fn from_env() -> Result<Self, SettingsError> {
        Self::from_lookup(&|name| std::env::var_os(name))
    }

    /// Every setting at its default, as with an empty environment.
    #[must_use]
    pub fn defaults() -> Self {
        let Ok(settings) = Self::from_lookup(&|_| None) else {
            unreachable!("the defaults parse")
        };
        settings
    }

    /// The settings `lookup` names, which answers a variable's value as the environment would.
    pub fn from_lookup(lookup: &dyn Fn(&str) -> Option<OsString>) -> Result<Self, SettingsError> {
        let mut read = Reader {
            lookup,
            problems: Vec::new(),
        };
        let zone_ids = read.string("MMORPG_ZONE_IDS", DEFAULT_ZONE_IDS);
        let zone_ids = read.checked(parse_zone_ids(&zone_ids)).unwrap_or_default();
        let route_prefix = read.string("MMORPG_ROUTE_PREFIX", DEFAULT_ROUTE_PREFIX);
        let route_prefix = read.checked(
            BrowserRoutePrefix::new(route_prefix)
                .map_err(|error| format!("MMORPG_ROUTE_PREFIX: {error}")),
        );
        let bind_ip = read.optional("MMORPG_BIND_IP");
        let bind_ip = read.checked(parse_bind_ip(bind_ip.as_deref()));
        let oidc = read_oidc(&mut read);
        let allowed_origins = read.optional("MMORPG_ALLOWED_ORIGINS").and_then(|value| {
            read.checked(
                BrowserOriginAllowlist::new(value.split(',').map(str::trim))
                    .map_err(|error| format!("MMORPG_ALLOWED_ORIGINS: {error}")),
            )
        });
        let zone_routes = read.string("MMORPG_ZONE_ROUTES", "");
        let zone_routes = read
            .checked(parse_zone_routes(&zone_routes))
            .unwrap_or_default();
        let durable = DurableSettings::read(&mut read);
        let settings = |route_prefix, bind_ip, read: &mut Reader<'_>| Self {
            zone_ids,
            port: read.number("MMORPG_PORT", DEFAULT_PORT),
            status_port: read.number("MMORPG_STATUS_PORT", DEFAULT_STATUS_PORT),
            reconnect_grace_ticks: read.number(
                "MMORPG_RECONNECT_GRACE_TICKS",
                DEFAULT_RECONNECT_GRACE_TICKS,
            ),
            drain_grace_ms: read.number("MMORPG_DRAIN_GRACE_MS", DEFAULT_DRAIN_GRACE_MS),
            certificate_pem: PathBuf::from(read.string("MMORPG_CERT_PEM", DEFAULT_CERT_PEM)),
            private_key_pem: PathBuf::from(read.string("MMORPG_KEY_PEM", DEFAULT_KEY_PEM)),
            route_prefix,
            bind_ip,
            recovery_dir: read.path("MMORPG_RECOVERY_DIR"),
            character_dir: read.path("MMORPG_CHARACTER_DIR"),
            world_invites: read.path("MMORPG_WORLD_INVITES"),
            allow_unauthenticated_claims: read.flag("MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS"),
            oidc,
            allowed_origins,
            persistence_mode: read.text("MMORPG_PERSISTENCE_MODE"),
            handoff_database_url: read.optional("MMORPG_HANDOFF_DATABASE_URL"),
            coordinator_database_url: read.optional("MMORPG_COORDINATOR_DATABASE_URL"),
            zone_database_url: read.optional("MMORPG_ZONE_DATABASE_URL"),
            migration_database_url: read.text("MMORPG_MIGRATION_DATABASE_URL"),
            directory_reset: read.flag("MMORPG_DIRECTORY_RESET"),
            coordinator_standby_url: read.text("MMORPG_COORDINATOR_STANDBY_URL"),
            character_standby_url: read.text("MMORPG_CHARACTER_STANDBY_URL"),
            zone_standby_url: read.text("MMORPG_ZONE_STANDBY_URL"),
            profile_character: read.text("MMORPG_PROFILE_CHARACTER"),
            expected_zone_epoch: read.text("MMORPG_EXPECTED_ZONE_EPOCH"),
            routes_database_url: read.optional("MMORPG_ROUTES_DATABASE_URL"),
            routes_port: read.number("MMORPG_ROUTES_PORT", DEFAULT_ROUTES_PORT),
            start_zone: ZoneId::new(read.number("MMORPG_START_ZONE", DEFAULT_START_ZONE)),
            host_id: read.text("MMORPG_HOST_ID"),
            grant_ttl_ms: read.number("MMORPG_GRANT_TTL_MS", DEFAULT_GRANT_TTL_MS),
            grant_renew_ms: read.number("MMORPG_GRANT_RENEW_MS", DEFAULT_GRANT_RENEW_MS),
            confirm_source_stopped: read.flag("MMORPG_CONFIRM_SOURCE_STOPPED"),
            zone_routes,
            handoff_timeout_ms: read
                .number("MMORPG_HANDOFF_TIMEOUT_MS", DEFAULT_HANDOFF_TIMEOUT_MS),
            depths_grace_ms: read.number("MMORPG_DEPTHS_GRACE_MS", DEFAULT_DEPTHS_GRACE_MS),
            transfer_link: read.text("MMORPG_TRANSFER_LINK"),
            checkpoint_dir: read.os("MMORPG_CHECKPOINT_DIR"),
            durable,
        };
        let settings = match (route_prefix, bind_ip) {
            (Some(route_prefix), Some(bind_ip)) => Some(settings(route_prefix, bind_ip, &mut read)),
            _ => None,
        };
        match settings {
            Some(settings) if read.problems.is_empty() => Ok(settings),
            _ => Err(SettingsError(read.problems)),
        }
    }

    /// Whether this is a durable host: the production one (`MMORPG_PERSISTENCE_MODE`) or the
    /// trusted-LAN handoff host (`MMORPG_HANDOFF_DATABASE_URL`).
    #[must_use]
    pub fn durable_host(&self) -> bool {
        self.persistence_mode.is_some() || self.handoff_database_url.is_some()
    }

    /// `MMORPG_TRANSFER_LINK` on the production durable host (`MMORPG_PERSISTENCE_MODE`):
    /// it switches cross-zone handoff on (#1139). Unset leaves handoff off; empty is refused.
    pub fn durable_transfer_link(&self) -> Result<Option<String>, String> {
        match self.transfer_link.as_deref() {
            Some("") => Err("MMORPG_TRANSFER_LINK must not be empty".into()),
            link => Ok(link.map(str::to_owned)),
        }
    }

    /// `MMORPG_TRANSFER_LINK` on the trusted-LAN handoff host (`MMORPG_HANDOFF_DATABASE_URL`),
    /// which always hands characters off: it only moves the link's listener, by default
    /// `127.0.0.1:4500`, and is taken as written.
    #[must_use]
    pub fn handoff_transfer_link(&self) -> String {
        self.transfer_link
            .clone()
            .unwrap_or_else(|| DEFAULT_TRANSFER_LINK.to_owned())
    }

    /// `MMORPG_CHECKPOINT_DIR` for the upgrade step, taken as given.
    #[must_use]
    pub fn upgrade_checkpoint_dir(&self) -> Option<PathBuf> {
        self.checkpoint_dir.clone().map(PathBuf::from)
    }

    /// `MMORPG_CHECKPOINT_DIR` on the trusted-LAN handoff host: a non-empty UTF-8 path.
    pub fn handoff_checkpoint_dir(&self) -> Result<Option<PathBuf>, String> {
        let Some(value) = &self.checkpoint_dir else {
            return Ok(None);
        };
        match value.to_str() {
            Some("") => Err("MMORPG_CHECKPOINT_DIR must not be empty".into()),
            Some(path) => Ok(Some(PathBuf::from(path))),
            None => Err("MMORPG_CHECKPOINT_DIR is invalid: not valid unicode".into()),
        }
    }
}

impl DurableSettings {
    fn read(read: &mut Reader<'_>) -> Self {
        let uncommitted_window_ms = read.optional_number("MMORPG_MAX_UNCOMMITTED_MS");
        let diagnostics = read
            .os("MMORPG_DIAGNOSTICS_DIR")
            .map(|directory| DiagnosticsConfig {
                directory: PathBuf::from(directory),
                automatic: read.zero_or_one("MMORPG_DIAGNOSTICS_AUTO", true),
                cpu_stacks: read.zero_or_one("MMORPG_DIAGNOSTICS_CPU_STACKS", true),
                scenario: read.text("MMORPG_DIAGNOSTICS_SCENARIO").and_then(|value| {
                    read.checked(
                        label(&value)
                            .map_err(|cause| format!("MMORPG_DIAGNOSTICS_SCENARIO: {cause}")),
                    )
                }),
                replay: read.zero_or_one("MMORPG_DIAGNOSTICS_REPLAY", false),
                uncommitted_window_ms,
            });
        Self {
            persistence_timeout_ms: read.number(
                "MMORPG_PERSISTENCE_TIMEOUT_MS",
                DEFAULT_PERSISTENCE_TIMEOUT_MS,
            ),
            commit_timeout_ms: read.number("MMORPG_COMMIT_TIMEOUT_MS", DEFAULT_COMMIT_TIMEOUT_MS),
            checkpoint_interval_ticks: read.number(
                "MMORPG_CHECKPOINT_INTERVAL_TICKS",
                DEFAULT_CHECKPOINT_INTERVAL_TICKS,
            ),
            empty_zone_grace_ms: read.optional_number("MMORPG_EMPTY_ZONE_GRACE_MS"),
            operator_dir: read.os("MMORPG_OPERATOR_DIR").map(PathBuf::from),
            max_uncommitted_ms: uncommitted_window_ms.unwrap_or(DEFAULT_MAX_UNCOMMITTED_MS),
            checkpoint_max_snapshot_bytes: read.number(
                "MMORPG_CHECKPOINT_MAX_SNAPSHOT_BYTES",
                DEFAULT_CHECKPOINT_MAX_SNAPSHOT_BYTES,
            ),
            crash_loss: read.text("MMORPG_CRASH_LOSS"),
            wal_dir: read.os("MMORPG_WAL_DIR").map(PathBuf::from),
            wal_sync_ms: read.number("MMORPG_WAL_SYNC_MS", DEFAULT_WAL_SYNC_MS),
            wal_transient_ticks: read
                .number("MMORPG_WAL_TRANSIENT_TICKS", DEFAULT_WAL_TRANSIENT_TICKS),
            public_url: read.text("MMORPG_PUBLIC_URL"),
            host_heartbeat_ttl_ms: read.number(
                "MMORPG_HOST_HEARTBEAT_TTL_MS",
                DEFAULT_HOST_HEARTBEAT_TTL_MS,
            ),
            checkpoint_s3_endpoint: read.text("MMORPG_CHECKPOINT_S3_ENDPOINT"),
            checkpoint_s3_bucket: read.text("MMORPG_CHECKPOINT_S3_BUCKET"),
            checkpoint_s3_region: read
                .string("MMORPG_CHECKPOINT_S3_REGION", DEFAULT_CHECKPOINT_S3_REGION),
            checkpoint_allow_http: read.flag("MMORPG_CHECKPOINT_ALLOW_HTTP"),
            checkpoint_max_compressed_bytes: read.number(
                "MMORPG_CHECKPOINT_MAX_COMPRESSED_BYTES",
                DEFAULT_CHECKPOINT_MAX_COMPRESSED_BYTES,
            ),
            checkpoint_max_decoded_bytes: read.number(
                "MMORPG_CHECKPOINT_MAX_DECODED_BYTES",
                DEFAULT_CHECKPOINT_MAX_DECODED_BYTES,
            ),
            checkpoint_timeout_ms: read.number(
                "MMORPG_CHECKPOINT_TIMEOUT_MS",
                DEFAULT_CHECKPOINT_TIMEOUT_MS,
            ),
            journal_max_batch_bytes: read.number(
                "MMORPG_JOURNAL_MAX_BATCH_BYTES",
                DEFAULT_JOURNAL_MAX_BATCH_BYTES,
            ),
            journal_max_retained_bytes: read.number(
                "MMORPG_JOURNAL_MAX_RETAINED_BYTES",
                DEFAULT_JOURNAL_MAX_RETAINED_BYTES,
            ),
            journal_max_batches: read
                .number("MMORPG_JOURNAL_MAX_BATCHES", DEFAULT_JOURNAL_MAX_BATCHES),
            journal_max_replay_ticks: read.number(
                "MMORPG_JOURNAL_MAX_REPLAY_TICKS",
                DEFAULT_JOURNAL_MAX_REPLAY_TICKS,
            ),
            max_reward_receipts: read
                .number("MMORPG_MAX_REWARD_RECEIPTS", DEFAULT_MAX_REWARD_RECEIPTS),
            max_tick_grants: read.number("MMORPG_MAX_TICK_GRANTS", DEFAULT_MAX_TICK_GRANTS),
            diagnostics,
        }
    }
}

/// The deployment's OpenID Connect issuer (#1354, ADR 0017): `MMORPG_OIDC_ISSUER` and
/// `MMORPG_OIDC_AUDIENCE` together, or neither; `MMORPG_OIDC_JWKS_URI` optionally.
fn read_oidc(read: &mut Reader<'_>) -> Option<OidcSettings> {
    let issuer = read.optional("MMORPG_OIDC_ISSUER");
    let audience = read.optional("MMORPG_OIDC_AUDIENCE");
    let jwks_uri = read.optional("MMORPG_OIDC_JWKS_URI");
    let settings = match (issuer, audience) {
        (None, None) if jwks_uri.is_none() => return None,
        (Some(issuer), Some(audience)) => OidcSettings {
            issuer,
            audience,
            jwks_uri,
        },
        _ => {
            read.problems.push(
                "account authentication needs both MMORPG_OIDC_ISSUER and MMORPG_OIDC_AUDIENCE"
                    .into(),
            );
            return None;
        }
    };
    read.checked(settings.validate())?;
    Some(settings)
}

/// `MMORPG_ZONE_IDS`: comma-separated zone ids, in order.
pub fn parse_zone_ids(value: &str) -> Result<Vec<ZoneId>, String> {
    if value.is_empty() {
        return Err("MMORPG_ZONE_IDS must not be empty".to_owned());
    }
    value
        .split(',')
        .map(|raw| {
            raw.parse::<u32>().map(ZoneId::new).map_err(|error| {
                format!("MMORPG_ZONE_IDS contains invalid zone id {raw:?}: {error}")
            })
        })
        .collect()
}

/// `MMORPG_ZONE_ROUTES`, `zone=link@session,…`: each peer zone's transfer link
/// (`host:port`) and the session route its clients connect to.
pub fn parse_zone_routes(value: &str) -> Result<BTreeMap<ZoneId, ZoneRoute>, String> {
    value
        .split(',')
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let invalid =
                || format!("MMORPG_ZONE_ROUTES entry {entry:?} is not zone=host:port@route");
            let (zone, route) = entry.split_once('=').ok_or_else(invalid)?;
            let (link, session) = route.split_once('@').ok_or_else(invalid)?;
            let zone = zone.parse::<u32>().map_err(|_| invalid())?;
            if link.is_empty() || session.is_empty() {
                return Err(invalid());
            }
            Ok((
                ZoneId::new(zone),
                ZoneRoute {
                    link: link.to_owned(),
                    session: session.to_owned(),
                },
            ))
        })
        .collect()
}

/// The address the host serves on: loopback unless `MMORPG_BIND_IP` names one (#1141).
pub fn parse_bind_ip(value: Option<&str>) -> Result<IpAddr, String> {
    let value = value.unwrap_or(DEFAULT_BIND_IP);
    value
        .parse()
        .map_err(|error| format!("MMORPG_BIND_IP {value:?} is not an IP address: {error}"))
}

/// Reads variables through a lookup and collects every problem instead of stopping at the
/// first. A value that fails to parse falls back to its default; the problem refuses the
/// settings as a whole.
struct Reader<'a> {
    lookup: &'a dyn Fn(&str) -> Option<OsString>,
    problems: Vec<String>,
}

impl Reader<'_> {
    /// The value as given, any bytes and empty included.
    fn os(&self, name: &str) -> Option<OsString> {
        (self.lookup)(name)
    }

    /// The value as written, empty included; it must be UTF-8.
    fn text(&mut self, name: &str) -> Option<String> {
        match self.os(name)?.into_string() {
            Ok(value) => Some(value),
            Err(_) => {
                self.problems
                    .push(format!("{name} is invalid: not valid unicode"));
                None
            }
        }
    }

    /// Unset is `None`; an empty value is refused.
    fn optional(&mut self, name: &str) -> Option<String> {
        let value = self.text(name)?;
        if value.is_empty() {
            self.problems.push(format!("{name} must not be empty"));
            return None;
        }
        Some(value)
    }

    fn path(&mut self, name: &str) -> Option<PathBuf> {
        self.optional(name).map(PathBuf::from)
    }

    fn string(&mut self, name: &str, default: &str) -> String {
        self.text(name).unwrap_or_else(|| default.to_owned())
    }

    /// On only when exactly `1`.
    fn flag(&mut self, name: &str) -> bool {
        self.text(name).as_deref() == Some("1")
    }

    /// `0` or `1`, `default` when unset.
    fn zero_or_one(&mut self, name: &str, default: bool) -> bool {
        match self.text(name).as_deref() {
            None => default,
            Some("1") => true,
            Some("0") => false,
            Some(_) => {
                self.problems.push(format!("{name} must be 0 or 1"));
                default
            }
        }
    }

    fn number<T>(&mut self, name: &str, default: T) -> T
    where
        T: FromStr,
        T::Err: fmt::Display,
    {
        self.optional_number(name).unwrap_or(default)
    }

    fn optional_number<T>(&mut self, name: &str) -> Option<T>
    where
        T: FromStr,
        T::Err: fmt::Display,
    {
        let value = self.text(name)?;
        self.checked(
            value
                .parse()
                .map_err(|error| format!("{name} is invalid: {error}")),
        )
    }

    fn checked<T>(&mut self, value: Result<T, String>) -> Option<T> {
        value.map_err(|problem| self.problems.push(problem)).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;
    use std::time::Duration;

    fn from(pairs: &[(&str, &str)]) -> Result<HostSettings, SettingsError> {
        let map: BTreeMap<String, OsString> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect();
        HostSettings::from_lookup(&|name| map.get(name).cloned())
    }

    /// The defaults an empty environment gives, written out: changing one is a deliberate,
    /// documented operator-facing change (docs/NATIVE_CLIENT.md, greyhaven.env.example).
    #[test]
    fn an_empty_environment_gives_the_documented_defaults() {
        let settings = from(&[]).unwrap();
        let durable = &settings.durable;
        let numbers: [(&str, u64, u64); 24] = [
            ("MMORPG_PORT", settings.port.into(), 4433),
            ("MMORPG_STATUS_PORT", settings.status_port.into(), 8080),
            (
                "MMORPG_RECONNECT_GRACE_TICKS",
                settings.reconnect_grace_ticks,
                1200,
            ),
            ("MMORPG_DRAIN_GRACE_MS", settings.drain_grace_ms, 500),
            ("MMORPG_ROUTES_PORT", settings.routes_port.into(), 8443),
            ("MMORPG_START_ZONE", settings.start_zone.get().into(), 1),
            ("MMORPG_GRANT_TTL_MS", settings.grant_ttl_ms, 30_000),
            ("MMORPG_GRANT_RENEW_MS", settings.grant_renew_ms, 10_000),
            (
                "MMORPG_HANDOFF_TIMEOUT_MS",
                settings.handoff_timeout_ms,
                2_000,
            ),
            ("MMORPG_DEPTHS_GRACE_MS", settings.depths_grace_ms, 900_000),
            (
                "MMORPG_PERSISTENCE_TIMEOUT_MS",
                durable.persistence_timeout_ms,
                5_000,
            ),
            (
                "MMORPG_COMMIT_TIMEOUT_MS",
                durable.commit_timeout_ms,
                25_000,
            ),
            (
                "MMORPG_CHECKPOINT_INTERVAL_TICKS",
                durable.checkpoint_interval_ticks,
                600,
            ),
            (
                "MMORPG_MAX_UNCOMMITTED_MS",
                durable.max_uncommitted_ms,
                1_000,
            ),
            (
                "MMORPG_CHECKPOINT_MAX_SNAPSHOT_BYTES",
                durable.checkpoint_max_snapshot_bytes as u64,
                8 * 1024 * 1024,
            ),
            ("MMORPG_WAL_SYNC_MS", durable.wal_sync_ms, 100),
            (
                "MMORPG_WAL_TRANSIENT_TICKS",
                durable.wal_transient_ticks,
                300,
            ),
            (
                "MMORPG_HOST_HEARTBEAT_TTL_MS",
                durable.host_heartbeat_ttl_ms,
                15_000,
            ),
            (
                "MMORPG_CHECKPOINT_MAX_COMPRESSED_BYTES",
                durable.checkpoint_max_compressed_bytes as u64,
                16 * 1024 * 1024,
            ),
            (
                "MMORPG_CHECKPOINT_MAX_DECODED_BYTES",
                durable.checkpoint_max_decoded_bytes as u64,
                64 * 1024 * 1024,
            ),
            (
                "MMORPG_CHECKPOINT_TIMEOUT_MS",
                durable.checkpoint_timeout_ms,
                5_000,
            ),
            (
                "MMORPG_JOURNAL_MAX_BATCH_BYTES",
                durable.journal_max_batch_bytes,
                16 * 1024 * 1024,
            ),
            (
                "MMORPG_JOURNAL_MAX_BATCHES",
                durable.journal_max_batches,
                900,
            ),
            (
                "MMORPG_JOURNAL_MAX_REPLAY_TICKS",
                durable.journal_max_replay_ticks,
                1_800,
            ),
        ];
        for (name, actual, expected) in numbers {
            assert_eq!(actual, expected, "{name}");
        }
        assert_eq!(durable.journal_max_retained_bytes, 64 * 1024 * 1024);
        assert_eq!(
            durable.max_reward_receipts,
            mmorpg_core::DEFAULT_MAX_KNOWN_RECEIPTS
        );
        assert_eq!(
            durable.max_tick_grants,
            mmorpg_core::DEFAULT_MAX_TICK_GRANTS
        );
        assert_eq!(durable.checkpoint_s3_region, "us-east-1");
        assert_eq!(settings.zone_ids, vec![ZoneId::new(1)]);
        assert_eq!(settings.certificate_pem, PathBuf::from("cert.pem"));
        assert_eq!(settings.private_key_pem, PathBuf::from("key.pem"));
        assert_eq!(
            settings.route_prefix,
            BrowserRoutePrefix::new("/game").unwrap()
        );
        assert_eq!(settings.bind_ip, IpAddr::from(Ipv4Addr::LOCALHOST));
        assert_eq!(settings.handoff_transfer_link(), "127.0.0.1:4500");
        assert_eq!(settings.durable_transfer_link(), Ok(None));
        assert!(settings.zone_routes.is_empty());
        // Unset optional settings stay unset, and flags off.
        assert!(!settings.durable_host());
        assert!(settings.oidc.is_none() && settings.allowed_origins.is_none());
        assert!(settings.recovery_dir.is_none() && settings.character_dir.is_none());
        assert!(settings.world_invites.is_none() && settings.host_id.is_none());
        assert!(settings.upgrade_checkpoint_dir().is_none());
        assert!(!settings.allow_unauthenticated_claims && !settings.confirm_source_stopped);
        assert!(!settings.directory_reset && !durable.checkpoint_allow_http);
        assert!(durable.crash_loss.is_none() && durable.wal_dir.is_none());
        assert!(durable.public_url.is_none() && durable.operator_dir.is_none());
        assert!(durable.empty_zone_grace_ms.is_none() && durable.diagnostics.is_none());
        // The local world serves with these defaults.
        assert_eq!(
            HostSettings::defaults().reconnect_grace_ticks,
            settings.reconnect_grace_ticks
        );
        assert_eq!(
            Duration::from_millis(settings.drain_grace_ms),
            Duration::from_millis(500)
        );
    }

    #[test]
    fn configured_values_replace_the_defaults() {
        let settings = from(&[
            ("MMORPG_ZONE_IDS", "7,11"),
            ("MMORPG_PORT", "5000"),
            ("MMORPG_BIND_IP", "192.168.1.20"),
            ("MMORPG_PERSISTENCE_MODE", "recover"),
            ("MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS", "1"),
            ("MMORPG_CONFIRM_SOURCE_STOPPED", "yes"),
            ("MMORPG_MAX_UNCOMMITTED_MS", "250"),
            ("MMORPG_DIAGNOSTICS_DIR", "/tmp/incidents"),
            ("MMORPG_DIAGNOSTICS_AUTO", "0"),
            ("MMORPG_DIAGNOSTICS_SCENARIO", "crowd:16"),
            (
                "MMORPG_ZONE_ROUTES",
                "902=10.0.0.2:4500@https://10.0.0.2:4433/game",
            ),
            ("MMORPG_HOST_ID", ""),
        ])
        .unwrap();
        assert_eq!(settings.zone_ids, vec![ZoneId::new(7), ZoneId::new(11)]);
        assert_eq!(settings.port, 5000);
        assert_eq!(
            settings.bind_ip,
            IpAddr::from(Ipv4Addr::new(192, 168, 1, 20))
        );
        assert!(settings.durable_host());
        assert!(settings.allow_unauthenticated_claims);
        // Flags are on only for exactly `1`.
        assert!(!settings.confirm_source_stopped);
        assert_eq!(settings.durable.max_uncommitted_ms, 250);
        let diagnostics = settings.durable.diagnostics.as_ref().unwrap();
        assert!(!diagnostics.automatic && diagnostics.cpu_stacks && !diagnostics.replay);
        assert_eq!(diagnostics.scenario.as_deref(), Some("crowd:16"));
        assert_eq!(diagnostics.uncommitted_window_ms, Some(250));
        assert_eq!(
            settings.zone_routes[&ZoneId::new(902)].link,
            "10.0.0.2:4500"
        );
        // Kept as written: the host refuses an empty host ID with its own message.
        assert_eq!(settings.host_id.as_deref(), Some(""));
    }

    #[test]
    fn every_problem_is_reported_together() {
        let error = from(&[
            ("MMORPG_PORT", "many"),
            ("MMORPG_ZONE_IDS", "7,"),
            ("MMORPG_BIND_IP", ""),
            ("MMORPG_OIDC_ISSUER", "https://accounts.example"),
            ("MMORPG_DIAGNOSTICS_DIR", "d"),
            ("MMORPG_DIAGNOSTICS_REPLAY", "yes"),
        ])
        .err()
        .unwrap();
        let problems = error.0.join("\n");
        for expected in [
            "MMORPG_PORT is invalid",
            "MMORPG_ZONE_IDS contains invalid zone id",
            "MMORPG_BIND_IP must not be empty",
            "needs both MMORPG_OIDC_ISSUER and MMORPG_OIDC_AUDIENCE",
            "MMORPG_DIAGNOSTICS_REPLAY must be 0 or 1",
        ] {
            assert!(problems.contains(expected), "{expected}: {problems}");
        }
        assert_eq!(error.0.len(), 5, "{problems}");
    }

    /// `MMORPG_TRANSFER_LINK` keeps its two meanings: on the production durable host it
    /// switches handoff on and may not be empty; the trusted-LAN host takes it as written.
    #[test]
    fn the_transfer_link_means_one_thing_per_host() {
        let link = from(&[("MMORPG_TRANSFER_LINK", "10.0.0.1:4600")]).unwrap();
        assert_eq!(
            link.durable_transfer_link(),
            Ok(Some("10.0.0.1:4600".into()))
        );
        assert_eq!(link.handoff_transfer_link(), "10.0.0.1:4600");
        let empty = from(&[("MMORPG_TRANSFER_LINK", "")]).unwrap();
        assert!(empty.durable_transfer_link().is_err());
        assert_eq!(empty.handoff_transfer_link(), "");
    }

    #[test]
    fn the_checkpoint_directory_is_checked_only_by_the_handoff_host() {
        let empty = from(&[("MMORPG_CHECKPOINT_DIR", "")]).unwrap();
        assert_eq!(empty.upgrade_checkpoint_dir(), Some(PathBuf::new()));
        assert!(empty.handoff_checkpoint_dir().is_err());
        let set = from(&[("MMORPG_CHECKPOINT_DIR", "/srv/checkpoints")]).unwrap();
        assert_eq!(
            set.handoff_checkpoint_dir(),
            Ok(Some(PathBuf::from("/srv/checkpoints")))
        );
    }

    /// `HOST_ENV` names exactly what the host reads: every lookup `from_lookup` makes (the
    /// diagnostics settings only once `MMORPG_DIAGNOSTICS_DIR` is set) and the hooks.
    #[test]
    fn the_declared_environment_is_what_the_host_reads() {
        let looked_up = std::cell::RefCell::new(std::collections::BTreeSet::new());
        for diagnostics in [None, Some("incidents")] {
            let _ = HostSettings::from_lookup(&|name| {
                looked_up.borrow_mut().insert(name.to_owned());
                diagnostics
                    .filter(|_| name == "MMORPG_DIAGNOSTICS_DIR")
                    .map(OsString::from)
            });
        }
        let declared = |kinds: &[EnvKind]| {
            HOST_ENV
                .iter()
                .filter(|setting| kinds.contains(&setting.kind))
                .map(|setting| setting.name.to_owned())
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(
            declared(&[EnvKind::Setting, EnvKind::Secret]),
            looked_up.into_inner()
        );
        let hook_names = [
            hooks::SHARED_ART_DIR,
            hooks::TEST_SETUP_ENDPOINT,
            hooks::WEBRTC_BIND_IP,
            hooks::TEST_OFFLINE_HOST,
            hooks::CRASH_AT,
        ];
        assert_eq!(
            declared(&[EnvKind::Hook]),
            hook_names.iter().map(|name| (*name).to_owned()).collect()
        );
        assert_eq!(
            declared(&[EnvKind::Setting, EnvKind::Secret, EnvKind::Hook]).len(),
            HOST_ENV.len(),
            "a variable is declared twice"
        );
        // Database URLs carry their login's password.
        for setting in HOST_ENV {
            let credential =
                setting.name.ends_with("DATABASE_URL") || setting.name.ends_with("STANDBY_URL");
            assert_eq!(
                credential,
                setting.kind == EnvKind::Secret,
                "{}",
                setting.name
            );
            assert!(
                !setting.default.to_string().contains(char::is_whitespace)
                    && !setting.about.contains('\n'),
                "{}",
                setting.name
            );
        }
        // The one text default not taken from a constant parses as the unset value does.
        assert_eq!(
            parse_bind_ip(Some(DEFAULT_BIND_IP)),
            Ok(IpAddr::from(Ipv4Addr::LOCALHOST))
        );
    }

    /// `deploy/greyhaven/host-env.txt` is generated from `HOST_ENV`; `greyhavenctl` passes
    /// through exactly its names and takes its defaults from it.
    /// `MMORPG_UPDATE_FIXTURES=1` rewrites it.
    #[test]
    fn the_deployment_host_env_listing_is_current() {
        let mut listing = String::from(
            "# The zone host's environment: every MMORPG_* variable it reads, its default (- unset)\n\
             # and kind (setting | secret | hook). Generated from HOST_ENV in\n\
             # crates/mmorpg-game-server/src/settings.rs; do not edit. Regenerate with\n\
             # MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-game-server --lib settings::\n\
             # greyhavenctl passes the non-secret ones through and takes their defaults from here.\n\
             # NAME DEFAULT KIND DESCRIPTION\n",
        );
        for setting in HOST_ENV {
            listing.push_str(&format!(
                "{} {} {} {}\n",
                setting.name, setting.default, setting.kind, setting.about
            ));
        }
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../deploy/greyhaven/host-env.txt");
        if std::env::var_os("MMORPG_UPDATE_FIXTURES").is_some() {
            std::fs::write(&path, &listing).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            committed == listing,
            "{} is stale; regenerate it with MMORPG_UPDATE_FIXTURES=1 cargo test -p \
             mmorpg-game-server --lib settings::",
            path.display()
        );
    }

    #[test]
    fn parses_ordered_zone_ids() {
        assert_eq!(
            parse_zone_ids("7,11,42").unwrap(),
            vec![ZoneId::new(7), ZoneId::new(11), ZoneId::new(42)]
        );
    }

    #[test]
    fn rejects_empty_and_invalid_zone_ids() {
        assert_eq!(
            parse_zone_ids("").unwrap_err(),
            "MMORPG_ZONE_IDS must not be empty"
        );
        assert!(parse_zone_ids("7,nope").is_err());
        assert!(parse_zone_ids("7,").is_err());
    }

    #[test]
    fn binds_loopback_unless_an_address_is_configured() {
        assert_eq!(
            parse_bind_ip(None).unwrap(),
            IpAddr::from(Ipv4Addr::LOCALHOST)
        );
        assert_eq!(
            parse_bind_ip(Some("192.168.1.20")).unwrap(),
            IpAddr::from(Ipv4Addr::new(192, 168, 1, 20))
        );
        assert!(parse_bind_ip(Some("::1")).unwrap().is_loopback());
        assert!(parse_bind_ip(Some("lan")).is_err());
    }

    #[test]
    fn parses_peer_zone_routes() {
        let routes =
            parse_zone_routes("902=10.0.0.2:4500@https://10.0.0.2:4433/game/matches/zone-902")
                .unwrap();
        let route = &routes[&ZoneId::new(902)];
        assert_eq!(route.link, "10.0.0.2:4500");
        assert_eq!(route.session, "https://10.0.0.2:4433/game/matches/zone-902");
        assert!(parse_zone_routes("").unwrap().is_empty());
        assert!(parse_zone_routes("902=10.0.0.2:4500").is_err());
        assert!(parse_zone_routes("x=a@b").is_err());
    }
}
