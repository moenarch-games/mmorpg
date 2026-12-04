# Production Studio on moenarch.com with Moenarch account sign-in

Status: accepted for #1463 (campaign #1431); refines [ADR 0020](0020-production-studio-review-service.md)'s
"hosted deployment" consequence. #1437 keeps the second-game and multi-team questions.

## Context

The owner reviews generated content in the Production Studio and asked for it to be hosted on
their Hetzner server, readable and writable from there (Atlas 6.3.i1463). Until now it ran only
on loopback with development tokens, which do not count as a human decision, or behind an OpenID
Connect issuer that does not exist for this team. The shared Hetzner host already runs
moenarch.com's native services behind its Traefik/nginx edge, routed by path, deployed from the
moritzbrantner/moenarch.com repository's `deploy/` flow, and it runs the Moenarch account service
(passkeys, an email magic link for recovery), whose session contract lets products verify a
signed-in browser without their own authentication.

## Decision

**Hosting.** The studio is one more native service of the moenarch.com deployment, served at
`https://moenarch.com/production-studio/` (inbox, 3D viewer and API). moenarch.com's `deploy/`
pins the mmorpg revision, builds the `production-studio` binary and the inbox on the operator's
workstation, installs them under `/opt/moenarch/production-studio/<rev>/` and runs a hardened
systemd unit (`DynamicUser`) on `127.0.0.1:8738`. The edge strips the prefix, so the service keeps
its routes; the inbox is built with relative URLs and finds the API beside its page, so one build
serves at `/` locally and under the prefix. TLS ends at the edge. Studio state lives in the unit's
state directory under `/var/lib`, backed up with the host's other state; the configuration
(projects, reviewer accounts, producer token digests) is a host-owned file read as a systemd
credential.

**Reviewer sign-in: the Moenarch account session**, as a second reviewer authenticator beside
OpenID Connect. The studio shares moenarch.com with the account service, whose host-only
`moenarch_session` cookie (`Path=/`, `HttpOnly`, `SameSite=Lax`, `Secure`) therefore reaches the
studio's API. Following the account service's session contract, the studio never parses the
token: it posts it to the account service's verification endpoint on the private listener and
trusts a positive answer for at most 60 seconds (keyed by the token's digest); a `401` is
"signed out". The verified account ID becomes the principal `(issuer = the account service's URL,
subject = account ID)`, so projects list Moenarch reviewers in the same `reviewers` table as
OpenID Connect ones and the review rules are unchanged. No shared database and no new identity
provider: the account service stays the only authority on who is signed in, and the studio stays
the authority on who reviews which project. A pasted bearer credential still wins over the cookie,
so producers and OpenID Connect reviewers are unaffected.

**Producers** keep per-project bearer tokens stored only as SHA-256 digests in the configuration.
The operator generates a token, delivers it to the producing agent as a secret file, and writes
only its digest to the server.

**Security.** Every data route authenticates; only the static inbox and the service description
(`GET /api`, which names the sign-in page) answer without a credential. Cookie-authenticated
writes must carry the account service's own `Origin`, as the account service refuses its own
cross-origin writes, so another site cannot make a signed-in browser decide (with `SameSite=Lax`
as a second barrier). Credentials never travel in URLs (development links use the fragment) and
the service logs no requests. Per client address (`X-Real-IP`, set by the edge's real-IP
handling), 20 refused credentials within a minute make that client's API requests answer 429
until the minute ends, beside the edge's existing request rate limit. `--dev` stays loopback-only
and is refused beside any reviewer sign-in; serving beyond loopback needs OpenID Connect or
Moenarch sign-in.

## Consequences

The owner signs in once on `https://moenarch.com/accounts/` with a passkey and reviews in the
studio from any browser; a sign-out or revocation there takes effect in the studio within a
minute. Adding a reviewer is a configuration change on the host (their account ID under the
project) and a restart. The studio now depends on the account service for Moenarch reviewers:
while it is down they see "account service unavailable" (503) and producers keep working. The
single state file of ADR 0020 remains the store; a database is still #1437's decision.
