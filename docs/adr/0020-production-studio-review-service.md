# Production Studio: a game-neutral, hash-bound review service

Status: accepted for #1432 (campaign #1431); the inbox, geometry export, viewer and integration
slices follow.

## Context

The owner wants generated content (first a fully equipped, animated humanoid LOD chain) reviewed
by people before it is adopted, in context, with comments and accept/reject/request-changes
decisions, for MMORPG first and for other games without copying the review logic (Atlas
6.3.i1431). Existing reviews are ad hoc: terrain candidates are adopted by hash after an owner
decision in an issue (`docs/TERRAIN_CANDIDATE.md`), art candidates by review documents. Nothing
binds a decision to the exact bytes and game revision reviewed, and agents producing candidates
have no channel to receive feedback.

## Decision

**A separate tooling component.** `crates/production-studio` is a service beside World Studio,
following its conventions (one axum program, loopback by default, state under `artifacts/`). It
links no game crate and no crate links it (asserted by `dependency_boundary.rs`); games and tools
reach it only over HTTP. Its core knows assets by ID and candidates by digest; nothing in it is
MMORPG-specific, so a second game is a second project in the configuration. It lives in this
repository until a second game has used it (#1437); then it may move to its own.

**Exact review identity.** A candidate is a manifest of SHA-256 references: the producing tool's
candidate manifest, recipe digest, artifacts, producer receipt, the game's geometry export, plus
the game revision, review configuration, baseline and technical checks. The review identity is
the digest of the project and that manifest in canonical JSON. Equal identities are the same
submission (idempotent); any change is a new revision, which returns the task to pending and so
invalidates an earlier approval. Candidate manifests and geometry exports are opaque bytes to the
service, so asset-tooling's manifest (asset-tooling#895) and the game's export (#1434) evolve
without changing it.

**States.** Pending → in review → approved, changes requested or rejected, for the latest
revision. Decisions and revisions name the revision they act on, so stale ones fail closed.
Integration is recorded separately, only for the approved latest revision.

**Roles and identity.** Reviewers are people authenticated with OpenID Connect ID tokens, checked
with the same crate and rules as player accounts (ADR 0017), and authorized per project by
principal. Producers are tools with per-project bearer tokens stored only as digests; a producer
cannot decide and no request names its author. Development tokens (`--dev`) exist only on
loopback and never beside an issuer, as the zone host keeps development claims apart from
accounts. The verifier reads the issuer's key set from a file at start; fetching and rotating it
remotely, like the zone host does, is left until the service is hosted (#1437).

**Fail closed on bytes.** Bytes are stored by digest per project and re-verified at upload,
submission, approval, integration and download. A missing or altered byte refuses the request
and is audited.

**Durability.** One JSON state file per data directory, replaced atomically after every change,
holds tasks, revisions, comments, decisions, integrations and the append-only audit trail. This
is the simplest durable store for one reviewer team; a database replaces it when a hosted,
multi-team deployment needs one.

## Not decided here

Not a ticketing system, job runner, asset registry or renderer: generation stays in
asset-tooling, authoritative geometry in each game, and a revision is integrated by the game's
own adoption path, which only records the result here. GitHub issue integration for feedback is
optional and not built.

## Consequences

The inbox (#1433) and viewer (#1435) are clients of this API. A hosted deployment needs an
identity provider registration, remote key refresh and a decision on the store (#1437). The
single state file bounds the history one process serves comfortably to thousands of tasks.
