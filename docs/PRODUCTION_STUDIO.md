# Production Studio

A review service for generated content: producers (tools and agents) submit candidate
revisions with exact provenance, authenticated human reviewers comment and decide, and the
producer integrates exactly the approved revision. It is game-neutral: MMORPG is its first
project, and another game uses the same service as another project without importing any MMORPG
rule. This is the service and its API (#1432); the reviewer inbox (#1433), the game's geometry
export (#1434) and the 3D viewer (#1435) build on it (campaign #1431, [ADR 0020](adr/0020-production-studio-review-service.md),
Atlas 6.3.i1431).

## Start it

```sh
(cd crates/production-studio/frontend && bun install --frozen-lockfile && bun run build)
cargo run -p production-studio -- serve --config crates/production-studio/studio.dev.toml --dev
```

It listens on <http://127.0.0.1:8738/>: the reviewer inbox at the root and the API under `/api`. It keeps its data in `artifacts/production-studio`
(`--data`). `--dev` mints a reviewer and a producer token for every configured project, prints
them and writes them to `<data>/dev-tokens.json`; they are valid until the process stops. It also prints a sign-in link, `http://127.0.0.1:8738/#token=<reviewer token>`: the fragment never reaches a server, and the inbox keeps the token only in that tab's session storage. `--frontend` names another inbox build (default `crates/production-studio/frontend/dist`). The
development configuration has two projects, `mmorpg` and `sample-game`.

```sh
TOKEN=$(jq -r .producer artifacts/production-studio/dev-tokens.json)
curl -s -H "Authorization: Bearer $TOKEN" http://127.0.0.1:8738/api/projects
```

## Configuration

```toml
[oidc]                         # reviewers' identity provider; it or [moenarch] is required beyond loopback
issuer = "https://accounts.example"
audience = "production-studio" # the studio's client ID
jwks_file = "jwks.json"        # the issuer's key set, relative to this file

[[projects]]
id = "mmorpg"                  # a-z 0-9 -
title = "MMORPG"
reviewers = [{ issuer = "https://accounts.example", subject = "248289761001" }]
producers = [{ name = "asset-tooling", token_sha256 = "…" }]
```

`production-studio hash-token < token.txt` prints a producer token's `token_sha256`; the token
itself is never stored. The key set is read at start: restart the service after the issuer
rotates its keys. A `[moenarch]` section signs reviewers in with their Moenarch account instead
of, or beside, an issuer ([Hosted on moenarch.com](#hosted-on-moenarchcom)).

## Roles

| Role | Authenticates with | May |
| --- | --- | --- |
| Reviewer (a person) | OpenID Connect ID token, or a Moenarch account session; `(issuer, subject)` listed in the project | read, claim, comment, decide |
| Producer (a tool or agent) | the project's producer token | upload bytes, submit and revise, read, comment, record integration |

ID tokens are checked as the zone host checks player tokens ([ADR 0017](adr/0017-account-authentication.md)):
an asymmetric signature (RS, PS, ES or EdDSA) by a key of the issuer's set, the issuer, the
audience, expiry and not-before within 60 s, and a lifetime of at most 24 hours. A producer
token can never decide, a reviewer cannot submit, and no request body names its author. A
project the caller is not a member of answers 404, whatever is in it.

`--dev` is refused with an `[oidc]` issuer or `[moenarch]` sign-in configured and on any
non-loopback address, and a configuration without either cannot serve beyond loopback.

## Workflow

A task reviews one logical asset; its revisions are the candidates submitted for it. The task's
state belongs to its latest revision:

```text
pending ──claim──▶ in_review ──decide──▶ approved | changes_requested | rejected
   ▲                                        │            │
   └──────────── new revision ──────────────┴────────────┘   (a rejected task takes none)
```

- A decision names its revision. Deciding anything but the latest revision is **stale** (409); a
  revision already decided, or claimed by another reviewer, is a **conflict** (409).
- A new revision names the latest revision it was based on (`based_on`); otherwise it is stale.
  It returns the task to pending, so it **invalidates an approval** (audited as
  `approval_invalidated`).
- Approval needs every technical check of the manifest to pass, and verifies the revision's
  bytes first.
- **Integration** is separate from approval: a producer records where the approved latest
  revision landed (a commit, pull request or release). Accepted content stays whatever was
  integrated last until a new integration.
- An **established** revision (#1691) is content the game already ships, reviewed as it is: its
  candidate and its `baseline` are the same shipped release entry. Approving it keeps the asset
  as it ships (nothing to integrate); requesting changes or rejecting it is actionable feedback
  for its producer like any decision, and the producer's next version is a revision of the same
  task. See [Established assets](#established-assets).
- Submitting the same manifest again (same review identity) returns the existing task and
  revision with `"duplicate": true` instead of creating one.

## Candidate manifest

`production-studio/candidate/1`, JSON. Bytes are referenced by SHA-256 and uploaded separately.

```json
{
  "schema": "production-studio/candidate/1",
  "asset": "figure/ranger",
  "candidate": { "name": "candidate.json", "sha256": "…", "bytes": 1234 },
  "recipe_sha256": "…",
  "artifacts": [{ "name": "lod0.glb", "sha256": "…", "bytes": 5678, "media_type": "model/gltf-binary" }],
  "producer_receipt": { "name": "receipt.json", "sha256": "…", "bytes": 99 },
  "game_revision": "mmorpg@ce91f31d",
  "geometry_export": { "name": "geometry.json", "sha256": "…", "bytes": 4321 },
  "review_config": { "cameras": ["game", "orbit"] },
  "baseline": "figure/ranger@accepted",
  "established": false,
  "technical": [{ "name": "triangle-budget", "status": "pass", "detail": "" }],
  "github_ref": "moritzbrantner/asset-tooling#913"
}
```

| Field | Meaning |
| --- | --- |
| `asset` | the project's logical asset ID (`A-Z a-z 0-9 . _ - : /`) |
| `candidate` | the producing tool's candidate manifest (asset-tooling's, moritzbrantner/asset-tooling#895); opaque to the service |
| `recipe_sha256` | the recipe that produced it, optional |
| `artifacts` | the candidate's files, unique names |
| `producer_receipt` | the tool's receipt, optional |
| `game_revision` | the game revision it is reviewed against |
| `geometry_export` | the game's read-only authoritative geometry export (#1434), optional; opaque |
| `review_config` | settings that change what the reviewer sees, such as `reference`, the model a piece is worn on (#1622, below) |
| `baseline` | the accepted content it would replace, optional |
| `established` | `true` when the candidate is the content the game already ships, reviewed as it is (#1691); `baseline` must then name that shipped release entry and revision. Optional, default `false` and then left out of the identity, so earlier manifests keep theirs; `true` changes the question the reviewer answers, so it is part of the review identity |
| `technical` | the tool's technical checks; any `fail` blocks approval |
| `github_ref` | the GitHub issue or pull request (`owner/repo#number`) decisions and reviewer comments are posted to, optional ([GitHub notices](#github-notices)); `githubRef` is accepted too. Kept on the task, never part of the review identity; a revision naming one relinks the task |

The **review identity** is the SHA-256 of the project and the whole manifest as canonical JSON
(sorted keys, lists sorted by name). The GitHub reference is not part of it. Changing any reviewed input, the game revision, the
geometry export or the review configuration is a new identity and so a new revision to review.

## API

Every route but `GET /api` needs `Authorization: Bearer <token>`. Bodies are JSON; unknown
fields are refused.

| Route | Role | Body → answer |
| --- | --- | --- |
| `GET /api` | anyone | service, manifest schema, size limit |
| `GET /api/projects` | any | `{projects: [{id, title, role, actor}]}`: the caller's projects, role and actor ID in each |
| `PUT /api/projects/{p}/blobs/{sha256}` | producer | raw bytes → 201 stored, 200 already stored; 422 if they do not hash to `sha256` |
| `GET /api/projects/{p}/blobs/{sha256}` | member | the bytes, verified against their digest |
| `POST /api/projects/{p}/tasks` | producer | manifest → 201 `{task, revision, identity, duplicate}` (200 when duplicate) |
| `GET /api/projects/{p}/tasks?state=&asset=` | member | `{tasks: [{id, asset, state, revision, reviewer, updated_at, integrated_revision, checks, failed_checks, established, github_ref}]}` (the latest revision's technical checks and whether it is established) |
| `GET /api/projects/{p}/tasks/{t}` | member | the task: revisions with manifests, decisions, comments, integrations |
| `POST /api/projects/{p}/tasks/{t}/revisions` | producer | `{based_on, manifest}` → as submission |
| `POST /api/projects/{p}/tasks/{t}/claim` | reviewer | `{revision}` → 204 |
| `POST /api/projects/{p}/tasks/{t}/decisions` | reviewer | `{revision, verdict: approve\|request_changes\|reject, note}` → 204 |
| `POST /api/projects/{p}/tasks/{t}/comments` | member | `{revision, body, anchor: {component, lod, clip, time_ms, camera, layer}}` (all anchor parts optional) → 201 `{id}` |
| `POST /api/projects/{p}/tasks/{t}/integrations` | producer | `{revision, reference}` → 204 |
| `GET /api/projects/{p}/audit?after=N` | member | `{events: [{seq, at, actor, role, action, task, revision, detail}]}` |
| `GET /api/projects/{p}/feedback?asset=` | member | `{feedback: [{task, asset, state, revision, decision, comments}]}`: what producers act on (below) |
| `PUT /api/projects/{p}/tasks/{t}/github` | producer | `{github_ref}` (`null` unlinks) → 204: links the task to a GitHub issue or pull request (#1669); audited as `github_linked` |
| `PUT /api/projects/{p}/references/{name}` | producer | `{sha256, bytes, media_type, note}` → 204: points a project reference at uploaded bytes (#1541); audited as `reference_set` |
| `GET /api/projects/{p}/references` | member | `{references: [{name, sha256, bytes, media_type, note, by, at}]}` |

Errors answer `{ "error": kind, "message": text }`: 401 `unauthorized`, 403 `forbidden` (wrong
role), 404 `not_found`, 409 `stale` or `conflict`, 422 `invalid`, `missing_artifact` (a
referenced digest was never uploaded) or `digest_mismatch` (bytes do not match their digest),
500 `storage`.

### Feedback for producers and agents

An agent that revises candidates polls one route and needs no task runner of its own:

```sh
curl -s -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:8738/api/projects/mmorpg/feedback?asset=figure/ranger"
```

It lists every task whose latest revision a reviewer sent back (`changes_requested`) or
`rejected`, with that decision (verdict, reviewer, note) and the comments on that revision,
anchors included. For a `changes_requested` task the agent submits
`POST …/tasks/{t}/revisions` with `based_on` set to the listed `revision`; a rejected task takes
no revision. A task leaves the list when its next revision arrives.

### GitHub notices

A task linked to a GitHub issue or pull request (`github_ref` in the manifest, or
`PUT …/tasks/{t}/github` for a task that exists) gets one GitHub comment per decision and per
reviewer comment (#1669), so the agent working on that issue sees it there without polling.
Claims, producer comments and integrations are not posted. A comment names the project, task,
asset and revision, the verdict, the reviewer's text as a quote, a comment's anchor (component,
LOD, clip and time, camera, layer) and a deep link into the inbox; it names no reviewer account
and carries no credential. The inbox shows the link beside the task's heading.

The service posts only with a `[github]` section:

```toml
[github]
studio_url = "https://moenarch.com/production-studio/"  # deep links start here; ends in /
token_file = "github-token"                              # relative to this file; else PRODUCTION_STUDIO_GITHUB_TOKEN
owner_token_files = { moritzbrantner = "github-token-moritzbrantner" }  # optional, per owner
```

A token is a secret on the server like a producer token, never in a repository or a comment. A
**fine-grained personal access token** reaches one owner's repositories: give it those
repositories with **Issues: read and write** and **Pull requests: read and write** (Metadata read
is implied), and list a second owner's token under `owner_token_files`; `token_file` serves every
owner without its own. A classic token needs `public_repo` (or `repo` for private repositories),
and its comments appear as its user. Without any token the service refuses to start.

Every decision and reviewer comment on a linked task queues a notice in the project's outbox,
written to `state.json` with the decision itself, and wakes a background worker; the review
answers at once whatever GitHub does. The worker posts through the REST API
(`POST /repos/{owner}/{repo}/issues/{n}/comments`, which serves pull requests too):

- While GitHub is unreachable, answers 5xx, refuses the token (401, 403) or limits the rate
  (429), a notice is retried after 30 s, doubling to an hour, 48 attempts (about two days) in
  all. A 404, 410 or 422 (no such issue, or it takes no comment) drops it at once. A dropped
  notice is logged; the decision stays in the studio.
- Each attempt is saved before it is sent, and each comment begins with a hidden marker naming
  its notice (`<!-- production-studio notice <instance>:<project>:<audit seq> -->`, the instance a
  random name of the data directory). A notice attempted before first searches the issue's
  comments for its marker and is only posted when none has it, so neither a lost answer nor a
  restart posts twice.

## Reviewer inbox

The service serves the inbox (`crates/production-studio/frontend`, React and Vite as World Studio
uses them) beside the API. A reviewer signs in with an ID token, the development link above or,
where the studio accepts it, their Moenarch account; everything else is the API with that
credential.

- **Project selector** in the bar: only the caller's projects; each keeps its own queue.
- **Queue**: tasks filtered by status (default: awaiting a decision), assignment (to me,
  unassigned), asset and kind (new candidates or established, shipped content, #1691), ordered
  mine-in-review, then pending, oldest first. Each row shows its latest revision, whether it is
  established, its reviewer and technical-check result; an established task names the shipped
  entry where a candidate shows its accepted baseline. **Review next** (key `n`) opens the first.
- **Task**: the revision under review is in the link and never changes by itself; a link
  without a revision pins the latest when it opens. It shows the accepted baseline, the
  revision it was based on and each artifact's type, size and SHA-256 against that revision
  (changed, unchanged, added), with downloads; the 3D review (below); the
  producer's **technical checks** apart from the **human decision**; claim, approve (disabled
  while a check fails), request changes and reject with a note; comments on that revision,
  anchored to a component, LOD, clip and time, camera or overlay layer; and the task's history
  from the audit trail.
- **Refusals** are never retried: a decision on a superseded revision (409 `stale`) says so and
  links the latest revision; a decision raced by another reviewer or tab (409 `conflict`) shows
  what was decided. The refusal takes focus.
- **Deep links**: `#/<project>/tasks/<task>/r/<revision>` and `…/c/<comment>`, copied from the
  task header and each comment.
- **Collapsible sections** (#1592): the task's sections and the 3D review's control groups and
  readouts open and close from their heading, and the browser remembers each choice. On a
  phone (800 px wide or less) the page scrolls as one under a slim bar whose reviewer label opens
  the full ID and account link; the queue folds away while a task is open, its filters sit behind
  a toggle and each row takes two lines; lighting, overlays, try-on, the baseline table, counts, common frame,
  findings and history start closed; and approve, request changes, reject and jumps to the
  decision note and the comment box stay in a bar at the bottom of the screen.

`scripts/smoke-production-studio.py` drives all of this in Chromium against a real
`serve --dev`, in two projects and across a restart; `--candidates` submits real candidate
folders such as asset-tooling's `test/fixtures/production-candidates`.

## 3D review

Terrain candidates use the same tasks, identities, decisions, comments and audit, with a
[terrain evidence viewer and producer adapter](TERRAIN_REVIEW.md). It displays synchronized
maps and matched captures; the game owns terrain verification and adoption. Delving Heights
is an already adopted reference, not a reopened decision.

A task whose candidate manifest is asset-tooling's `production-candidate-v1`
(moritzbrantner/asset-tooling#895) opens a synchronized 3D review
(`crates/production-studio/frontend/src/viewer/`, #1435). It is three.js and its glTF loader, as
the browser client and asset-tooling's animation viewer use them, loaded only when a task opens;
there is no renderer of its own and no gameplay is rebuilt: game shapes come only from the
revision's geometry export ([GAMEPLAY_GEOMETRY_EXPORT.md](GAMEPLAY_GEOMETRY_EXPORT.md)).

- **Without WebGL** (#1620). The review asks the browser for a WebGL context before it fetches
  anything. When there is none (hardware acceleration off, Brave Shields or fingerprinting
  protection), when the renderer still fails to build, or when the context is lost later, a panel
  takes the viewer's place: why, how to turn WebGL back on (`brave://settings/system`,
  `brave://gpu`, Shields), a *Retry* that asks again, and the revision's submitted pictures
  (PNG, JPEG, WebP; thumbnails or review renders) or a note that it has none. An error boundary
  keeps any other failure of the viewer inside that panel; checks, comments, decisions, baseline
  and history keep working.
- **Bytes first.** The candidate manifest, every level GLB and the geometry export are fetched
  through the API and hashed in the browser against the studio manifest and against the
  candidate manifest's own artifact list; a level that fails is not drawn and the failure is
  listed under *Technical validation*.
- **Clips and subject of a composite figure** (#1436, #1536). A figure without clips of its own
  plays the clip libraries its candidate names among its `sources` (role `clip-library`), which the
  revision submits as artifacts of the same digest, and those the review configuration adds by
  artifact name (`review_config.clip_libraries`, such as the clip a game sample plays); each is
  verified like a level, and one the revision did not submit fails under *Technical validation*.
  `review_config.subject` names the export subject to compare against when the candidate's asset
  is a composite the export does not name (the dressed Ranger against
  `humanoid.player.ranger.male.standard`); *Common frame* says which subject is bound and how, or
  why none is.
- **Compose and try on** (#1541). A figure part (the body or a garment, each its own candidate with
  its own levels on the shared rig) is shown alone or with the other parts of a look the game's
  catalogue lists that include it, such as the Ranger's starter outfit: the male body and its 7
  garments. Each part is shown or hidden on its own, in both panes, at every level and pose; a shown
  garment hides the body regions it covers, as the clients do. Another part that is a candidate draws
  its task's latest revision (the source pane its lowest level, the candidate pane the level it shows
  or its nearest below); any other part draws its accepted release, labelled so (a release is the
  library scene, untinted: the clients apply an outfit's zone looks when they merge). For every socket
  of the figure the reviewer may put on any catalogue item with a role the socket accepts (weapons,
  shields, quivers, bows, headwear, tools, loads); it rides the socket's joint by the game's offset
  and the item's grip, scaled by the body's held-item scale, so it follows clips, scrubbing and level
  switches in both panes. *Dress the class loadout* puts on the look's dressed items. Sockets
  offering nothing, items whose files are not in the studio and parts that cannot be drawn are listed
  with the reason. The catalogue is the revision's geometry export's `catalogue` when it has one,
  else the export the project publishes as its `gameplay-geometry` reference
  (`scripts/publish-studio-catalogue.py`), which is context only and never enters a review identity.
  A clip library a part names by digest but its revision did not submit (asset-tooling's automatic
  part candidates) plays from the catalogue's file of the same digest. All of it is viewer state: it
  never changes the candidate, its review identity or a decision.
- **Ghost** (#1622). A piece reviewed on a model it attaches to, such as trousers on the body, declares that
  model in `review_config.reference`: one of the revision's artifacts by name, as a string or
  `{ "artifact": "reference/humanoid.body.male.glb", "asset": "humanoid.body.male", "note": "…" }`
  (asset-tooling submits the male body's LOD 0 with the male garments). The review verifies its bytes against the studio
  manifest and draws it in both panes as a translucent, non-pickable ghost in the candidate's frame and scale, posed by
  the candidate's skeleton: each of its joints takes the drawn level's joint of the same name, so it follows every clip,
  scrub and level switch (joints the candidate lacks keep its rest pose). A socket-attached piece (a hairstyle or beard,
  whose own `Head` joint is its root) shares no skeleton with the body, only the joint it attaches by: a joint of the
  same name under another parent. The ghost then keeps its rest (bind) pose and is placed whole so that its joint of that
  name coincides with the piece's, which is where the figure's socket puts the piece in the game (asset-tooling submits
  the body of each hair fit's head). It sits behind the `ghost` overlay, on by
  default, and is whole whatever the shown garments hide. It is context only: it never enters the candidate manifest,
  the counts, findings, bounds or *Technical validation*; a reference the revision did not submit or whose bytes fail
  says so under the layer, which is *absent* when the revision declares none. Adding one is a new review identity, as any
  change to the studio manifest is, so a producer submits it as a revision.
- **Two panes, one view.** The left pane is the source level (LOD0) of the revision, or the
  previous revision at the same level; the right pane is the candidate. Both are drawn through
  one camera (the game's orbit rig from the export — behind the facing, shoulder offset, resting
  pitch, 50° — or a free orbit with Front, Side and Back), one clock and one light. Distance (with
  *Near*, *Switch* and *Far* presets around the first LOD switch), field of view, the sun and its
  intensity apply to both.
- **LOD.** Automatic picks the farthest level whose `switchDistanceM` the camera distance
  reaches; forcing a level holds it at any distance.
- **Time.** A candidate clip, or a game state of the export (`idle`, `walk`, `run`, `attack`):
  then each sample's presenter clip plays at its time on the candidate's own skeleton, and the
  game shapes follow the sample. Play, pause, speed, frame steps (one game tick, 1/60 s), scrub
  and *Contact frame* (the strike's `contactTick`) drive both panes; every level plays the same
  clip and time, so switching levels never jumps.
- **Overlays**, each a colour and independent: mesh, wireframe, rig, candidate sockets (its
  `socket.*` nodes, or else the joints its `rig.sockets` declares), candidate collision proxies
  (joint-local proxies follow their joint), the ghost of the reference model (above), game sockets (the bundle's, placed on the candidate's
  joint of that name; an armour socket's frame is where the figure-space armour piece's origin
  goes), game authored proxy, game collision (the movement capsule, a prop's simulated mesh) and
  combat volumes (the hurt volumes: head, torso and limb capsules, #1539; a schema 1 export's hurt box; while a strike is pending its traced slash, the segments its blade has
  passed solid and the rest of the cut faint, all of it magenta at contact, #1603; a jumping strike's
  slam sector). A layer with nothing to draw for the revision is disabled and says whether it is
  *absent* (the candidate declares no proxies), *not applicable* (a figure has no authored proxy)
  or *invalid* (a named subject the export lacks, declared sockets on joints the levels lack), with
  the reason, instead of an empty checked overlay (#1536). With a candidate clip, the game shapes
  stand at the sample whose presenter plays that clip, else at rest.
- **Common frame**, listed step by step: metres, right-handed, +Y up, facing +Z. Candidate
  centimetres or +Z up are converted, anything else is reported unsupported; game lengths are
  divided by `unitsPerMetre`; a sample is moved to its feet and turned back by its facing; a
  placed prop's simulated mesh is moved back to its asset frame; a figure is scaled to the
  collision height (`heightMetres`) from its bind-pose stature, as the clients draw it.
- **Counts** of every level are measured from the loaded bytes (triangles, vertices, materials,
  bones) and checked against the candidate manifest's declared counts, with the switch distances
  and the producer's checks.
- **KTX2 textures** (`KHR_texture_basisu`, #1471) are transcoded by three.js's Basis transcoder,
  served by the studio itself at `basis/` beside the page (so also under `/production-studio/`).
  three ships it as an embind build that compiles its invokers with `new Function`; the build
  (`frontend/scripts/basis-transcoder.ts`) swaps those for the equivalent closures, so the
  transcoder runs in its blob-URL worker under `worker-src blob:` without `'unsafe-eval'`. A
  texture that still cannot be decoded is drawn untextured and the review says *Texture not
  decoded* instead of refusing the model.
- **Findings at sampled poses** (the rest pose of a prop; the first sample of each game state and
  the contact sample of a figure) compare shapes and report, never change anything:
  *match*/*mismatch* where shapes should coincide (the candidate's proxies against the game's
  authored proxy and its unplaced simulated mesh, a lower level's silhouette against LOD0, a
  candidate socket against the game socket of the same name, clip durations against the game's);
  *differs by design* where the game deliberately keeps another shape (the posed mesh against
  the hurt volumes, limb proxies against the movement capsule); *unsupported* for what neither side
  can compare (a clip the candidate lacks, masked clip layers whose bones the export does not
  name, every entry of the export's `missing`); *info* for distances worth a look (the weapon
  hand against the traced slash at contact).
- **Comments on this view.** *Comment on this view* fills the comment anchor with the level, the
  clip or game sample and time, the camera (`orbit d=12.3m fov=50 az=30 el=15`) and the enabled
  overlays; *Show in 3D* on an anchored comment restores that view.

`crates/production-studio/fixtures/candidates/` holds two candidates for
`settlement.props.barrel`: `barrel`, whose box proxy is the game's authored proxy, and
`barrel-mismatched`, deliberately too wide and tall. `bun scripts/review-fixtures.ts` rebuilds
them; `--ranger <bundle> --out DIR` builds a Ranger candidate from the fetched figure bundle with
the clips the game plays, a simplified LOD1, weapon sockets and joint-local capsules (a stand-in
until asset-tooling#896 submits the real chain). `bun test` covers the frame, LOD choice, the
timeline, anchors and comparisons; `scripts/smoke-production-viewer.py` drives the viewer in
Chromium against a real `serve --dev`: transforms against the export, automatic and forced LOD at
the three distances, both panes' clock through play, steps, scrub and the contact frame, overlay
toggles, the mismatched barrel and an anchored comment, with screenshots in `--out`.
`scripts/check-production-review.py` checks one existing review, local or hosted, read-only with any
token that may read the project (#1536): the subject is bound, the timeline offers game states and
clips beyond the bind pose, both panes keep one clock through play, speed, steps, scrub and forced
levels, and every layer is drawn in both panes and toggles alone or is disabled with its reason;
screenshots of non-bind poses in `--out`. `--no-subject` skips those for a review without an export subject (a
figure part); `--look class.ranger.male` composes the part with the look and checks every part drawn in
both panes at every level and hidden and shown alone; `--try hand_r.weapon=equipment.sword.arming`
(repeatable) checks the item rides its socket in both panes at every level and moves with a clip
(#1541). `bun test` covers the compose and try-on rules (`viewer/compose.test.ts`).

## Hosted on moenarch.com

The owner's studio runs at <https://moenarch.com/production-studio/> on the shared Hetzner host
([ADR 0021](adr/0021-production-studio-on-moenarch-com.md), Atlas 6.3.i1463). The
moritzbrantner/moenarch.com repository deploys it like its other native services: its
`deploy/versions.env` pins the mmorpg revision (`PRODUCTION_STUDIO_REV`), `deploy/deploy.sh`
builds the binary and the inbox, and the host runs the `production-studio` unit on
`127.0.0.1:8738` behind the edge, which strips the `/production-studio/` prefix. The inbox uses
relative URLs, so the same build serves at `/` locally. Its `deploy/README.md` has the update,
backup and rollback steps.

```toml
# /etc/moenarch/production-studio.toml (host-owned, read as a systemd credential)
client_ip_header = "x-real-ip"   # the edge sets it; the failed sign-in limit counts by it

[moenarch]
accounts_url = "https://moenarch.com/accounts/"              # sign-in page; reviewers' issuer
verify_url = "http://127.0.0.1:8790/v1/sessions/verify"      # account service, private listener

[[projects]]
id = "mmorpg"
title = "MMORPG"
reviewers = [{ issuer = "https://moenarch.com/accounts/", subject = "<account id>" }]
producers = [{ name = "coordinator", token_sha256 = "…" }, { name = "asset-tooling", token_sha256 = "…" }]
```

To post decisions to GitHub ([GitHub notices](#github-notices)), the operator adds `[github]` with
`studio_url = "https://moenarch.com/production-studio/"` and installs the owner's token files as
systemd credentials beside the configuration (`github-token`, and `github-token-moritzbrantner` for
asset-tooling's issues when the first token is a fine-grained one of `moenarch-games`), then
restarts the unit. Until then tasks keep their links and nothing is queued.

- **Reviewers** sign in on <https://moenarch.com/accounts/> with a passkey (or the email
  recovery link) and open the studio: the account service's `moenarch_session` cookie reaches
  the studio on the same host. The studio verifies it with the account service as its
  [session contract](https://github.com/moritzbrantner/moenarch.com/blob/main/services/accounts/docs/session-contract.md)
  prescribes and keeps a positive answer for at most 60 seconds, so a sign-out or revoked
  device ends studio access within a minute. A signed-in account that no project lists sees its
  principal (`reviewer:https://moenarch.com/accounts/#<account id>`) in the inbox; the operator
  adds that account ID to the project's `reviewers` and restarts the service.
- **Producers** send `Authorization: Bearer <token>` to `https://moenarch.com/production-studio/api/…`.
  The operator generates a token (`head -c 32 /dev/urandom | base64 | tr '+/' '-_' | tr -d =`),
  hands it to the producer as a secret file, and puts only `production-studio hash-token`'s
  digest into the configuration.
- **asset-tooling submits automatically** (moritzbrantner/asset-tooling#906): after a rolling
  release publishes, its `Publish rolling releases` workflow builds a `production-candidate-v1`
  for every new or changed entry and submits it as the `asset-tooling` producer (the token is
  that repository's `PRODUCTION_STUDIO_TOKEN` secret). A new asset becomes a task, a changed one a
  revision of its task (`based_on`), and unchanged bytes are a no-op. Checks the published bytes
  do not meet arrive as failed technical checks, which block approval. These candidates carry no
  geometry export (`game_revision` is `unbound: no game geometry export`), so the game layers
  show as absent. asset-tooling's `docs/production-studio-submission.md` describes the flow.
- **The game's catalogue** for compose and try-on (#1541) is published by a producer: export it
  from the deployed revision with the fetched bundles and run `scripts/publish-studio-catalogue.py`
  (`--url https://moenarch.com/production-studio --export …/gameplay-geometry.json --token-file …`).
  It uploads the files the catalogue names (released parts, items and the bodies' clip libraries,
  about 85 MB for every look; `--looks` narrows the parts) and points the `gameplay-geometry`
  reference at the export. Publish again when the game's looks, sockets or items change.
- **Security**: every data route needs a credential; only the inbox's files and `GET /api` (which
  names the sign-in page) answer without one. Cookie-authenticated writes must carry the
  `Origin` of the account service (`https://moenarch.com`), or they answer 403 `cross_origin`.
  After 20 refused credentials within a minute from one client address, that client's API
  requests answer 429 `rate_limited` until the minute ends. While the account service does not
  answer, Moenarch reviewers get 503 `accounts_unavailable`; producers keep working.

## Established assets

Assets shipped before automatic submission, or never reviewed, reach the inbox as **established**
tasks (#1691) through `scripts/studio-established.ts`, run as the `mmorpg` producer. It reuses
asset-tooling's submission flow (its `docs/production-studio-submission.md`) rather than copying it:
asset-tooling's CLI builds and verifies each entry's `production-candidate-v1` from the live
release, uploading nothing, and its submission module composes the studio manifest (facets,
checks, clip libraries, reference model) and talks to the API. The script decides only what the
game ships and binds it to the game:

- **What the game ships**: every model entry of every bundle `scripts/bundles.json` fetches (the
  placed kits, creatures, figures and items), read from the fetched `web/public/<dest>/manifest.json`
  (or the live release's, for a release published file by file). Releases asset-tooling cannot
  review (effects, audio, terrain) are listed with its reason. A candidate whose source entry
  differs from the fetched one is refused: run `scripts/fetch-bundles.sh` first.
- **The established revision**: `established: true`, `baseline`
  `<release>:<key>:<variant>@<sha256 of the shipped LOD0 entry>`, the game's geometry export as
  `geometry_export` and its revision as `game_revision` (`mmorpg@<commit>`), and, from
  `scripts/studio-established.json`, the issue decisions go to (`github_ref`) and an optional
  export `subject`. The bear and the boar link to moritzbrantner/asset-tooling#961, so a request
  for changes on either posts there ([GitHub notices](#github-notices)).
- **Idempotent**: nothing is sent when the asset's newest task already holds the shipped bytes
  (reviewed or awaiting review, as a candidate or established; only its link is updated) or a
  producer's candidate of it awaits a decision. A decided task holding other bytes gets the
  shipped bytes as a revision; a rejected one, or none, a new task. Repeat it to work through
  the backlog a few assets at a time.

```sh
# A checkout of asset-tooling's main with `bun install` (default ../asset-tooling, or --asset-tooling DIR);
# its CLI downloads the live releases with gh.
cargo run -p mmorpg-presentation --example export-gameplay-geometry -- --out artifacts/catalogue
bun scripts/studio-established.ts list --url https://moenarch.com/production-studio \
    --token-file ~/.config/production-studio/mmorpg-producer.token          # every shipped asset and its task
bun scripts/studio-established.ts submit --assets 'greyhaven.wild.bear,greyhaven.wild.boar' \
    --export artifacts/catalogue/gameplay-geometry.json --url https://moenarch.com/production-studio \
    --token-file ~/.config/production-studio/mmorpg-producer.token          # add --dry-run to only plan
bun test scripts/studio-established.test.ts
```

`--assets` takes comma-separated `*` globs (`greyhaven.wild.*`); without it every shipped asset is
chosen. `--github-ref owner/repo#n` links assets the mapping does not name.

## Bytes, storage and audit

Uploaded bytes are stored per project under their digest (`<data>/projects/<p>/blobs/<sha256>`)
and verified when uploaded, before a submission is accepted, before approval, before integration
and whenever served. Missing or altered bytes refuse the request; a failed verification during
approval or integration is recorded in the audit trail (`verification_failed`). Uploading the
true bytes again repairs the store.

Tasks, revisions, comments, decisions, integrations, the append-only audit trail and the GitHub
outbox of every project are kept in `<data>/state.json`, replaced atomically after each change. One process
serves one data directory.

## Boundaries

- The service links no game crate and no game crate links it
  (`mmorpg-game-server/tests/dependency_boundary.rs`). It has no write path into gameplay or
  content: integration is something a producer does elsewhere and records here.
- It does not generate or interpret geometry, run jobs, register assets or track general
  tickets. asset-tooling owns generation, profiles and candidate manifests; each game owns the
  export of its authoritative geometry.
- The owner's studio is hosted on moenarch.com (above, #1463); the second game and multi-team
  hosting questions are #1437.
