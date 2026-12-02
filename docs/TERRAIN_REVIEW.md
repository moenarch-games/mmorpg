# Terrain review in Production Studio

Terrain candidates use the existing authenticated review API and inbox (#1453, campaign #1431).
`content/greyhaven/authoring/terrain-review.ts` is the MMORPG producer adapter; the inbox's
`src/terrain/` view displays its `production-studio/terrain-review/1` configuration.
[World Studio](WORLD_STUDIO.md) retains capture, paint import and reconciliation. `worldgen`
retains generation; MMORPG retains the fixture, protected geometry, physics and adoption.
Production Studio retains authenticated decisions, exact identities, comments and audit.

## Review a new candidate

Bake with the existing [terrain candidate command](TERRAIN_CANDIDATE.md). From the repository
root, with a producer token in `PRODUCTION_STUDIO_TOKEN`:

```sh
C=artifacts/terrain-candidate/my-region
R=artifacts/terrain-review/my-region

# Existing candidate-build verification and the zone's Delving Heights traversal test.
bun content/greyhaven/authoring/terrain-review.ts check-physics --candidate "$C"

# Include maps/ and optional shots/{native,browser}-{live,candidate}/ before packaging.
bun content/greyhaven/authoring/terrain-review.ts prepare --candidate "$C" --out "$R" --stage landscape
bun content/greyhaven/authoring/terrain-review.ts submit --package "$R"

# After a human approves the landscape, inspect the detailed erosion evidence.
bun content/greyhaven/authoring/terrain-review.ts prepare --candidate "$C" --out "$R-erosion" --stage erosion
bun content/greyhaven/authoring/terrain-review.ts submit --package "$R-erosion"

# Read-only handoff: requires the latest exact snapshot's landscape AND erosion approvals.
bun content/greyhaven/authoring/terrain-review.ts approved --package "$R-erosion"
```

`--url` defaults to `http://127.0.0.1:8738`, `--project` to `mmorpg`. Remote origins require
HTTPS; credentials stay in the environment, redirects are refused and calls are bounded.
The adapter finds the region's existing task; `--task ID` disambiguates it. The service still
authorizes roles, verifies bytes, deduplicates identities and refuses stale/concurrent changes.
An agent cannot approve a revision with its producer token.

The package contains `manifest.json` and `files/`: original `candidate.json`, `candidate.bin`,
authoritative `fixture/fixture.json`, existing maps and worldgen diagnostics, supplied matched
captures and verification/traversal evidence. Every file has a SHA-256 and length. Settings,
seed hierarchy, generator/input commits, content revision, protection conflicts and source
findings come from the existing outputs. The browser verifies the source manifest and every
displayed image through the authenticated blob API; failed images are not displayed.

The inbox compares accepted/candidate relief, slope, geography overlays, protection/height
delta, drainage and supplied matched native/browser views. Both panes share pan and zoom:
drag either pane, use arrow keys and +/- or the slider, and **Fit both views** to reset.
**Comment on terrain view** uses existing component/layer/camera anchors; **Show terrain view**
restores it. Collapsible inspectors expose parameters, seeds, conflicts and checks. Region
history links exact revisions. Diagnostic colours are producer-rendered evidence, not another
terrain, drainage or walkability implementation in the service.

`check-physics` records the exit status/log of existing `terrain_candidate.py --verify` and
`cargo test -p mmorpg-core --test world --locked delving_heights`, bound to the candidate and
fixture hashes. This is the **Delving Heights fixture**, not proof of traversal in other
regions: extend the runner with each new region's authoritative route before using it there.
Missing/failing physics evidence, moved exact/edge samples, dirty generation inputs or a
non-repeatable bake prevent approval through the normal technical-check field. These are
producer-reported checks, like other Studio technical checks, not independent attestation.

## Landscape first, then detail

One logical asset `terrain/greyhaven/<candidate-name>` has one region task. Revisions review
cumulative snapshots. Advancing one stage requires the latest preceding stage's human approval;
its exact revision and review identity become the next revision's `parent`. The snapshot binds
all artifacts, reviewed configuration, baseline, technical evidence and game revision; only the
stage and parent pointer are excluded. Changing inputs restarts the snapshot at landscape.

The existing service revision transition makes the latest review pending and invalidates its
previous approval. Old decisions stay historical. The inbox follows only identity-matched
parents in the same task/snapshot; retrying the same submission stays idempotent. This sequence
is enforced by the **MMORPG producer adapter**, not a game-specific service state machine.
Other producers can use the generic API, which grants no authority to adopt terrain.

`approved` verifies that the local package bytes match the latest complete human approval and
prints its task, revision, review identity and terrain hash. Then use the existing explicit
owner-approved adoption/check workflow, review the content diff and record its actual content
commit through `POST /api/projects/{p}/tasks/{t}/integrations`. No automatic terrain import or
new content registry is introduced. Existing manual adoption remains available; this change
does not retrofit a mandatory service dependency into it.

The complete target sequence is landscape → erosion → materials → vegetation → placement.
The current terrain producer accepts **landscape and erosion only**: it refuses the other
stages until their real outputs and game checks exist. Their labels show as not approved.

| Changed input | Reviews that must be repeated |
| --- | --- |
| Parent/region seed, landform/profile, extent, seams, authored height, geometry locks | Landscape and all downstream layers |
| Erosion recipe/seed, drainage, water/road protection, eroded heights | Erosion and detail layers; the current cumulative adapter conservatively restarts at landscape |
| Material recipe, biome/climate inputs, material protection | Materials and dependent vegetation/placement; pure shader cosmetics need not invalidate terrain geometry |
| Vegetation seed/density/species/exclusions | Vegetation and placement depending on it |
| Gameplay placements/collision/clearance | Placement and affected game checks; a resulting terrain edit also invalidates upstream terrain |
| Reviewed camera/map configuration, evidence bytes, technical check or game revision | New exact-revision review; currently a conservative snapshot restart |

Selective invalidation needs actual per-layer outputs/dependency hashes. Do not infer independence
from a label or carry an old approval to changed inputs. World/continent/region/subregion seeds
remain distinct from output locks. Last integrated content stays active while a candidate is reviewed.

## Delving Heights: already adopted

```sh
bun content/greyhaven/authoring/terrain-review.ts fixture --out artifacts/terrain-review/delving-heights-adopted
```

This reads the real import record and verifies the unchanged 302,616-byte artifact, SHA-256
`dd0b14a812d83f7540b08594aa65360561788683df69c357e6118aeb40ba24f0`. It includes the existing
review's comparison sheets/captures, parameters, seeds and checks (2,029 exactly protected
samples, none moved). The completed 646 m route is documented there; its historical result is
not minted as a new Studio execution/approval. The fixture cannot be submitted. Adoption under
#1395 and Atlas 5.1.i1395 remains settled. Original combined comparison sheets are shown as
such, not reconstructed as per-surface files. A further refinement is a new candidate.

## Small implementation slices

1. **This change:** adapter, existing authoritative check runner, landscape/erosion handoff,
   synchronized evidence view, anchored feedback and region history over the unchanged service.
   Delving Heights is a read-only adopted integration fixture.
2. **Adoption consumer:** connect the existing import command directly to the latest final
   review and actual resulting content commit, with a current-input/seam recheck. Keep this
   separate from the completed Delving Heights adoption; the service must not edit content.
3. **Each real detail layer:** connect worldgen/material/ecology/placement outputs to the same
   region snapshot, export matching game-owned checks and enable that stage. Derive selective
   invalidation from its actual dependencies, without a new orchestration service.

Verification: `bun test src/terrain` and `bun run build` in the Production Studio frontend.
Tests cover the adopted identity, candidate tampering, missing physics evidence, landscape-first
approval, parent identities and upstream invalidation. Browser evidence using the adopted
read-only API fixture verifies the view, not a new real-service approval or traversal run.
