//! The production admission path's negative and positive cases (#1354): forged,
//! expired, wrong-issuer, wrong-world, revoked and stale credentials fail closed and
//! never reach character control; an account resumes its own character on a new
//! session, and another account cannot claim it even with its ID.
use super::*;
use base64::Engine as _;
use jsonwebtoken::{EncodingKey, Header};
use mmorpg_characters::{AccountStatus, MemoryRoster};
use mmorpg_core::{PlayerClass, Sex};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use std::sync::atomic::{AtomicU64, Ordering};

const ISSUER: &str = "https://id.example";
const AUDIENCE: &str = "greyhaven-world";
const NOW: u64 = 1_800_000_000;

/// An ES256 signing key and its public JWK.
struct Signer {
    private: Vec<u8>,
    jwk: serde_json::Value,
}

fn signer(kid: &str) -> Signer {
    let pkcs8 =
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
            .unwrap();
    let pair = EcdsaKeyPair::from_pkcs8(
        &ECDSA_P256_SHA256_FIXED_SIGNING,
        pkcs8.as_ref(),
        &SystemRandom::new(),
    )
    .unwrap();
    let point = pair.public_key().as_ref();
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    Signer {
        private: pkcs8.as_ref().to_vec(),
        jwk: serde_json::json!({
            "kty": "EC", "crv": "P-256", "use": "sig", "alg": "ES256", "kid": kid,
            "x": b64(&point[1..33]), "y": b64(&point[33..65]),
        }),
    }
}

fn keys(signers: &[&Signer]) -> JwkSet {
    serde_json::from_value(serde_json::json!({
        "keys": signers.iter().map(|signer| signer.jwk.clone()).collect::<Vec<_>>(),
    }))
    .unwrap()
}

fn settings() -> OidcSettings {
    OidcSettings {
        issuer: ISSUER.into(),
        audience: AUDIENCE.into(),
        jwks_uri: None,
    }
}

fn sign(signer: &Signer, kid: &str, claims: &serde_json::Value) -> String {
    let mut header = Header::new(Algorithm::ES256);
    header.kid = Some(kid.into());
    jsonwebtoken::encode(&header, claims, &EncodingKey::from_ec_der(&signer.private)).unwrap()
}

fn claims(subject: &str, issued_at: u64) -> serde_json::Value {
    serde_json::json!({
        "iss": ISSUER, "sub": subject, "aud": AUDIENCE,
        "iat": issued_at, "exp": issued_at + 3600,
    })
}

#[test]
fn id_tokens_verify_only_for_this_issuer_audience_key_and_time() {
    let current = signer("k1");
    let verifier = IdTokenVerifier::with_keys(settings(), keys(&[&current]));
    let token = sign(&current, "k1", &claims("alice", NOW));
    let principal = verifier.verify(&token, NOW + 10).unwrap();
    assert_eq!(principal.account, AccountId::new(ISSUER, "alice").unwrap());
    assert_eq!(
        (principal.issued_at, principal.expires_at),
        (NOW, NOW + 3600)
    );

    let refused = |claims: serde_json::Value| verifier.verify(&sign(&current, "k1", &claims), NOW);
    let mut other = claims("alice", NOW);
    other["iss"] = "https://evil.example".into();
    assert_eq!(refused(other), Err(AuthError::Issuer));
    let mut other = claims("alice", NOW);
    other["aud"] = "another-world".into();
    assert_eq!(refused(other), Err(AuthError::Audience));
    let mut other = claims("alice", NOW);
    other["aud"] = serde_json::json!([AUDIENCE, "another-world"]);
    assert_eq!(refused(other.clone()), Err(AuthError::Audience));
    other["azp"] = AUDIENCE.into();
    assert!(refused(other).is_ok());
    assert_eq!(
        refused(claims("alice", NOW - 3600 - CLOCK_LEEWAY_SECS - 1)),
        Err(AuthError::Expired)
    );
    assert_eq!(
        refused(claims("alice", NOW + CLOCK_LEEWAY_SECS + 1)),
        Err(AuthError::NotYetValid)
    );
    let mut long = claims("alice", NOW);
    long["exp"] = (NOW + MAX_TOKEN_LIFETIME_SECS + 1).into();
    assert_eq!(refused(long), Err(AuthError::Lifetime));
    let mut missing = claims("alice", NOW);
    missing.as_object_mut().unwrap().remove("exp");
    assert_eq!(refused(missing), Err(AuthError::Malformed));

    // Forged: another key under the trusted key's ID.
    let forger = signer("k1");
    assert_eq!(
        verifier.verify(&sign(&forger, "k1", &claims("alice", NOW)), NOW),
        Err(AuthError::Signature)
    );
    // A key the issuer does not publish (or no longer does: rotated out).
    assert_eq!(
        verifier.verify(&sign(&forger, "k2", &claims("alice", NOW)), NOW),
        Err(AuthError::UnknownKey)
    );
    // Symmetric algorithms never verify, whatever the secret.
    let mut header = Header::new(Algorithm::HS256);
    header.kid = Some("k1".into());
    let hmac = jsonwebtoken::encode(
        &header,
        &claims("alice", NOW),
        &EncodingKey::from_secret(b"client secret").unwrap(),
    )
    .unwrap();
    assert_eq!(verifier.verify(&hmac, NOW), Err(AuthError::Algorithm));
    assert_eq!(
        verifier.verify("not.a.token", NOW),
        Err(AuthError::Malformed)
    );
}

