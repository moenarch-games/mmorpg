//! Who may act in which project (ADR 0020).
//!
//! - **Reviewers** are people. They authenticate with an OpenID Connect ID token verified like
//!   the zone host's accounts (ADR 0017: an asymmetric signature by a configured key, the
//!   issuer, the audience, expiry within 60 s leeway, at most 24 h lifetime), and act in the
//!   projects whose configuration lists their principal `(issuer, subject)`.
//!   Or they are signed in with their Moenarch account (ADR 0021, [`crate::session`]): the
//!   account service's URL is then their issuer and their account ID their subject.
//! - **Producers** are tools and agents. Each has a bearer token per project; the configuration
//!   holds only its SHA-256. A producer token can never act as a reviewer.
//! - **Development** (`--dev`) mints one reviewer and one producer token for every project at
//!   start. The service refuses it with an issuer configured or on a non-loopback address.
//!
//! No request names its own author: the actor always comes from the credential.
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::Path;

use jsonwebtoken::jwk::{Jwk, JwkSet, PublicKeyUse};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::{Deserialize, Serialize};

use crate::github::GithubConfig;
use crate::manifest::Sha256;
use crate::review::{Actor, Role};
use crate::session::{MoenarchConfig, Sessions};
use crate::studio::check_project;

/// Signature algorithms an ID token may use; never `none` or a shared secret (`HS*`).
const ALLOWED_ALGORITHMS: [Algorithm; 9] = [
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];
pub const CLOCK_LEEWAY_SECS: u64 = 60;
pub const MAX_TOKEN_LIFETIME_SECS: u64 = 24 * 60 * 60;
const MAX_TOKEN_BYTES: usize = 8000;
/// The issuer of development reviewers; no OpenID Connect issuer can have it (they are HTTPS).
pub const DEV_ISSUER: &str = "dev";

/// The service configuration (`studio.toml`).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub oidc: Option<OidcConfig>,
    /// Reviewers sign in with their Moenarch account (ADR 0021).
    #[serde(default)]
    pub moenarch: Option<MoenarchConfig>,
    /// A header the reverse proxy in front sets to the client's address (`x-real-ip`), which the
    /// limit on failed sign-ins counts by. Only set it when every request passes that proxy.
    #[serde(default)]
    pub client_ip_header: Option<String>,
    /// Post reviewer decisions and comments to linked GitHub issues and pull requests (#1669).
    #[serde(default)]
    pub github: Option<GithubConfig>,
    pub projects: Vec<ProjectConfig>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OidcConfig {
    /// The issuer, exactly as tokens carry it in `iss` (HTTPS).
    pub issuer: String,
    /// The studio's client ID.
    pub audience: String,
    /// The issuer's key set (JWKS), relative to the configuration file.
    pub jwks_file: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectConfig {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub reviewers: Vec<Principal>,
    #[serde(default)]
    pub producers: Vec<ProducerConfig>,
}

/// An authenticated person: an issuer and its subject.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Principal {
    pub issuer: String,
    pub subject: String,
}

