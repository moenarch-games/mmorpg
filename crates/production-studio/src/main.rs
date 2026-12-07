//! `production-studio`: serve the review API, or hash a producer token for the configuration.
#![forbid(unsafe_code)]
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use production_studio::auth::{Access, Config, DevTokens, Verifier, check_serving};
use production_studio::github::Github;
use production_studio::manifest::Sha256;
use production_studio::server::{self, App};
use production_studio::session::Sessions;
use production_studio::studio::Studio;

#[derive(Parser)]
#[command(about = "Hash-bound human review of generated content candidates")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the review API.
    Serve {
        /// The service configuration: projects, reviewers, producer token digests, issuer.
        #[arg(long)]
        config: PathBuf,
        /// Where tasks, the audit trail and uploaded bytes are kept.
        #[arg(long, default_value = "artifacts/production-studio")]
        data: PathBuf,
        #[arg(long, default_value_t = SocketAddr::from((Ipv4Addr::LOCALHOST, server::DEFAULT_PORT)))]
        listen: SocketAddr,
        /// The built reviewer inbox (`bun run build` in crates/production-studio/frontend).
        #[arg(long, default_value = "crates/production-studio/frontend/dist")]
        frontend: PathBuf,
        /// Mint a development reviewer and producer token for every project (loopback only,
        /// never with an issuer). They are printed and written to <data>/dev-tokens.json.
        #[arg(long)]
        dev: bool,
    },
    /// Print the SHA-256 of a producer token read from standard input, for `token_sha256`.
    HashToken,
}

async fn serve(
    config: PathBuf,
    data: PathBuf,
    listen: SocketAddr,
    frontend: PathBuf,
    dev: bool,
) -> Result<(), String> {
    let settings = Config::load(&config)?;
    check_serving(&settings, listen, dev)?;
    let verifier = match &settings.oidc {
        Some(oidc) => Some(Verifier::load(
            oidc,
            config.parent().unwrap_or_else(|| Path::new(".")),
        )?),
        None => None,
    };
    let dev = if dev {
        let tokens = DevTokens::mint()?;
        std::fs::create_dir_all(&data).map_err(|error| error.to_string())?;
        let path = data.join("dev-tokens.json");
        let text = serde_json::to_string_pretty(&tokens).map_err(|error| error.to_string())?;
        std::fs::write(&path, text)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        eprintln!("development reviewer token: {}", tokens.reviewer);
        eprintln!("development producer token: {}", tokens.producer);
        eprintln!(
            "(also in {}; valid until this process stops)",
            path.display()
        );
        // The token travels in the fragment, which the browser never sends to a server.
        eprintln!(
            "review in the browser: http://{listen}/#token={}",
            tokens.reviewer
        );
        Some(tokens)
    } else {
        None
    };
    let sessions = settings.moenarch.clone().map(Sessions::new).transpose()?;
    let github = match &settings.github {
        Some(section) => {
            let tokens = section.tokens(config.parent().unwrap_or_else(|| Path::new(".")))?;
            Some((
                section.studio_url.clone(),
                Github::new(&section.api_url, tokens)?,
            ))
        }
        None => None,
    };
    let mut access = Access::new(settings, verifier, dev);
    if let Some(sessions) = sessions {
        access = access.with_sessions(sessions);
    }
    let mut studio = Studio::open(&data, access.project_ids())?;
    if let Some((studio_url, _)) = &github {
        studio = studio.with_github(studio_url);
    }
    let app = Arc::new(App::new(studio, access));
    if let Some((_, client)) = github {
        eprintln!("posting reviewer decisions and comments to linked GitHub issues");
        tokio::spawn(production_studio::github::run(Arc::clone(&app), client));
    }
    server::serve(app, listen, &frontend).await
}

#[tokio::main]
async fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Serve {
            config,
            data,
            listen,
            frontend,
            dev,
        } => serve(config, data, listen, frontend, dev).await,
        Command::HashToken => {
            let mut token = String::new();
            match std::io::stdin().read_to_string(&mut token) {
                Ok(_) => {
                    println!("{}", Sha256::of(token.trim().as_bytes()));
                    Ok(())
                }
                Err(error) => Err(error.to_string()),
            }
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