#[test]
fn settings_require_https_and_an_audience() {
    assert!(settings().validate().is_ok());
    let mut plain = settings();
    plain.issuer = "http://id.example".into();
    assert!(plain.validate().is_err());
    let mut jwks = settings();
    jwks.jwks_uri = Some("http://id.example/keys".into());
    assert!(jwks.validate().is_err());
    let mut audience = settings();
    audience.audience.clear();
    assert!(audience.validate().is_err());
}

/// Records the requests that reach the durable character control.
#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Vec<u8>>>>);
impl MatchControlService for Recorder {
    fn handle(
        &self,
        _: &MatchId,
        _: ControlContext,
        payload: &[u8],
    ) -> Result<Vec<u8>, ControlServiceError> {
        self.0.lock().unwrap().push(payload.to_vec());
        Ok(vec![1, 1])
    }
}

struct World {
    control: AccountControl<Recorder>,
    inner: Recorder,
    signer: Signer,
    clock: Arc<AtomicU64>,
    admission: Arc<AccountAdmission>,
}

impl World {
    fn new() -> Self {
        let signer = signer("k1");
        let clock = Arc::new(AtomicU64::new(NOW));
        let time = Arc::clone(&clock);
        let admission = Arc::new(AccountAdmission::new(
            IdTokenVerifier::with_keys(settings(), keys(&[&signer])),
            Box::new(MemoryRoster::default()),
            Arc::new(move || time.load(Ordering::Relaxed)),
        ));
        let inner = Recorder::default();
        Self {
            control: AccountControl::new(inner.clone(), Some(Arc::clone(&admission))),
            inner,
            signer,
            clock,
            admission,
        }
    }

    fn request(&self, player: PlayerId, payload: &[u8]) -> Result<Vec<u8>, ControlServiceError> {
        self.control.handle(
            &MatchId::new("zone-1").unwrap(),
            ControlContext {
                player_id: player,
                connection_epoch: 1,
            },
            payload,
        )
    }

    fn token(&self, subject: &str) -> String {
        let now = self.clock.load(Ordering::Relaxed);
        sign(&self.signer, "k1", &claims(subject, now))
    }

    fn authenticate(&self, player: PlayerId, subject: &str) -> Result<Vec<RosterEntry>, String> {
        let token = self.token(subject);
        self.request(player, &wire::encode_authenticate(&token).unwrap())
            .map(|answer| wire::decode_roster(&answer).unwrap())
            .map_err(|error| error.to_string())
    }

    fn claim(&self, player: PlayerId, id: &CharacterId) -> Result<Vec<u8>, String> {
        let mut claim = vec![1, 1, u8::try_from(ranger().appearance()).unwrap()];
        claim.extend_from_slice(id.as_str().as_bytes());
        self.request(player, &claim)
            .map_err(|error| error.to_string())
    }

    fn reached(&self) -> usize {
        self.inner.0.lock().unwrap().len()
    }
}

fn ranger() -> ClassChoice {
    ClassChoice {
        class: PlayerClass::Ranger,
        sex: Sex::Female,
    }
}