impl Principal {
    #[must_use]
    pub fn actor_id(&self) -> String {
        format!("reviewer:{}#{}", self.issuer, self.subject)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProducerConfig {
    pub name: String,
    /// SHA-256 of the producer's bearer token (`production-studio hash-token`).
    pub token_sha256: Sha256,
}

impl Config {
    /// Reads and checks a configuration file.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let config: Self = toml::from_str(&text)
            .map_err(|error| format!("{} is not valid: {error}", path.display()))?;
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> Result<(), String> {
        let mut ids = BTreeMap::new();
        let mut tokens = BTreeMap::new();
        for project in &self.projects {
            check_project(&project.id)?;
            if ids.insert(project.id.as_str(), ()).is_some() {
                return Err(format!("project {} is listed twice", project.id));
            }
            for producer in &project.producers {
                if producer.name.is_empty()
                    || !producer
                        .name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
                {
                    return Err(format!(
                        "producer name {:?} must be A-Z a-z 0-9 . _ -",
                        producer.name
                    ));
                }
                if tokens.insert(producer.token_sha256.clone(), ()).is_some() {
                    return Err("each producer token must be unique".into());
                }
            }
            if (self.oidc.is_some() || self.moenarch.is_some())
                && project
                    .reviewers
                    .iter()
                    .any(|reviewer| reviewer.issuer == DEV_ISSUER)
            {
                return Err("development reviewers cannot be configured beside an issuer".into());
            }
        }
        if let Some(oidc) = &self.oidc {
            if !oidc.issuer.starts_with("https://") || oidc.issuer.len() <= "https://".len() {
                return Err("oidc.issuer must be an https:// URL".into());
            }
            if oidc.audience.is_empty() {
                return Err("oidc.audience must name the studio's client ID".into());
            }
        }
        if let Some(moenarch) = &self.moenarch {
            moenarch.check()?;
        }
        if let Some(github) = &self.github {
            github.check()?;
        }
        if let Some(header) = &self.client_ip_header
            && (header.is_empty()
                || !header
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'-'))
        {
            return Err("client_ip_header must be a lowercase header name".into());
        }
        Ok(())
    }

    /// Whether reviewers can authenticate other than with development tokens.
    fn has_reviewer_sign_in(&self) -> bool {
        self.oidc.is_some() || self.moenarch.is_some()
    }
}

/// Whether the service may serve `config` on `listen`, with or without development tokens.
pub fn check_serving(config: &Config, listen: SocketAddr, dev: bool) -> Result<(), String> {
    if dev && config.has_reviewer_sign_in() {
        return Err("--dev cannot be used with an [oidc] issuer or [moenarch] sign-in".into());
    }
    if !listen.ip().is_loopback() {
        if dev {
            return Err("--dev serves only on a loopback address".into());
        }
        if !config.has_reviewer_sign_in() {
            return Err(
                "serving beyond loopback needs an [oidc] issuer or [moenarch] sign-in for reviewers"
                    .into(),
            );
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Audience,
    exp: u64,
    iat: u64,
    nbf: Option<u64>,
    azp: Option<String>,
}

/// Verifies ID tokens of one issuer and audience against a fixed key set.
pub struct Verifier {
    issuer: String,
    audience: String,
    keys: JwkSet,
}

impl Verifier {
    #[must_use]
    pub fn new(issuer: String, audience: String, keys: JwkSet) -> Self {
        Self {
            issuer,
            audience,
            keys,
        }
    }

    /// Reads the key set a configuration names, relative to the configuration's folder.
    pub fn load(oidc: &OidcConfig, config_dir: &Path) -> Result<Self, String> {
        let path = config_dir.join(&oidc.jwks_file);
        let text = std::fs::read(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let keys: JwkSet = serde_json::from_slice(&text)
            .map_err(|error| format!("{} is not a JWKS: {error}", path.display()))?;
        Ok(Self::new(oidc.issuer.clone(), oidc.audience.clone(), keys))
    }

    fn key(&self, kid: Option<&str>) -> Option<&Jwk> {
        match kid {
            Some(kid) => self.keys.find(kid),
            None => match self.keys.keys.as_slice() {
                [only] => Some(only),
                _ => None,
            },
        }
    }

    /// The principal of a valid `token` at `now` (Unix seconds), or why it is refused.
    pub fn verify(&self, token: &str, now: u64) -> Result<Principal, &'static str> {
        if token.len() > MAX_TOKEN_BYTES {
            return Err("ID token too long");
        }
        let header = jsonwebtoken::decode_header(token).map_err(|_| "malformed ID token")?;
        if !ALLOWED_ALGORITHMS.contains(&header.alg) {
            return Err("ID token algorithm not accepted");
        }
        let jwk = self
            .key(header.kid.as_deref())
            .ok_or("ID token signed by an unknown key")?;
        if jwk.common.public_key_use == Some(PublicKeyUse::Encryption) {
            return Err("ID token signed by an unknown key");
        }
        if let Some(declared) = &jwk.common.key_algorithm
            && serde_json::to_value(declared).ok() != serde_json::to_value(header.alg).ok()
        {
            return Err("ID token algorithm not accepted");
        }
        let key = DecodingKey::from_jwk(jwk).map_err(|_| "ID token signed by an unknown key")?;
        if key.family() != header.alg.family() {
            return Err("ID token algorithm not accepted");
        }
        let mut validation = Validation::new(header.alg);
        validation.validate_exp = false;
        validation.validate_nbf = false;
        validation.validate_aud = false;
        validation.required_spec_claims.clear();
        let claims = jsonwebtoken::decode::<Claims>(token, &key, &validation)
            .map_err(|_| "ID token signature invalid")?
            .claims;
        if claims.iss != self.issuer {
            return Err("ID token from another issuer");
        }
        let audience_ok = match &claims.aud {
            Audience::One(one) => *one == self.audience,
            Audience::Many(many) => {
                many.contains(&self.audience)
                    && (many.len() == 1 || claims.azp.as_ref() == Some(&self.audience))
            }
        };
        if !audience_ok {
            return Err("ID token for another audience");
        }
        if now > claims.exp.saturating_add(CLOCK_LEEWAY_SECS) {
            return Err("ID token expired");
        }
        if claims.iat > now.saturating_add(CLOCK_LEEWAY_SECS)
            || claims
                .nbf
                .is_some_and(|nbf| nbf > now.saturating_add(CLOCK_LEEWAY_SECS))
        {
            return Err("ID token not yet valid");
        }
        if claims.exp < claims.iat || claims.exp - claims.iat > MAX_TOKEN_LIFETIME_SECS {
            return Err("ID token lifetime too long");
        }
        if claims.sub.is_empty() {
            return Err("malformed ID token");
        }
        Ok(Principal {
            issuer: claims.iss,
            subject: claims.sub,
        })
    }
}

/// Development credentials minted at start (`--dev`).
#[derive(Clone, Debug, Serialize)]
pub struct DevTokens {
    pub reviewer: String,
    pub producer: String,
}

impl DevTokens {
    pub fn mint() -> Result<Self, String> {
        let token = || -> Result<String, String> {
            let mut bytes = [0_u8; 24];
            getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
            Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
        };
        Ok(Self {
            reviewer: format!("dev-reviewer-{}", token()?),
            producer: format!("dev-producer-{}", token()?),
        })
    }
}

/// Who a credential is, before any project is considered.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Identity {
    Reviewer(Principal),
    /// A producer token, by its digest.
    Producer(Sha256),
    DevReviewer,
    DevProducer,
}

/// A project as a caller sees it.
#[derive(Clone, Debug, Serialize)]
pub struct ProjectView {
    pub id: String,
    pub title: String,
    pub role: Role,
    /// Who the caller acts as in this project, as decisions, comments and claims name it.
    pub actor: String,
}

/// Authentication and project authorization.
pub struct Access {
    config: Config,
    verifier: Option<Verifier>,
    sessions: Option<Sessions>,
    dev: Option<DevTokens>,
}

impl Access {
    #[must_use]
    pub fn new(config: Config, verifier: Option<Verifier>, dev: Option<DevTokens>) -> Self {
        Self {
            config,
            verifier,
            sessions: None,
            dev,
        }
    }

    /// Also accepts reviewers signed in with their Moenarch account.
    #[must_use]
    pub fn with_sessions(mut self, sessions: Sessions) -> Self {
        self.sessions = Some(sessions);
        self
    }

    /// The Moenarch session verifier, when reviewers sign in with their Moenarch account.
    #[must_use]
    pub fn sessions(&self) -> Option<&Sessions> {
        self.sessions.as_ref()
    }

    /// The header naming the client's address, set by the reverse proxy in front.
    #[must_use]
    pub fn client_ip_header(&self) -> Option<&str> {
        self.config.client_ip_header.as_deref()
    }

    pub fn project_ids(&self) -> impl Iterator<Item = &str> {
        self.config
            .projects
            .iter()
            .map(|project| project.id.as_str())
    }

    /// Identifies a bearer credential at `now`.
    pub fn authenticate(&self, bearer: &str, now: u64) -> Result<Identity, &'static str> {
        if let Some(dev) = &self.dev {
            if bearer == dev.reviewer {
                return Ok(Identity::DevReviewer);
            }
            if bearer == dev.producer {
                return Ok(Identity::DevProducer);
            }
        }
        let digest = Sha256::of(bearer.as_bytes());
        if self
            .config
            .projects
            .iter()
            .flat_map(|project| &project.producers)
            .any(|producer| producer.token_sha256 == digest)
        {
            return Ok(Identity::Producer(digest));
        }
        match &self.verifier {
            Some(verifier) if bearer.split('.').count() == 3 => {
                verifier.verify(bearer, now).map(Identity::Reviewer)
            }
            _ => Err("unknown credential"),
        }
    }

    /// `identity` acting in `project`, if it is a member.
    #[must_use]
    pub fn actor(&self, identity: &Identity, project: &str) -> Option<Actor> {
        let project = self
            .config
            .projects
            .iter()
            .find(|candidate| candidate.id == project)?;
        match identity {
            Identity::DevReviewer => Some(Actor {
                id: format!("reviewer:{DEV_ISSUER}#reviewer"),
                role: Role::Reviewer,
            }),
            Identity::DevProducer => Some(Actor {
                id: "producer:dev".into(),
                role: Role::Producer,
            }),
            Identity::Producer(digest) => project
                .producers
                .iter()
                .find(|producer| producer.token_sha256 == *digest)
                .map(|producer| Actor {
                    id: format!("producer:{}", producer.name),
                    role: Role::Producer,
                }),
            Identity::Reviewer(principal) => project.reviewers.contains(principal).then(|| Actor {
                id: principal.actor_id(),
                role: Role::Reviewer,
            }),
        }
    }

    /// The projects `identity` may act in.
    #[must_use]
    pub fn projects(&self, identity: &Identity) -> Vec<ProjectView> {
        self.config
            .projects
            .iter()
            .filter_map(|project| {
                self.actor(identity, &project.id).map(|actor| ProjectView {
                    id: project.id.clone(),
                    title: project.title.clone(),
                    role: actor.role,
                    actor: actor.id,
                })
            })
            .collect()
    }
}
