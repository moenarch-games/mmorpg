#![forbid(unsafe_code)]
use game_server::{
    BrowserRoutePrefix, DEFAULT_HOST_STATUS_PORT, MatchHostStatusConfig,
    MatchHostWebTransportConfig,
};
use mmorpg_core::{ZoneId, long_ticks_from_ms};
use mmorpg_game_server::{
    DevelopmentCharacterHostConfig, local_world, party::serve_open_zone_host,
    serve_development_character_host,
};
use std::env;
use std::error::Error;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;
use tokio::sync::mpsc;

const DEFAULT_PORT: u16 = 4433;
const DEFAULT_DRAIN_GRACE_MS: u64 = 500;
/// A disconnected player keeps its unit this long (20 s) before it leaves the zone.
const DEFAULT_RECONNECT_GRACE_TICKS: u64 = long_ticks_from_ms(20_000) as u64;
const DEFAULT_ROUTE_PREFIX: &str = "/game";
const DEFAULT_ZONE_IDS: &str = "1";
#[cfg(feature = "postgres")]
const DEFAULT_TRANSFER_LINK: &str = "127.0.0.1:4500";
#[cfg(feature = "postgres")]
const DEFAULT_GRANT_TTL_MS: u64 = 30_000;
#[cfg(feature = "postgres")]
const DEFAULT_HANDOFF_TIMEOUT_MS: u64 = 2_000;

#[derive(Clone, Debug, Eq, PartialEq)]
struct ConfigError(String);

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for ConfigError {}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if arguments.len() == 1 && arguments[0] == "--version" {
        println!("{}", serde_json::to_string_pretty(&build_identity())?);
        return Ok(());
    }
    if arguments
        .first()
        .is_some_and(|first| first == "--world-owner")
    {
        return world_owner(&arguments[1..]);
    }
    if arguments.first().is_some_and(|first| first == "--operator") {
        return operator(&arguments[1..]);
    }
    if arguments.first().is_some_and(|first| first == "--replay") {
        return replay(&arguments[1..]);
    }
    if arguments
        .first()
        .is_some_and(|first| first == "--replay-export")
    {
        return replay_export(&arguments[1..]);
    }
    if arguments.first().is_some_and(|first| first == "--account") {
        return account(&arguments[1..]);
    }
    if arguments.first().is_some_and(|first| first == "--routes") {
        return routes(&arguments[1..]);
    }
    if arguments.len() == 1 && arguments[0] == "--route-service" {
        return tokio::runtime::Runtime::new()?.block_on(route_service());
    }
    if !arguments.is_empty() {
        if arguments.len() != 2 || arguments[0] != "--local-world" {
            return Err(ConfigError(format!(
                "usage: mmorpg-zone-host [--local-world SAVE_DIRECTORY | --route-service | --version]\n       {WORLD_OWNER_USAGE}\n       {OPERATOR_USAGE}\n       {REPLAY_USAGE}\n       {ACCOUNT_USAGE}\n       {ROUTES_USAGE}"
            ))
            .into());
        }
        let directory = PathBuf::from(&arguments[1]);
        // Declare ownership before the runtime: even on failure/panic, runtime teardown
        // joins every writer before the save lock can be released.
        let mut owner = local_world::LocalWorldHost::acquire(&directory)
            .map_err(|error| ConfigError(error.to_string()))?;
        let runtime = tokio::runtime::Runtime::new()?;
        let result = runtime.block_on(serve_local_world(directory, &mut owner));
        drop(runtime);
        drop(owner);
        if let Err(error) = &result
            && local_world::is_port_conflict(error.as_ref())
        {
            // The launcher starts a fresh host on new ports.
            eprintln!("Error: {error}");
            std::process::exit(local_world::PORT_CONFLICT_EXIT_CODE);
        }
        return result;
    }
    tokio::runtime::Runtime::new()?.block_on(serve_configured_host())
}

/// What a release is (#1355): the compatibility identities a client must match and the
/// commit it was built from (`MMORPG_BUILD_COMMIT` at build time, `deploy/greyhaven`).
fn build_identity() -> serde_json::Value {
    serde_json::json!({
        "package": env!("CARGO_PKG_NAME"),
        "version": env!("CARGO_PKG_VERSION"),
        "commit": option_env!("MMORPG_BUILD_COMMIT").unwrap_or("unknown"),
        "protocolId": format!("{:08x}", mmorpg_protocol::PROTOCOL_ID),
        "greyhavenContentRevision": format!(
            "{:016x}",
            mmorpg_core::content_for_zone(ZoneId::new(1)).revision()
        ),
        "postgres": cfg!(feature = "postgres"),
    })
}

const OPERATOR_USAGE: &str = "mmorpg-zone-host --operator OPERATOR_DIRECTORY status | zone ZONE | character ID | audit [COUNT] | ledger | release CHARACTER ZONE EPOCH --actor NAME --reason TEXT [--operation ID] | drain --actor NAME --reason TEXT [--operation ID] | mark [LABEL]";

const REPLAY_USAGE: &str =
    "mmorpg-zone-host --replay SLICE | --replay-export SLICE OUT [--include-chat]";

/// Replays a playtest incident's private journal slice with game-server's verifier
/// (#1496, `docs/DIAGNOSTICS.md`) and prints the canonical state it ends in.
fn replay(arguments: &[std::ffi::OsString]) -> Result<(), Box<dyn Error>> {
    let [slice] = arguments else {
        return Err(ConfigError(format!("usage: {REPLAY_USAGE}")).into());
    };
    let answer = mmorpg_game_server::diagnostics::replay::replay_file(std::path::Path::new(slice))
        .map_err(|cause| cause.to_string())?;
    println!("{}", serde_json::to_string_pretty(&answer)?);
    Ok(())
}

