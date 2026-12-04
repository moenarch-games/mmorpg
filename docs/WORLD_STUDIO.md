# Greyhaven World Studio

A local web app for reshaping the valley: find a place on a map rendered from the
game, paint it in Krita, bring the paint back, and hand the consequences to an agent.
It builds on the scripts in [the Krita workflow](WORLD_LAYOUT_EDITOR.md#painting-terrain-and-biomes-in-krita).

## Start it

Needs a repository set up with `mise run setup`, and Krita to paint with.

```sh
(cd crates/mmorpg-world-studio/frontend && bun install --frozen-lockfile && bun run build)
cargo run -p mmorpg-world-studio
```

Open <http://127.0.0.1:8737/>. On first use, **Render the map** builds the game and
photographs the zone into `artifacts/studio/world/tiles`.

## The workflow

1. **Frame the place.** Pan and zoom until the frame covers it, and choose its size and detail.
   The map runs on `@moritzbrantner/maps`.
2. **Paint it in Krita.** Download the layered document, paint the `paint height` and
   `paint biome` layers, save as `.ora`, and upload it. The layer images are also shown.
3. **Change the terrain.** The studio reports what the paint would change. Applying it creates
   branch `world-edit/<id>` in a worktree under `artifacts/studio/worktrees/`. The checkout
   the studio runs from stays untouched.
4. **Let the agent reconcile it.** Describe what the place should become. The studio starts
   `claude -p` in that worktree with a brief of what changed (`src/brief.rs`). It may edit
   files, run `cargo test`, `check` and `fmt`, and commit to the branch, up to $5. It cannot
   push. Review the branch like any other, and remove it with
   `git worktree remove artifacts/studio/worktrees/<id>` when done.

Set `WORLD_STUDIO_AGENT` to run a different executable with the same arguments.

## Review a Delving Track site

Open **Site review** in World Studio. This bounded offline pilot uses Delving Heights' adopted
terrain refinement (Atlas 5.1.i1395), the live geography fixture, its named area, Delving Track's
sampled profile, gameplay sites, and the layer and hand-placement protections. Fetch the
settlement bundle with `scripts/fetch-bundles.sh` before reviewing a layout. The authoring
command uses `uv` with the geography fixture's NumPy and Pillow dependencies.

1. Choose a **trail rest** or **trail lookout**, a walking-distance target, maximum approach
   grade and allowable pad relief. Bake a candidate. Its seed defaults to the adopted terrain's
   erosion-layer seed. An optional centimetre X,Z pin keeps a site fixed across edits.
2. Compare the parent and candidate maps. The 4 m terrain lattice supplies level changes along
   straight, 16–64 m approaches from the existing track. A whole corridor and 16 m square pad
   must fit inside the named area. Unclaimed pad samples and the approach's road/bank exemption
   preserve existing placements, water and banks, gameplay sites and other protected land.
   Candidates are ranked by travel-target error, accumulated rise/fall and relief. A lookout
   also values elevation. The seed picks among the five best feasible approaches. Expand the
   rejected alternatives for reasons and example coordinates. Infeasible requirements produce
   a conflict for the author to revise.
3. Reject, edit and bake again, reroll the current layer, or **Approve and lock** the exact
   candidate. **Local layout** requires a current locked site. It reserves the accepted path
   and pad on existing ground, then places a bench alongside the approach with a fingerpost
   (rest) or lantern (lookout) opposite. Set the bench side or let the seed choose.
   Both transforms use world centimetres and quarter turns. The exact scene comes from the
   fetched settlement kit, and the triangles come from the zone's generated solid parts for
   that asset with the same placement transform. The plan view draws those placed triangles.
4. Refresh inputs to compare current geography and kit identities. Editing a locked layer
   produces a separate draft. Replacing the lock requires an explicit decision, after which
   dependent candidates are marked stale and remain inspectable. Rejections leave existing
   locks intact. Old revisions, diffs, previews and decisions survive a restart under
   `artifacts/studio/sites`. A stale browser version cannot approve a newer candidate.

After building World Studio and its frontend, the focused editor check runs the real sequence
in Chromium with a disposable review directory:

```sh
uv run --with playwright scripts/smoke-site-review.py
```

It bakes both stages twice, compares source and parent hashes, checks the placed mesh vertices
and triangles, rejects a site draft, and retains a stale locked layout after changing its site.

The local lock authorizes only the next **offline authoring** stage. The pilot has no placement
import or game runtime consumer. The gradewise route assessment is an authoring estimate.
The zone's existing `tests/world/delving_heights.rs` exercises the established Delving Track
crossing and hillside; it does not walk a proposed spur. Historical settlement phases remain
downstream (Atlas 5.1.i1398-2). Terrain candidate review and adoption retain their existing owners.

## Finding clear ground

To place an animal, prop or spawn, ask `mmorpg-scenery`'s `clear-spot` example for the nearest
clear ground (#863). Coordinates and distances are in units (100 per metre), as content source
writes them:

```sh
cargo run --release -p mmorpg-scenery --example clear-spot -- --near 52000,66000 --radius 300 --off-routes --count 5
```

It indexes Greyhaven once (about 2 s): colliders and static meshes, props with colliders, the
cottages' footprints, roads, lakes, lake beds and rivers. Each spot printed has nothing within
`--radius` (default 200) and lies at least two radii from the others. `--shore` keeps spots
300–900 units from water, `--off-routes` keeps clear of every resident's walk home and errand
legs, and `--avoid-fields` keeps off the farmland's fields. `--max-distance` (default 20000)
and `--step` (default 50) bound the search. It prints each spot in units and metres, with its
ground height and its distance from water within 900 units. It exits with status 1 when no
spot is clear.

## Boundaries

Generated terrain candidates are reviewed in [Production Studio](TERRAIN_REVIEW.md), using
the existing candidate maps and game-owned checks. World Studio handles capture, paint import,
agent reconciliation and the local site/layout pilot over adopted terrain.

The studio is development tooling: no game crate links it and it links none
(`mmorpg-game-server/tests/dependency_boundary.rs` checks the resolved graph). It does run game
code, as a separate program rather than a link: it asks each checkout for its terrain by running
`cargo run -p mmorpg-scenery --example export-world-layers` there (`src/grid.rs`), so a
branch's worktree answers with that branch's paint. One program serves the app and offers the
same capture and import as `capture` and `import` commands. It starts programs and creates
branches, so it listens only on the loopback address and refuses requests whose `Host` or
`Origin` is anywhere else; do not put it behind a proxy.

Jobs run one at a time. Exports and edits survive a restart in `artifacts/studio/state.json`;
job logs do not. Exports render from the last `web/dist`, and an edit starts from the current
`HEAD`, so merge or discard one edit before starting another on the same ground. The map shows
the last render: use **Re-render map** after merging an edit.