#[test]
fn an_account_resumes_its_own_character_and_no_other_account_can_claim_it() {
    let world = World::new();
    assert_eq!(world.request(1, &[1, 0]).unwrap(), wire::ACCOUNT_SERVICE);
    // Unauthenticated sessions reach nothing: no raw claim, no creation.
    let raw = CharacterId::new("someone-elses-character").unwrap();
    assert!(world.claim(1, &raw).unwrap_err().contains("authenticate"));
    assert!(
        world
            .request(1, &wire::encode_create(ranger()).unwrap())
            .is_err()
    );
    assert_eq!(world.reached(), 0);

    assert!(world.authenticate(1, "alice").unwrap().is_empty());
    let created = wire::decode_created(
        &world
            .request(1, &wire::encode_create(ranger()).unwrap())
            .unwrap(),
    )
    .unwrap();
    world.claim(1, &created).unwrap();
    assert_eq!(world.reached(), 1);

    // A new session on another device: the same account lists and resumes it.
    let roster = world.authenticate(2, "alice").unwrap();
    assert_eq!(roster.len(), 1);
    assert_eq!(roster[0].character_id, created);
    world.claim(2, &roster[0].character_id).unwrap();
    assert_eq!(world.reached(), 2);

    // Another account names it by ID and gets nothing; neither does a raw ID.
    assert!(world.authenticate(3, "mallory").unwrap().is_empty());
    assert!(
        world
            .claim(3, &created)
            .unwrap_err()
            .contains("not a character of this account")
    );
    assert!(world.claim(3, &raw).is_err());
    // A session cannot switch to another account either.
    assert!(
        world
            .authenticate(3, "alice")
            .unwrap_err()
            .contains("another account")
    );
    // The wrong class for an owned character is refused before the lease.
    let mut wrong = vec![1, 1, 1];
    wrong.extend_from_slice(created.as_str().as_bytes());
    assert!(world.request(2, &wrong).is_err());
    // Owner claims never pass on an account host.
    assert!(world.request(1, &[1, 3, 0]).is_err());
    assert_eq!(world.reached(), 2);
}

#[test]
fn revoked_expired_and_repeated_credentials_fail_closed() {
    let world = World::new();
    world.authenticate(1, "alice").unwrap();
    let created = wire::decode_created(
        &world
            .request(1, &wire::encode_create(ranger()).unwrap())
            .unwrap(),
    )
    .unwrap();
    let stolen = world.token("alice");

    // Revocation refuses the bound session and every credential issued until then.
    world.clock.fetch_add(10, Ordering::Relaxed);
    let alice = AccountId::new(ISSUER, "alice").unwrap();
    world
        .admission
        .roster
        .lock()
        .unwrap()
        .set_status(
            &alice,
            AccountStatus {
                blocked: false,
                revoked_before: Some(world.clock.load(Ordering::Relaxed)),
            },
        )
        .unwrap();
    assert!(world.claim(1, &created).unwrap_err().contains("revoked"));
    let replayed = world.request(2, &wire::encode_authenticate(&stolen).unwrap());
    assert!(replayed.unwrap_err().to_string().contains("revoked"));
    assert_eq!(world.reached(), 0);
    // A credential issued after the revocation works again.
    world.clock.fetch_add(1, Ordering::Relaxed);
    world.authenticate(3, "alice").unwrap();
    world.claim(3, &created).unwrap();

    // A session whose token has expired authenticates again before a new admission.
    world
        .clock
        .fetch_add(3600 + CLOCK_LEEWAY_SECS + 1, Ordering::Relaxed);
    assert!(world.claim(3, &created).unwrap_err().contains("expired"));
    assert!(
        world
            .request(4, &wire::encode_authenticate(&stolen).unwrap())
            .is_err()
    );
    world.authenticate(3, "alice").unwrap();
    world.claim(3, &created).unwrap();

    // Blocking refuses even fresh credentials.
    world
        .admission
        .roster
        .lock()
        .unwrap()
        .set_status(
            &alice,
            AccountStatus {
                blocked: true,
                revoked_before: None,
            },
        )
        .unwrap();
    assert!(world.authenticate(5, "alice").is_err());
    assert_eq!(world.reached(), 2);
}

#[test]
fn authentication_attempts_are_bounded_per_session_and_host() {
    let world = World::new();
    for _ in 0..MAX_SESSION_ATTEMPTS {
        assert!(world.request(1, &[1, wire::AUTHENTICATE, b'x']).is_err());
    }
    let error = world.authenticate(1, "alice").unwrap_err();
    assert!(error.contains("too many"), "{error}");
    // Host-wide, unauthenticated sessions share one budget per minute.
    let mut refused = 0;
    for player in 2..2 + MAX_ATTEMPTS_PER_MINUTE {
        if let Err(error) = world.request(player, &[1, wire::AUTHENTICATE, b'x'])
            && error.to_string().contains("busy")
        {
            refused += 1;
        }
    }
    assert!(refused > 0);
    assert!(
        world
            .authenticate(999, "alice")
            .unwrap_err()
            .contains("busy")
    );
    world.clock.fetch_add(60, Ordering::Relaxed);
    world.authenticate(999, "alice").unwrap();
}