/// The explicit export of a private replay slice: verified, chat refused unless
/// included, written as a new 0600 file, with the manifest of what it holds.
fn replay_export(arguments: &[std::ffi::OsString]) -> Result<(), Box<dyn Error>> {
    let (source, out, include_chat) = match arguments {
        [source, out] => (source, out, false),
        [source, out, flag] if flag == "--include-chat" => (source, out, true),
        _ => return Err(ConfigError(format!("usage: {REPLAY_USAGE}")).into()),
    };
    let manifest = mmorpg_game_server::diagnostics::replay::export(
        std::path::Path::new(source),
        std::path::Path::new(out),
        include_chat,
    )
    .map_err(|cause| cause.to_string())?;
    println!("{}", serde_json::to_string_pretty(&manifest)?);
    Ok(())
}

/// The operator's commands to the durable host serving `MMORPG_OPERATOR_DIR` (#1358,
/// ADR 0016), over its loopback operator control; run them on the host's machine.
fn operator(arguments: &[std::ffi::OsString]) -> Result<(), Box<dyn Error>> {
    use mmorpg_game_server::operations::{
        Authorization, OperatorConsole, OperatorRequest, new_operation_id,
    };
    let usage = || ConfigError(format!("usage: {OPERATOR_USAGE}"));
    let text: Vec<&str> = arguments
        .iter()
        .map(|argument| argument.to_str().ok_or_else(usage))
        .collect::<Result<_, _>>()?;
    let [directory, action, rest @ ..] = text.as_slice() else {
        return Err(usage().into());
    };
    // `--actor`, `--reason` and `--operation` of a mutation; the rest stay positional.
    let mut positional = Vec::new();
    let (mut actor, mut reason, mut operation) = (None, None, None);
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let slot = match *word {
            "--actor" => &mut actor,
            "--reason" => &mut reason,
            "--operation" => &mut operation,
            _ => {
                positional.push(*word);
                continue;
            }
        };
        *slot = Some((*words.next().ok_or_else(usage)?).to_owned());
    }
    let authorization = || -> Result<Authorization, Box<dyn Error>> {
        let authorization = Authorization {
            actor: actor.clone().ok_or_else(usage)?,
            reason: reason.clone().ok_or_else(usage)?,
            operation: match &operation {
                Some(operation) => operation.clone(),
                None => new_operation_id().map_err(|error| ConfigError(error.to_string()))?,
            },
        };
        authorization.validate().map_err(ConfigError)?;
        Ok(authorization)
    };
    let number = |word: &str| word.parse::<u64>().map_err(|_| usage());
    let request = match (*action, positional.as_slice()) {
        ("status", []) => OperatorRequest::Status,
        ("zone", [zone]) => OperatorRequest::Zone {
            zone: u32::try_from(number(zone)?).map_err(|_| usage())?,
        },
        ("character", [id]) => OperatorRequest::Character {
            character: (*id).to_owned(),
        },
        ("audit", []) => OperatorRequest::Audit { limit: 20 },
        ("audit", [count]) => OperatorRequest::Audit {
            limit: u32::try_from(number(count)?).map_err(|_| usage())?,
        },
        ("ledger", []) => OperatorRequest::Ledger,
        ("release", [character, zone, epoch]) => OperatorRequest::Release {
            character: (*character).to_owned(),
            zone: u32::try_from(number(zone)?).map_err(|_| usage())?,
            epoch: number(epoch)?,
            authorization: authorization()?,
        },
        ("drain", []) => OperatorRequest::Drain {
            authorization: authorization()?,
        },
        ("mark", []) => OperatorRequest::Mark { label: None },
        ("mark", [label]) => OperatorRequest::Mark {
            label: Some((*label).to_owned()),
        },
        _ => return Err(usage().into()),
    };
    let console = OperatorConsole::open(std::path::Path::new(directory))
        .map_err(|error| ConfigError(error.to_string()))?;
    let answer = console
        .request(&request)
        .map_err(|error| ConfigError(error.to_string()))?;
    println!("{}", serde_json::to_string_pretty(&answer)?);
    Ok(())
}

const ACCOUNT_USAGE: &str = "mmorpg-zone-host --account status | characters | revoke | block | unblock ISSUER SUBJECT  (MMORPG_ZONE_DATABASE_URL)";

/// The operator's account commands for an account host (#1354, ADR 0017): `revoke`
/// refuses every credential the account was issued until now, `block` all of them.
#[cfg(feature = "postgres")]
fn account(arguments: &[std::ffi::OsString]) -> Result<(), Box<dyn Error>> {
    let usage = || ConfigError(format!("usage: {ACCOUNT_USAGE}"));
    let [command, issuer, subject] = arguments else {
        return Err(usage().into());
    };
    let [command, issuer, subject] = [command, issuer, subject].map(|value| value.to_str());
    let (Some(command), Some(issuer), Some(subject)) = (command, issuer, subject) else {
        return Err(usage().into());
    };
    let url = read_optional_string("MMORPG_ZONE_DATABASE_URL")?.ok_or_else(|| {
        ConfigError("MMORPG_ZONE_DATABASE_URL names the character database".into())
    })?;
    let line = mmorpg_game_server::accounts::account_command(&url, command, issuer, subject)
        .map_err(ConfigError)?;
    println!("{line}");
    Ok(())
}

#[cfg(not(feature = "postgres"))]
fn account(_: &[std::ffi::OsString]) -> Result<(), Box<dyn Error>> {
    Err(ConfigError(format!("{ACCOUNT_USAGE} requires the postgres feature")).into())
}

