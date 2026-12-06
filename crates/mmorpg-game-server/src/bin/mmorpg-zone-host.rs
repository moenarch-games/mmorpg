#![forbid(unsafe_code)]
use game_server::{MatchHostStatusConfig, MatchHostWebTransportConfig};
use mmorpg_core::ZoneId;
use mmorpg_game_server::{
    DevelopmentCharacterHostConfig, local_world, party::serve_open_zone_host,
    serve_development_character_host, settings::HostSettings,
};
use std::env;
use std::error::Error;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Clone, Debug, Eq, PartialEq)]
struct ConfigError(String);

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for ConfigError {}

fn main() -> Result<(), Box<dyn Error>> {
    // This host runs the world map, which is Greyhaven's game (#1633).
    mmorpg_core::greyhaven_vale::install();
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
    // The host's settings, read once (#1556); the local world below never reads them.
    let settings = || HostSettings::from_env().map_err(|error| ConfigError(error.to_string()));
    if arguments.first().is_some_and(|first| first == "--account") {
        return account(&arguments[1..], &settings()?);
    }
    if arguments.first().is_some_and(|first| first == "--routes") {
        return routes(&arguments[1..], &settings()?);
    }
    if arguments.len() == 1 && arguments[0] == "--route-service" {
        let settings = settings()?;
        return tokio::runtime::Runtime::new()?.block_on(route_service(settings));
    }
    if !arguments.is_empty() {
        if arguments.len() != 2 || arguments[0] != "--local-world" {
            return Err(ConfigError(format!(
                "usage: mmorpg-zone-host [--local-world SAVE_DIRECTORY | --route-service | --version]\n       {WORLD_OWNER_USAGE}\n       {OPERATOR_USAGE}\n       {REPLAY_USAGE}\n       {ACCOUNT_USAGE}\n       {ROUTES_USAGE}"
            ))
            .into());
        }
        let directory = PathBuf::from(&arguments[1]);
        let result = local_world_host(directory);
        if let Err(error) = &result {
            // Display, not Debug: the launcher shows this run's last `Error:` line (#1600).
            eprintln!("Error: {error}");
            std::process::exit(if local_world::is_port_conflict(error.as_ref()) {
                // The launcher starts a fresh host on new ports.
                local_world::PORT_CONFLICT_EXIT_CODE
            } else if local_world::is_unrecoverable_world(error.as_ref()) {
                // The launcher offers to archive the save; it never retries or resets it.
                local_world::UNRECOVERABLE_WORLD_EXIT_CODE
            } else {
                1
            });
        }
        return result;
    }
    let settings = settings()?;
    tokio::runtime::Runtime::new()?.block_on(serve_configured_host(settings))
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
fn account(
    arguments: &[std::ffi::OsString],
    settings: &HostSettings,
) -> Result<(), Box<dyn Error>> {
    let usage = || ConfigError(format!("usage: {ACCOUNT_USAGE}"));
    let [command, issuer, subject] = arguments else {
        return Err(usage().into());
    };
    let [command, issuer, subject] = [command, issuer, subject].map(|value| value.to_str());
    let (Some(command), Some(issuer), Some(subject)) = (command, issuer, subject) else {
        return Err(usage().into());
    };
    let url = settings.zone_database_url.as_deref().ok_or_else(|| {
        ConfigError("MMORPG_ZONE_DATABASE_URL names the character database".into())
    })?;
    let line = mmorpg_game_server::accounts::account_command(url, command, issuer, subject)
        .map_err(ConfigError)?;
    println!("{line}");
    Ok(())
}

#[cfg(not(feature = "postgres"))]
fn account(_: &[std::ffi::OsString], _: &HostSettings) -> Result<(), Box<dyn Error>> {
    Err(ConfigError(format!("{ACCOUNT_USAGE} requires the postgres feature")).into())
}

const ROUTES_USAGE: &str = "mmorpg-zone-host --routes list | route ZONE | place ZONE HOST (--from HOST | --unplaced) --actor NAME --reason TEXT  (MMORPG_COORDINATOR_DATABASE_URL)";

/// The operator's placement and route commands (#1356, ADR 0018) against the directory:
/// `list` shows every placement, `route` how a zone resolves now, and `place` relocates a
/// zone explicitly, only from the host it names.
#[cfg(feature = "postgres")]
fn routes(arguments: &[std::ffi::OsString], settings: &HostSettings) -> Result<(), Box<dyn Error>> {
    use mmorpg_control_plane::HostId;
    use mmorpg_control_plane::routing::{postgres::PostgresRoutes, resolve};
    let usage = || ConfigError(format!("usage: {ROUTES_USAGE}"));
    let text: Vec<&str> = arguments
        .iter()
        .map(|argument| argument.to_str().ok_or_else(usage))
        .collect::<Result<_, _>>()?;
    let url = (settings.coordinator_database_url.as_ref())
        .or(settings.handoff_database_url.as_ref())
        .ok_or_else(|| {
            ConfigError(
                "MMORPG_COORDINATOR_DATABASE_URL (or MMORPG_HANDOFF_DATABASE_URL) names the directory"
                    .into(),
            )
        })?;
    let mut directory = PostgresRoutes::connect(url, Duration::from_secs(5))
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
fn routes(_: &[std::ffi::OsString], _: &HostSettings) -> Result<(), Box<dyn Error>> {
    Err(ConfigError(format!("{ROUTES_USAGE} requires the postgres feature")).into())
}

/// The route service (#1356, ADR 0018): the global backend's routing module over HTTPS.
/// `MMORPG_ROUTES_DATABASE_URL` is its read-only login (`mmorpg_zone_routes`); with
/// `MMORPG_OIDC_ISSUER` it answers only signed-in accounts for their own characters,
/// otherwise it serves a trusted-LAN fleet, beyond loopback only with
/// `MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS=1`.
#[cfg(feature = "postgres")]
async fn route_service(settings: HostSettings) -> Result<(), Box<dyn Error>> {
    use mmorpg_game_server::routing::service::{
        RouteAuthorization, RouteService, RouteServiceConfig, serve, tls_config,
    };
    let database_url = settings.routes_database_url.ok_or_else(|| {
        ConfigError("MMORPG_ROUTES_DATABASE_URL names the directory's routing login".into())
    })?;
    let bind_ip = settings.bind_ip;
    let port = settings.routes_port;
    let start_zone = settings.start_zone;
    let tls =
        tls_config(&settings.certificate_pem, &settings.private_key_pem).map_err(ConfigError)?;
    let authorization = match settings.oidc {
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
            require_claim_acknowledgement(bind_ip, settings.allow_unauthenticated_claims)?;
            eprintln!(
                "Route service for a trusted-LAN fleet: any character's route is answered; run it on a private network only."
            );
            RouteAuthorization::TrustedLan
        }
    };
    let config = RouteServiceConfig {
        database_url,
        timeout: Duration::from_millis(settings.durable.persistence_timeout_ms),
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
async fn route_service(_: HostSettings) -> Result<(), Box<dyn Error>> {
    Err(ConfigError("--route-service requires the postgres feature".into()).into())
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

async fn serve_configured_host(settings: HostSettings) -> Result<(), Box<dyn Error>> {
    // The explicit migration step (#1142): applies every PostgreSQL schema with its own
    // login and exits.
    #[cfg(feature = "postgres")]
    if settings.persistence_mode.as_deref() == Some("migrate") {
        mmorpg_game_server::persistence::migrate_postgres_schemas(&settings)
            .await
            .map_err(|cause| ConfigError(cause.to_string()))?;
        return Ok(());
    }
    // The upgrade step (#1357): converts each stopped zone's checkpoint an earlier release
    // wrote to this release and exits; it never serves.
    #[cfg(feature = "postgres")]
    if settings.persistence_mode.as_deref() == Some("upgrade") {
        mmorpg_game_server::persistence::upgrade_postgres_world(&settings)
            .await
            .map_err(|cause| ConfigError(cause.to_string()))?;
        return Ok(());
    }
    // Restores a shared directory this build cannot decode (#1146) and exits.
    #[cfg(feature = "postgres")]
    if settings.persistence_mode.as_deref() == Some("repair-directories") {
        mmorpg_game_server::persistence::repair_postgres_directories(&settings)
            .await
            .map_err(|cause| ConfigError(cause.to_string()))?;
        return Ok(());
    }
    let bind_ip = settings.bind_ip;
    let (port, status_port) = (settings.port, settings.status_port);
    // A dedicated world's invitation (#1353): guests join through its link, and the
    // durable host refuses unauthenticated character claims.
    let invites = settings.world_invites.clone();
    let durable = settings.durable_host();
    if settings.durable.diagnostics.is_some() && !durable {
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
    let accounts = settings.oidc.clone();
    let unauthenticated = settings.allow_unauthenticated_claims;
    if accounts.is_some() {
        require_account_host(
            settings.persistence_mode.is_some(),
            invites.is_some(),
            unauthenticated,
            settings.allowed_origins.is_some(),
        )?;
    } else if settings.persistence_mode.is_some() && invites.is_none() {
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
    let served = serve_selected_host(settings, invites, shutdown_receiver).await;
    // The owner control and its directory lock outlive the final checkpoint.
    world_owner.take();
    served
}

async fn serve_selected_host(
    settings: HostSettings,
    #[cfg_attr(not(feature = "postgres"), allow(unused_variables))] invites: Option<
        mmorpg_game_server::hosted_access::ManagedWorld,
    >,
    shutdown_receiver: mpsc::Receiver<()>,
) -> Result<(), Box<dyn Error>> {
    let transport_config = MatchHostWebTransportConfig {
        bind_ip: Some(settings.bind_ip),
        port: settings.port,
        certificate_pem: settings.certificate_pem.clone(),
        private_key_pem: settings.private_key_pem.clone(),
        route_prefix: settings.route_prefix.clone(),
        allowed_origins: settings.allowed_origins.clone(),
        drain_grace: Duration::from_millis(settings.drain_grace_ms),
    };
    let status_config = MatchHostStatusConfig {
        port: settings.status_port,
    };
    let zone_ids = settings.zone_ids.clone();
    let reconnect_grace_ticks = settings.reconnect_grace_ticks;
    let recovery_directory = settings.recovery_dir.clone();
    let character_directory = settings.character_dir.clone();

    #[cfg(feature = "postgres")]
    if settings.persistence_mode.is_some() {
        if character_directory.is_some() || recovery_directory.is_some() {
            return Err(ConfigError("PostgreSQL persistence cannot be combined with file character/recovery directories".into()).into());
        }
        let accounts = settings.oidc.clone();
        if invites.is_none() && accounts.is_none() {
            eprintln!("PostgreSQL persistence selected; character claims are unauthenticated.");
        }
        // Cross-zone handoff (#1139) when this host has a transfer link.
        let handoff = match settings.durable_transfer_link().map_err(ConfigError)? {
            Some(link_address) => {
                eprintln!(
                    "Cross-zone handoff enabled: the transfer link is unauthenticated and unencrypted; run it on a private network only."
                );
                Some(mmorpg_game_server::persistence::HandoffSettings {
                    link_address,
                    routes: settings.zone_routes.clone(),
                    timeout: Duration::from_millis(settings.handoff_timeout_ms),
                    depths_grace: Duration::from_millis(settings.depths_grace_ms),
                })
            }
            None => None,
        };
        mmorpg_game_server::persistence::serve_postgres_character_host(
            &settings,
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
    if settings.persistence_mode.is_some() {
        return Err(
            ConfigError("MMORPG_PERSISTENCE_MODE requires the postgres feature".into()).into(),
        );
    }
    #[cfg(feature = "postgres")]
    if let Some(database_url) = settings.handoff_database_url.clone() {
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
        let checkpoint_directory = settings.handoff_checkpoint_dir().map_err(ConfigError)?;
        let config = mmorpg_game_server::handoff_host::HandoffHostConfig {
            database_url,
            host_id: mmorpg_control_plane::HostId::new(
                settings.host_id.clone().unwrap_or_default(),
            )
            .map_err(|_| ConfigError("MMORPG_HOST_ID must name this host".into()))?,
            zone_ids,
            link_address: settings.handoff_transfer_link(),
            routes: settings.zone_routes.clone(),
            reconnect_grace_ticks,
            grant_ttl: Duration::from_millis(settings.grant_ttl_ms),
            timeout: Duration::from_millis(settings.handoff_timeout_ms),
            depths_grace: Duration::from_millis(settings.depths_grace_ms),
            confirmed_stopped: settings.confirm_source_stopped,
            checkpoint_directory,
            invites,
            durable: settings.durable.clone(),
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
    if settings.handoff_database_url.is_some() {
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

/// Serves the save in `directory` as the client's local world until it is stopped.
fn local_world_host(directory: PathBuf) -> Result<(), Box<dyn Error>> {
    // Declare ownership before the runtime: even on failure/panic, runtime teardown
    // joins every writer before the save lock can be released.
    let mut owner = local_world::LocalWorldHost::acquire(&directory)
        .map_err(|error| ConfigError(error.to_string()))?;
    let runtime = tokio::runtime::Runtime::new()?;
    let result = runtime.block_on(serve_local_world(directory, &mut owner));
    drop(runtime);
    drop(owner);
    result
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
    let defaults = HostSettings::defaults();
    mmorpg_game_server::serve_managed_character_host(
        DevelopmentCharacterHostConfig {
            directory: directory.join("characters"),
            recovery_directory: Some(local_world::recovery_directory(&directory)),
            zone_ids: vec![ZoneId::new(1)],
            reconnect_grace_ticks: defaults.reconnect_grace_ticks,
        },
        MatchHostWebTransportConfig {
            bind_ip: Some(Ipv4Addr::LOCALHOST.into()),
            port: owner.world.port,
            certificate_pem: owner.world.certificate.clone(),
            private_key_pem: owner.private_key.clone(),
            route_prefix: defaults.route_prefix,
            allowed_origins: None,
            drain_grace: Duration::from_millis(defaults.drain_grace_ms),
        },
        MatchHostStatusConfig {
            port: owner.world.status_port,
        },
        shutdown_receiver,
        owner.managed.clone(),
    )
    .await
    .map_err(|error| -> Box<dyn Error> {
        // Kept typed so main can exit for a restart on fresh ports, or for the archive offer.
        if local_world::is_port_conflict(error.as_ref())
            || local_world::is_unrecoverable_world(error.as_ref())
        {
            error
        } else {
            Box::new(ConfigError(error.to_string()))
        }
    })?;
    // `owner` retains the lock until the server has flushed its final saves.
    Ok(())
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
}