const ROUTES_USAGE: &str = "mmorpg-zone-host --routes list | route ZONE | place ZONE HOST (--from HOST | --unplaced) --actor NAME --reason TEXT  (MMORPG_COORDINATOR_DATABASE_URL)";

/// The operator's placement and route commands (#1356, ADR 0018) against the directory:
/// `list` shows every placement, `route` how a zone resolves now, and `place` relocates a
/// zone explicitly, only from the host it names.
#[cfg(feature = "postgres")]
fn routes(arguments: &[std::ffi::OsString]) -> Result<(), Box<dyn Error>> {
    use mmorpg_control_plane::HostId;
    use mmorpg_control_plane::routing::{postgres::PostgresRoutes, resolve};
    let usage = || ConfigError(format!("usage: {ROUTES_USAGE}"));
    let text: Vec<&str> = arguments
        .iter()
        .map(|argument| argument.to_str().ok_or_else(usage))
        .collect::<Result<_, _>>()?;
    let url = read_optional_string("MMORPG_COORDINATOR_DATABASE_URL")?
        .or(read_optional_string("MMORPG_HANDOFF_DATABASE_URL")?)
        .ok_or_else(|| {
            ConfigError(
                "MMORPG_COORDINATOR_DATABASE_URL (or MMORPG_HANDOFF_DATABASE_URL) names the directory"
                    .into(),
            )
        })?;
    let mut directory = PostgresRoutes::connect(&url, Duration::from_secs(5))
        .map_err(|error| ConfigError(error.to_string()))?;
    let zone = |word: &str| -> Result<ZoneId, ConfigError> {
        word.parse().map(ZoneId::new).map_err(|_| usage())
    };
    let host = |word: &str| HostId::new(word).map_err(|_| usage());
    match text.as_slice() {
        ["list"] => {
            for placement in directory
                .placements()
                .map_err(|error| ConfigError(error.to_string()))?
            {
                println!(
                    "{}",
                    serde_json::json!({
                        "zone": placement.zone_id.get(),
                        "host": placement.host_id.as_str(),
                        "revision": placement.revision,
                    })
                );
            }
        }
        ["route", word] => {
            let facts = directory
                .facts(zone(word)?)
                .map_err(|error| ConfigError(error.to_string()))?;
            let answer = match resolve(&facts) {
                Ok(route) => serde_json::json!({
                    "zone": route.zone_id.get(),
                    "host": route.host_id.as_str(),
                    "epoch": route.epoch,
                    "url": route.session_url,
                    "valid_until_ms": route.valid_until_ms,
                }),
                Err(refused) => serde_json::json!({
                    "zone": facts.zone_id.get(),
                    "refused": refused.code(),
                    "reason": refused.to_string(),
                }),
            };
            println!("{answer}");
        }
        ["place", word, target, rest @ ..] => {
            let (mut from, mut unplaced, mut actor, mut reason) = (None, false, None, None);
            let mut words = rest.iter();
            while let Some(flag) = words.next() {
                match *flag {
                    "--unplaced" => unplaced = true,
                    "--from" => from = Some(host(words.next().ok_or_else(usage)?)?),
                    "--actor" => actor = Some(*words.next().ok_or_else(usage)?),
                    "--reason" => reason = Some(*words.next().ok_or_else(usage)?),
                    _ => return Err(usage().into()),
                }
            }
            let (Some(actor), Some(reason)) = (actor, reason) else {
                return Err(usage().into());
            };
            if unplaced == from.is_some() {
                return Err(usage().into());
            }
            let placement = directory
                .place(zone(word)?, from.as_ref(), &host(target)?, actor, reason)
                .map_err(|error| ConfigError(error.to_string()))?;
            println!(
                "{}",
                serde_json::json!({
                    "zone": placement.zone_id.get(),
                    "host": placement.host_id.as_str(),
                    "revision": placement.revision,
                    "note": "the zone stays with its current host, unrouted, until that host stops; then start it on the new host",
                })
            );
        }
        _ => return Err(usage().into()),
    }
    Ok(())
}

#[cfg(not(feature = "postgres"))]
fn routes(_: &[std::ffi::OsString]) -> Result<(), Box<dyn Error>> {
    Err(ConfigError(format!("{ROUTES_USAGE} requires the postgres feature")).into())
}

/// The route service (#1356, ADR 0018): the global backend's routing module over HTTPS.
/// `MMORPG_ROUTES_DATABASE_URL` is its read-only login (`mmorpg_zone_routes`); with
/// `MMORPG_OIDC_ISSUER` it answers only signed-in accounts for their own characters,
/// otherwise it serves a trusted-LAN fleet, beyond loopback only with
/// `MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS=1`.
#[cfg(feature = "postgres")]
async fn route_service() -> Result<(), Box<dyn Error>> {
    use mmorpg_game_server::routing::service::{
        RouteAuthorization, RouteService, RouteServiceConfig, serve, tls_config,
    };
    let database_url = read_optional_string("MMORPG_ROUTES_DATABASE_URL")?.ok_or_else(|| {
        ConfigError("MMORPG_ROUTES_DATABASE_URL names the directory's routing login".into())
    })?;
    let bind_ip = parse_bind_ip(read_optional_string("MMORPG_BIND_IP")?.as_deref())?;
    let port = read_number("MMORPG_ROUTES_PORT", 8443_u16)?;
    let start_zone = ZoneId::new(read_number("MMORPG_START_ZONE", 1_u32)?);
    let tls = tls_config(
        &PathBuf::from(read_string("MMORPG_CERT_PEM", "cert.pem")?),
        &PathBuf::from(read_string("MMORPG_KEY_PEM", "key.pem")?),
    )
    .map_err(ConfigError)?;
    let authorization = match read_oidc()? {
        Some(settings) => {
            let issuer = settings.issuer.clone();
            let verifier = mmorpg_game_server::accounts::IdTokenVerifier::remote(
                settings,
                tokio::runtime::Handle::current(),
            )
            .map_err(ConfigError)?;
            match verifier.refresh().await {
                Ok(keys) => eprintln!("Route service: {keys} signing keys from {issuer}."),
                Err(error) => eprintln!(
                    "Route service: signing keys unavailable ({error}); requests fail until they load."
                ),
            }
            RouteAuthorization::Accounts(std::sync::Arc::new(verifier))
        }
        None => {
            require_claim_acknowledgement(
                bind_ip,
                read_string("MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS", "")? == "1",
            )?;
            eprintln!(
                "Route service for a trusted-LAN fleet: any character's route is answered; run it on a private network only."
            );
            RouteAuthorization::TrustedLan
        }
    };
    let config = RouteServiceConfig {
        database_url,
        timeout: Duration::from_millis(read_number("MMORPG_PERSISTENCE_TIMEOUT_MS", 5_000_u64)?),
        start_zone,
        authorization,
    };
    let service = tokio::task::spawn_blocking(move || RouteService::connect(config))
        .await?
        .map_err(ConfigError)?;
    let listener = tokio::net::TcpListener::bind((bind_ip, port)).await?;
    eprintln!(
        "Route service on https://{} (POST /v1/route).",
        listener.local_addr()?
    );
    let (sender, mut receiver) = mpsc::channel(4);
    install_shutdown_forwarder(sender)?;
    serve(listener, tls, std::sync::Arc::new(service), async move {
        receiver.recv().await;
    })
    .await?;
    Ok(())
}

#[cfg(not(feature = "postgres"))]
async fn route_service() -> Result<(), Box<dyn Error>> {
    Err(ConfigError("--route-service requires the postgres feature".into()).into())
}

/// The deployment's OpenID Connect issuer (#1354, ADR 0017): `MMORPG_OIDC_ISSUER` and
/// `MMORPG_OIDC_AUDIENCE` together, or neither; `MMORPG_OIDC_JWKS_URI` optionally.
fn read_oidc() -> Result<Option<mmorpg_game_server::accounts::OidcSettings>, ConfigError> {
    let issuer = read_optional_string("MMORPG_OIDC_ISSUER")?;
    let audience = read_optional_string("MMORPG_OIDC_AUDIENCE")?;
    let jwks_uri = read_optional_string("MMORPG_OIDC_JWKS_URI")?;
    let settings = match (issuer, audience) {
        (None, None) if jwks_uri.is_none() => return Ok(None),
        (Some(issuer), Some(audience)) => mmorpg_game_server::accounts::OidcSettings {
            issuer,
            audience,
            jwks_uri,
        },
        _ => {
            return Err(ConfigError(
                "account authentication needs both MMORPG_OIDC_ISSUER and MMORPG_OIDC_AUDIENCE"
                    .into(),
            ));
        }
    };
    settings.validate().map_err(ConfigError)?;
    Ok(Some(settings))
}

/// The browser origins an account host admits (`MMORPG_ALLOWED_ORIGINS`, comma-separated);
/// native clients send none and are unaffected.
fn read_allowed_origins() -> Result<Option<game_server::BrowserOriginAllowlist>, ConfigError> {
    let Some(value) = read_optional_string("MMORPG_ALLOWED_ORIGINS")? else {
        return Ok(None);
    };
    game_server::BrowserOriginAllowlist::new(value.split(',').map(str::trim))
        .map(Some)
        .map_err(|error| ConfigError(format!("MMORPG_ALLOWED_ORIGINS: {error}")))
}

/// Account authentication is the public admission path: it runs only on the PostgreSQL
/// durable host, never beside the development/LAN claim acknowledgement or a dedicated
/// world's invitations, and names the browser origins it serves.
fn require_account_host(
    durable: bool,
    invites: bool,
    unauthenticated: bool,
    origins: bool,
) -> Result<(), ConfigError> {
    if !durable {
        return Err(ConfigError(
            "MMORPG_OIDC_ISSUER needs the PostgreSQL durable host (MMORPG_PERSISTENCE_MODE)".into(),
        ));
    }
    if invites {
        return Err(ConfigError(
            "MMORPG_OIDC_ISSUER and MMORPG_WORLD_INVITES are separate host modes".into(),
        ));
    }
    if unauthenticated {
        return Err(ConfigError(
            "MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS cannot be set on an account host".into(),
        ));
    }
    if !origins {
        return Err(ConfigError(
            "an account host names the browser origins it serves in MMORPG_ALLOWED_ORIGINS".into(),
        ));
    }
    Ok(())
}

const WORLD_OWNER_USAGE: &str = "mmorpg-zone-host --world-owner INVITATION_DIRECTORY status | link | invite [HOURS] | revoke | approve CODE | deny CODE | remove CODE | forget CODE | share | stop";

/// The owner's commands to the dedicated world serving `MMORPG_WORLD_INVITES` (#1353),
/// over its loopback owner control; run them on the host's machine.
fn world_owner(arguments: &[std::ffi::OsString]) -> Result<(), Box<dyn Error>> {
    use mmorpg_game_server::{dedicated_world::DedicatedWorld, guest_access::GuestDecision};
    let usage = || ConfigError(format!("usage: {WORLD_OWNER_USAGE}"));
    let text: Vec<&str> = arguments
        .iter()
        .map(|argument| argument.to_str().ok_or_else(usage))
        .collect::<Result<_, _>>()?;
    let [directory, action, rest @ ..] = text.as_slice() else {
        return Err(usage().into());
    };
    let world = DedicatedWorld::open(std::path::Path::new(directory))
        .map_err(|error| ConfigError(error.to_string()))?;
    let failed = |error: Box<dyn Error + Send + Sync>| ConfigError(error.to_string());
    match (*action, rest) {
        ("status", []) => {
            let status = world.status().map_err(failed)?;
            println!("{}", serde_json::to_string_pretty(&status)?);
        }
        ("link", []) => {
            let status = world.status().map_err(failed)?;
            let link = status.invitation.ok_or_else(|| {
                ConfigError(status.problem.unwrap_or_else(|| {
                    "The world has no registered link yet; check status again shortly.".into()
                }))
            })?;
            println!("{link}");
        }
        ("invite", hours) => {
            let hours = match hours {
                [] => mmorpg_game_server::invitation::DEFAULT_INVITATION_SECONDS / 3_600,
                [hours] => hours.parse().map_err(|_| usage())?,
                _ => return Err(usage().into()),
            };
            world
                .invite(u64::saturating_mul(hours, 3_600))
                .map_err(failed)?;
            let status = world.status().map_err(failed)?;
            eprintln!(
                "New guests may ask to join for {hours} h; approve each one's code with `approve CODE`."
            );
            match status.invitation {
                Some(link) => println!("{link}"),
                None => eprintln!("The world link is not registered yet; run `link` shortly."),
            }
        }
        ("revoke", []) => {
            world.revoke().map_err(failed)?;
            eprintln!("New guests are refused; admitted guests keep their access.");
        }
        ("share", []) => world.share().map_err(failed)?,
        ("stop", []) => world.stop().map_err(failed)?,
        (word, [code]) => {
            let decision = GuestDecision::parse(word).ok_or_else(usage)?;
            let key = world.decide(code, decision).map_err(failed)?;
            eprintln!("{word}: guest {}", &key[..12]);
        }
        _ => return Err(usage().into()),
    }
    Ok(())
}

async fn serve_configured_host() -> Result<(), Box<dyn Error>> {
    // The explicit migration step (#1142): applies every PostgreSQL schema with its own
    // login and exits, before any serving configuration is read.
    #[cfg(feature = "postgres")]
    if env::var("MMORPG_PERSISTENCE_MODE").as_deref() == Ok("migrate") {
        mmorpg_game_server::persistence::migrate_postgres_schemas()
            .await
            .map_err(|cause| ConfigError(cause.to_string()))?;
        return Ok(());
    }
    // The upgrade step (#1357): converts each stopped zone's checkpoint an earlier release
    // wrote to this release and exits; it never serves.
    #[cfg(feature = "postgres")]
    if env::var("MMORPG_PERSISTENCE_MODE").as_deref() == Ok("upgrade") {
        let zones = parse_zone_ids(&read_string("MMORPG_ZONE_IDS", DEFAULT_ZONE_IDS)?)?;
        mmorpg_game_server::persistence::upgrade_postgres_world(zones)
            .await
            .map_err(|cause| ConfigError(cause.to_string()))?;
        return Ok(());
    }
    // Restores a shared directory this build cannot decode (#1146) and exits.
    #[cfg(feature = "postgres")]
    if env::var("MMORPG_PERSISTENCE_MODE").as_deref() == Ok("repair-directories") {
        mmorpg_game_server::persistence::repair_postgres_directories()
            .await
            .map_err(|cause| ConfigError(cause.to_string()))?;
        return Ok(());
    }
    let zone_ids = parse_zone_ids(&read_string("MMORPG_ZONE_IDS", DEFAULT_ZONE_IDS)?)?;
    let port = read_number("MMORPG_PORT", DEFAULT_PORT)?;
    let status_port = read_number("MMORPG_STATUS_PORT", DEFAULT_HOST_STATUS_PORT)?;
    let reconnect_grace_ticks = read_number(
        "MMORPG_RECONNECT_GRACE_TICKS",
        DEFAULT_RECONNECT_GRACE_TICKS,
    )?;
    let drain_grace_ms = read_number("MMORPG_DRAIN_GRACE_MS", DEFAULT_DRAIN_GRACE_MS)?;
    let certificate_pem = PathBuf::from(read_string("MMORPG_CERT_PEM", "cert.pem")?);
    let private_key_pem = PathBuf::from(read_string("MMORPG_KEY_PEM", "key.pem")?);
    let recovery_directory = read_optional_path("MMORPG_RECOVERY_DIR")?;
    let character_directory = read_optional_path("MMORPG_CHARACTER_DIR")?;
    let route_prefix =
        BrowserRoutePrefix::new(read_string("MMORPG_ROUTE_PREFIX", DEFAULT_ROUTE_PREFIX)?)?;
    let bind_ip = parse_bind_ip(read_optional_string("MMORPG_BIND_IP")?.as_deref())?;
    // A dedicated world's invitation (#1353): guests join through its link, and the
    // durable host refuses unauthenticated character claims.
    let invites = read_optional_path("MMORPG_WORLD_INVITES")?;
    let durable = env::var_os("MMORPG_PERSISTENCE_MODE").is_some()
        || env::var_os("MMORPG_HANDOFF_DATABASE_URL").is_some();
    if env::var_os("MMORPG_DIAGNOSTICS_DIR").is_some() && !durable {
        return Err(ConfigError(
            "MMORPG_DIAGNOSTICS_DIR needs the durable host (MMORPG_PERSISTENCE_MODE or MMORPG_HANDOFF_DATABASE_URL)".into(),
        )
        .into());
    }
    if invites.is_some() && !durable {
        return Err(ConfigError(
            "MMORPG_WORLD_INVITES needs the durable host (MMORPG_PERSISTENCE_MODE or MMORPG_HANDOFF_DATABASE_URL)".into(),
        )
        .into());
    }
    // Account authentication (#1354): the public admission path, isolated from the
    // development/LAN claim acknowledgement below.
    let accounts = read_oidc()?;
    let allowed_origins = read_allowed_origins()?;
    let unauthenticated = read_string("MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS", "")? == "1";
    if accounts.is_some() {
        require_account_host(
            env::var_os("MMORPG_PERSISTENCE_MODE").is_some(),
            invites.is_some(),
            unauthenticated,
            allowed_origins.is_some(),
        )?;
    } else if env::var_os("MMORPG_PERSISTENCE_MODE").is_some() && invites.is_none() {
        require_claim_acknowledgement(bind_ip, unauthenticated)?;
    }
    eprintln!(
        "Zone host serving on {bind_ip} (WebTransport UDP {port}, status TCP {status_port})."
    );
    if let Some(settings) = &accounts {
        eprintln!(
            "Account authentication: players sign in with {}; unauthenticated character claims are refused.",
            settings.issuer
        );
    } else if invites.is_some() {
        eprintln!(
            "World invitations: guests join through the owner's link; unauthenticated character claims are refused."
        );
    } else if !bind_ip.is_loopback() {
        eprintln!(
            "Reachable beyond this machine: character claims are unauthenticated until account authentication exists."
        );
    }

    let (shutdown_sender, shutdown_receiver) = mpsc::channel(4);
    let mut world_owner = match &invites {
        Some(directory) => {
            let mut owner =
                mmorpg_game_server::dedicated_world::DedicatedWorldOwner::acquire(directory)
                    .map_err(|error| ConfigError(error.to_string()))?;
            owner
                .serve_control(shutdown_sender.clone())
                .map_err(|error| ConfigError(error.to_string()))?;
            eprintln!(
                "Owner control: mmorpg-zone-host --world-owner {} status",
                directory.display()
            );
            Some(owner)
        }
        None => None,
    };
    let invites = world_owner.as_ref().map(|owner| owner.managed.clone());
    install_shutdown_forwarder(shutdown_sender)?;
    let served = serve_selected_host(
        zone_ids,
        port,
        status_port,
        reconnect_grace_ticks,
        drain_grace_ms,
        certificate_pem,
        private_key_pem,
        recovery_directory,
        character_directory,
        route_prefix,
        bind_ip,
        invites,
        accounts,
        allowed_origins,
        shutdown_receiver,
    )
    .await;
    // The owner control and its directory lock outlive the final checkpoint.
    world_owner.take();
    served
}

#[allow(clippy::too_many_arguments)]
async fn serve_selected_host(
    zone_ids: Vec<ZoneId>,
    port: u16,
    status_port: u16,
    reconnect_grace_ticks: u64,
    drain_grace_ms: u64,
    certificate_pem: PathBuf,
    private_key_pem: PathBuf,
    recovery_directory: Option<PathBuf>,
    character_directory: Option<PathBuf>,
    route_prefix: BrowserRoutePrefix,
    bind_ip: IpAddr,
    #[cfg_attr(not(feature = "postgres"), allow(unused_variables))] invites: Option<
        mmorpg_game_server::hosted_access::ManagedWorld,
    >,
    #[cfg_attr(not(feature = "postgres"), allow(unused_variables))] accounts: Option<
        mmorpg_game_server::accounts::OidcSettings,
    >,
    allowed_origins: Option<game_server::BrowserOriginAllowlist>,
    shutdown_receiver: mpsc::Receiver<()>,
) -> Result<(), Box<dyn Error>> {
    let transport_config = MatchHostWebTransportConfig {
        bind_ip: Some(bind_ip),
        port,
        certificate_pem,
        private_key_pem,
        route_prefix,
        allowed_origins,
        drain_grace: Duration::from_millis(drain_grace_ms),
    };
    let status_config = MatchHostStatusConfig { port: status_port };

    #[cfg(feature = "postgres")]
    if env::var_os("MMORPG_PERSISTENCE_MODE").is_some() {
        if character_directory.is_some() || recovery_directory.is_some() {
            return Err(ConfigError("PostgreSQL persistence cannot be combined with file character/recovery directories".into()).into());
        }
        if invites.is_none() && accounts.is_none() {
            eprintln!("PostgreSQL persistence selected; character claims are unauthenticated.");
        }
        // Cross-zone handoff (#1139) when this host has a transfer link.
        let handoff = match read_optional_string("MMORPG_TRANSFER_LINK")? {
            Some(link_address) => {
                eprintln!(
                    "Cross-zone handoff enabled: the transfer link is unauthenticated and unencrypted; run it on a private network only."
                );
                Some(mmorpg_game_server::persistence::HandoffSettings {
                    link_address,
                    routes: parse_zone_routes(&read_string("MMORPG_ZONE_ROUTES", "")?)?,
                    timeout: Duration::from_millis(read_number(
                        "MMORPG_HANDOFF_TIMEOUT_MS",
                        DEFAULT_HANDOFF_TIMEOUT_MS,
                    )?),
                    depths_grace: Duration::from_millis(read_number(
                        "MMORPG_DEPTHS_GRACE_MS",
                        mmorpg_control_plane::instance::DEFAULT_RUN_GRACE_MS,
                    )?),
                })
            }
            None => None,
        };
        mmorpg_game_server::persistence::serve_postgres_character_host(
            zone_ids,
            reconnect_grace_ticks,
            handoff,
            invites,
            accounts,
            transport_config,
            status_config,
            shutdown_receiver,
        )
        .await
        .map_err(|cause| ConfigError(cause.to_string()))?;
        return Ok(());
    }
    #[cfg(not(feature = "postgres"))]
    if env::var_os("MMORPG_PERSISTENCE_MODE").is_some() {
        return Err(
            ConfigError("MMORPG_PERSISTENCE_MODE requires the postgres feature".into()).into(),
        );
    }
    #[cfg(feature = "postgres")]
    if let Some(database_url) = read_optional_string("MMORPG_HANDOFF_DATABASE_URL")? {
        if character_directory.is_some() || recovery_directory.is_some() {
            return Err(ConfigError(
                "handoff hosts keep characters and zones in PostgreSQL, not file directories"
                    .into(),
            )
            .into());
        }
        eprintln!(
            "Trusted-LAN handoff host: character claims and the transfer link are unauthenticated and unencrypted; run them on a private network only."
        );
        let checkpoint_directory = read_optional_path("MMORPG_CHECKPOINT_DIR")?;
        let config = mmorpg_game_server::handoff_host::HandoffHostConfig {
            database_url,
            host_id: mmorpg_control_plane::HostId::new(read_string("MMORPG_HOST_ID", "")?)
                .map_err(|_| ConfigError("MMORPG_HOST_ID must name this host".into()))?,
            zone_ids,
            link_address: read_string("MMORPG_TRANSFER_LINK", DEFAULT_TRANSFER_LINK)?,
            routes: parse_zone_routes(&read_string("MMORPG_ZONE_ROUTES", "")?)?,
            reconnect_grace_ticks,
            grant_ttl: Duration::from_millis(read_number(
                "MMORPG_GRANT_TTL_MS",
                DEFAULT_GRANT_TTL_MS,
            )?),
            timeout: Duration::from_millis(read_number(
                "MMORPG_HANDOFF_TIMEOUT_MS",
                DEFAULT_HANDOFF_TIMEOUT_MS,
            )?),
            depths_grace: Duration::from_millis(read_number(
                "MMORPG_DEPTHS_GRACE_MS",
                mmorpg_control_plane::instance::DEFAULT_RUN_GRACE_MS,
            )?),
            confirmed_stopped: read_string("MMORPG_CONFIRM_SOURCE_STOPPED", "")? == "1",
            checkpoint_directory,
            invites,
        };
        mmorpg_game_server::handoff_host::serve_handoff_character_host(
            config,
            transport_config,
            status_config,
            shutdown_receiver,
        )
        .await
        .map_err(|cause| ConfigError(cause.to_string()))?;
        return Ok(());
    }
    #[cfg(not(feature = "postgres"))]
    if env::var_os("MMORPG_HANDOFF_DATABASE_URL").is_some() {
        return Err(ConfigError(
            "MMORPG_HANDOFF_DATABASE_URL requires the postgres feature".into(),
        )
        .into());
    }
    if let Some(directory) = character_directory {
        eprintln!("Development/LAN character claims enabled (unauthenticated).");
        serve_development_character_host(
            DevelopmentCharacterHostConfig {
                directory,
                recovery_directory,
                zone_ids,
                reconnect_grace_ticks,
            },
            transport_config,
            status_config,
            shutdown_receiver,
        )
        .await
        .map_err(|error| ConfigError(error.to_string()))?;
    } else {
        serve_open_zone_host(
            zone_ids,
            reconnect_grace_ticks,
            recovery_directory,
            transport_config,
            status_config,
            shutdown_receiver,
        )
        .await
        .map_err(|error| ConfigError(error.to_string()))?;
    }
    Ok(())
}

/// Local hosting config is deliberately isolated from developer environment overrides.
async fn serve_local_world(
    directory: PathBuf,
    owner: &mut local_world::LocalWorldHost,
) -> Result<(), Box<dyn Error>> {
    let (shutdown_sender, shutdown_receiver) = mpsc::channel(4);
    install_shutdown_forwarder(shutdown_sender.clone())?;
    owner
        .serve_control(shutdown_sender)
        .map_err(|error| ConfigError(error.to_string()))?;
    mmorpg_game_server::serve_managed_character_host(
        DevelopmentCharacterHostConfig {
            directory: directory.join("characters"),
            recovery_directory: Some(directory.join("recovery")),
            zone_ids: vec![ZoneId::new(1)],
            reconnect_grace_ticks: DEFAULT_RECONNECT_GRACE_TICKS,
        },
        MatchHostWebTransportConfig {
            bind_ip: Some(Ipv4Addr::LOCALHOST.into()),
            port: owner.world.port,
            certificate_pem: owner.world.certificate.clone(),
            private_key_pem: owner.private_key.clone(),
            route_prefix: BrowserRoutePrefix::new(DEFAULT_ROUTE_PREFIX)?,
            allowed_origins: None,
            drain_grace: Duration::from_millis(DEFAULT_DRAIN_GRACE_MS),
        },
        MatchHostStatusConfig {
            port: owner.world.status_port,
        },
        shutdown_receiver,
        owner.managed.clone(),
    )
    .await
    .map_err(|error| -> Box<dyn Error> {
        // Kept typed so main can exit for a restart on fresh ports.
        if local_world::is_port_conflict(error.as_ref()) {
            error
        } else {
            Box::new(ConfigError(error.to_string()))
        }
    })?;
    // `owner` retains the lock until the server has flushed its final saves.
    Ok(())
}

fn parse_zone_ids(value: &str) -> Result<Vec<ZoneId>, ConfigError> {
    if value.is_empty() {
        return Err(ConfigError("MMORPG_ZONE_IDS must not be empty".to_owned()));
    }

    value
        .split(',')
        .map(|raw| {
            raw.parse::<u32>().map(ZoneId::new).map_err(|error| {
                ConfigError(format!(
                    "MMORPG_ZONE_IDS contains invalid zone id {raw:?}: {error}"
                ))
            })
        })
        .collect()
}

/// `zone=link@session,…`: each peer zone's transfer link (`host:port`) and
/// the session route its clients connect to.
#[cfg_attr(not(feature = "postgres"), allow(dead_code))]
fn parse_zone_routes(
    value: &str,
) -> Result<
    std::collections::BTreeMap<ZoneId, mmorpg_game_server::handoff_host::ZoneRoute>,
    ConfigError,
> {
    value
        .split(',')
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let invalid = || {
                ConfigError(format!(
                    "MMORPG_ZONE_ROUTES entry {entry:?} is not zone=host:port@route"
                ))
            };
            let (zone, route) = entry.split_once('=').ok_or_else(invalid)?;
            let (link, session) = route.split_once('@').ok_or_else(invalid)?;
            let zone = zone.parse::<u32>().map_err(|_| invalid())?;
            if link.is_empty() || session.is_empty() {
                return Err(invalid());
            }
            Ok((
                ZoneId::new(zone),
                mmorpg_game_server::handoff_host::ZoneRoute {
                    link: link.to_owned(),
                    session: session.to_owned(),
                },
            ))
        })
        .collect()
}

/// The address the host serves on: loopback unless `MMORPG_BIND_IP` names one (#1141).
fn parse_bind_ip(value: Option<&str>) -> Result<IpAddr, ConfigError> {
    match value {
        None => Ok(Ipv4Addr::LOCALHOST.into()),
        Some(value) => value.parse().map_err(|error| {
            ConfigError(format!(
                "MMORPG_BIND_IP {value:?} is not an IP address: {error}"
            ))
        }),
    }
}

/// PostgreSQL persistence creates durable characters from unauthenticated claims, so it
/// serves beyond loopback only with `MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS=1` (#1141).
fn require_claim_acknowledgement(bind_ip: IpAddr, acknowledged: bool) -> Result<(), ConfigError> {
    if bind_ip.is_loopback() || acknowledged {
        Ok(())
    } else {
        Err(ConfigError(format!(
            "PostgreSQL persistence on {bind_ip} would accept unauthenticated character claims from other machines; set MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS=1 to accept that, or bind loopback"
        )))
    }
}

fn read_optional_string(name: &str) -> Result<Option<String>, ConfigError> {
    match env::var(name) {
        Ok(value) if value.is_empty() => Err(ConfigError(format!("{name} must not be empty"))),
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(ConfigError(format!("{name} is invalid: {error}"))),
    }
}

fn read_string(name: &str, default: &str) -> Result<String, ConfigError> {
    match env::var(name) {
        Ok(value) => Ok(value),
        Err(env::VarError::NotPresent) => Ok(default.to_owned()),
        Err(error) => Err(ConfigError(format!("{name} is invalid: {error}"))),
    }
}

fn read_optional_path(name: &str) -> Result<Option<PathBuf>, ConfigError> {
    match env::var(name) {
        Ok(value) if value.is_empty() => Err(ConfigError(format!("{name} must not be empty"))),
        Ok(value) => Ok(Some(PathBuf::from(value))),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(ConfigError(format!("{name} is invalid: {error}"))),
    }
}

fn read_number<T>(name: &str, default: T) -> Result<T, ConfigError>
where
    T: FromStr,
    T::Err: fmt::Display,
{
    match env::var(name) {
        Ok(value) => value
            .parse::<T>()
            .map_err(|error| ConfigError(format!("{name} is invalid: {error}"))),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(ConfigError(format!("{name} is invalid: {error}"))),
    }
}

#[cfg(unix)]
fn install_shutdown_forwarder(sender: mpsc::Sender<()>) -> Result<(), Box<dyn Error>> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut terminate = signal(SignalKind::terminate())?;
    tokio::spawn(async move {
        loop {
            let signal_received = tokio::select! {
                result = tokio::signal::ctrl_c() => result.is_ok(),
                received = terminate.recv() => received.is_some(),
            };
            if !signal_received || sender.send(()).await.is_err() {
                break;
            }
        }
    });
    Ok(())
}

#[cfg(not(unix))]
fn install_shutdown_forwarder(sender: mpsc::Sender<()>) -> Result<(), Box<dyn Error>> {
    tokio::spawn(async move {
        loop {
            if tokio::signal::ctrl_c().await.is_err() || sender.send(()).await.is_err() {
                break;
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
            ConfigError("MMORPG_ZONE_IDS must not be empty".to_owned())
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
    fn persistence_beyond_loopback_needs_the_acknowledgement() {
        let loopback = IpAddr::from(Ipv4Addr::LOCALHOST);
        let lan = IpAddr::from(Ipv4Addr::new(192, 168, 1, 20));
        let everywhere = IpAddr::from(Ipv4Addr::UNSPECIFIED);
        assert!(require_claim_acknowledgement(loopback, false).is_ok());
        assert!(require_claim_acknowledgement(lan, false).is_err());
        assert!(require_claim_acknowledgement(everywhere, false).is_err());
        assert!(require_claim_acknowledgement(lan, true).is_ok());
    }

    #[test]
    fn account_hosts_never_accept_development_claims() {
        assert!(require_account_host(true, false, false, true).is_ok());
        // Not the file or LAN development host, not beside invitations, never with the
        // unauthenticated-claim acknowledgement and never for any browser origin.
        assert!(require_account_host(false, false, false, true).is_err());
        assert!(require_account_host(true, true, false, true).is_err());
        assert!(require_account_host(true, false, true, true).is_err());
        assert!(require_account_host(true, false, false, false).is_err());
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
