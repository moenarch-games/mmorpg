# Geography fixture for offline generation

A read-only export of a terrain zone's current geography round one named area (Greyhaven's
unless `--zone` names another, [below](#any-terrain-zone-2088)), for the shared
`worldgen` generator to refine offline (#1393, campaign #1392). The first fixture is **Delving
Heights** (area 25, atlas region `greyhaven-delving-heights`) with 200 m of its neighbours. The
fixture is not a second editable atlas: `content/` stays the authority, nothing is written there,
and a generated candidate comes back only through reviewed adoption (Atlas 5.1.i1393). Exporting
changes neither the content revision nor gameplay or placement.

```sh
uv run content/greyhaven/authoring/geography_fixture.py --out artifacts/geography-fixture/delving-heights
uv run content/greyhaven/authoring/geography_fixture.py --check artifacts/geography-fixture/delving-heights
uv run content/greyhaven/authoring/geography_fixture.py --zone isendale --area Tarnwick --margin 4000 --out artifacts/geography-fixture/isendale
uv run content/greyhaven/authoring/geography_fixture.py --self-test
cargo test -p mmorpg-scenery --example export-geography-fixture
```

`--area` takes any name or ID in the zone's `areas.json`, and `--margin` sets the metres of
surroundings (default: `atlas.py`'s 200 m zone margin). Every run builds the fixture twice and
refuses when the bytes differ. `--check` exports again and compares the result with a saved
fixture byte for byte. The output is generated and stays out of the repository.

## Any terrain zone (#2088)

`--zone` names the terrain zone by its directory under `content/` (default `greyhaven`;
`content/greyhaven/authoring/terrain_zone.py` lists them). The fixture is then that zone's: its
ground, areas, design, sites and seeds, its own protection policy
(`content/<zone>/authoring/generation-protection.json`) and the sources under `content/<zone>/` and
`content/world/`. The Rust half reads the zone through `mmorpg_greyhaven::terrain_zone::TerrainZone`
(`export-geography-fixture --zone NAME`). What only Greyhaven has stays Greyhaven's: the Outpost,
brook, shrine and cave locks, World Studio's paint and the footbridge. Isendale's level pad is its
spawn pad at Tarnwick.

The subject's atlas region is the zone's region of the area's name. In a zone of one atlas region
(Isendale's areas lie inside `r006`) it is that region. A whole-zone fixture takes any area with a
margin the zone grid clips on every side, such as Isendale's Tarnwick with 4 000 m.

## Where each part comes from

No new geography owner: each part is read from the source that already owns it.

| Part | Source |
| --- | --- |
| 4 m heights, the window's datum | the zone's terrain: `greyhaven_vale::terrain()` (`zone_ground`: the heart, `design` landscape, graded roads, paint); not the drawn relief |
| Fine ground near water | the terrain's fine patches (`layers.finePatches` of the core export, #1625): only a build with some, such as a candidate build, lists them |
| Named area per sample, the subject's rings, shared edges | `greyhaven_vale::areas()` (`content/greyhaven/areas.json`, Atlas 5.2.4.i1063) |
| Biome per sample | `mmorpg-scenery`'s drawn biomes |
| Locked samples | World Studio's paint lock (`mmorpg_scenery::paint::lock_reasons`, the same rule as `locked_cells`) |
| Roads, rivers, lakes, fords, footbridge | `greyhaven_vale::design` (`content/greyhaven/design.json`), `crossings`; profiles sampled from the zone's ground |
| Water volumes (`hydrology.waters`) | the zone's own volumes, as the rules swim in them: Stillwater, the brook and its inflow and outlet, the marsh pools, the designed rivers' reaches (#1598) |
| Gameplay sites | the zone's content: creature spawns, NPCs, landmarks, caches, evidence, gather nodes, dens, structures and collision geometry, each with the quests that send players there |
| 40 m and 16 m scales | `content/greyhaven/region.json` (`atlas.py zone-export`) and `content/greyhaven/terrain.json` (`region_design.py`), cropped round the window |
| Atlas region, borders, junctions, neighbours, atlas rivers | `content/world/` through `atlas.py`'s `load_layers` and the map export's labels |
| Seeds per scale | continent `atlas.json`, region `region_design.py`, sub-region `terrain::SEED` and each design forest's and rockfield's seed |
| Hand placements, terrain patches, atlas overrides | `content/greyhaven/dressing/`, `terrain-patches/`, `content/world/overrides/` |

The core half is `cargo run -p mmorpg-scenery --example export-geography-fixture -- [area
[margin metres]]` (JSON on stdout). `geography_fixture.py` adds the atlas, coarse scales, edits,
policy, fingerprints and preview to it.

## Frame

Units are centimetres (simulation units), +X east, −Z north. Heights are relative to Greyhaven's
reference elevation (400 m, `content/world/anchors.json`). The window is a row-major block of the
zone's 4 m grid: `window.zoneCell` is its first cell in `frame.zoneGrid`, and `window.clipped`
marks the sides where the zone grid cut the margin short. For Delving Heights that is the north and
the east. Context beyond those sides is in the 40 m `scales.atlas` grid.

## Protection

Every sample carries its rules as a bit set (`layers.rules`, named in `rules`). The rules are:

- World Studio's locks: outpost, brook, shrine, cave, water, structure and region trunk/boulder.
- The authored collision geometry.
- The heart and its blend band.
- Roads and their banks; river channels and banks; lakes and shores.
- Level pads and their aprons.
- Footbridges and fords.
- Gameplay sites and the zone boundary.
- Painted heights and biomes.
- Forests and rockfields.
- The ground beyond the walls.
- Hand placements, terrain patches and the atlas overrides.

The committed policy, `content/greyhaven/authoring/generation-protection.json`, gives each rule a
class per generation layer: height, erosion, scatter, material and cosmetic. The classes are:

- **exact**: preserve the current value, or exclude generation.
- **blend**: generate inside the authored influence, weighted towards the current value.
- **free**: generate.

A sample's class on a layer is the strictest of its rules' classes. The result is in
`protection.<layer>` (0 free, 1 blend, 2 exact). `masks.json` holds the same classes as 0/128/255
weights in asset-tooling's terrain-patch mask layout, with `exclusion` as the exact height mask.
Locking geometry never locks materials or cosmetic detail by itself (Atlas 5.1.i1393-2).

Engineering choices, which owner review may change:

- Structures, collision geometry, water, roads, river channels, pads and fords are exact.
- Banks, aprons, the heart's blend band, sites, the boundary and the region's trunks and boulders
  blend.
- Forests and rockfields constrain only scatter and material.
- `dressing/nature.json` is the scatter layer's current output, not a hand placement.

**Fail closed.** The export stops, writes nothing and prints a conflict report when:

- a file under `content/greyhaven/` or `content/world/` (apart from `authoring/` and `export/`) is
  not declared in the policy's `sources`, so its precedence against generated candidates is
  undecided;
- the export raises a rule that has no known class on every layer;
- two manual edits claim one sample's layer exactly, unless `editPrecedence` orders them;
- a manual edit changes a layer that a lock keeps exact.

`--self-test` checks each of these refusals on synthetic input.

## Checks

The example's test (`cargo test -p mmorpg-scenery --example export-geography-fixture`) exports
Delving Heights twice and compares the results. It also checks that:

- each sampled height equals the zone terrain's sample at the same grid address, and the content's
  `ground_at` at the same point;
- each sampled area ID equals the core's area lookup;
- every structure, collision-geometry footprint, water sample and site is protected;
- no painted height sits on a locked sample;
- the window holds the whole area, its neighbours and ground beyond the walls.

`geography_fixture.py` checks the fixture against the committed files independently:

- the window lies on the lattices of the zone grid, `region.json` and `terrain.json`;
- the subject is the `areas.json` polygon with that ID and name;
- every 9th sampled area ID matches a point-in-polygon test on `areas.json`;
- the atlas has exactly one Greyhaven region of that name.

`checks` in the fixture records these results, with the per-layer counts of exact, blend and free
samples.

## Provenance

`provenance.inputs` holds the SHA-256 of every declared source, the policy, the exporter and the
authoring scripts. `contentRevision` is the zone's content revision, and `atlas.source` is
`atlas.py`'s source digest. `fingerprint` is the SHA-256 of the fixture without that field.

## Preview

`preview.png` is `region_design.py`'s terrain preview of the window, with these overlays:

- the exact height protection in red and the blended protection in amber;
- the subject's outline in white and its neighbours' outlines in grey;
- the atlas borders and their junction anchors in yellow;
- the sites as dots.

The zone's area borders and the atlas borders differ inside Greyhaven: the areas were traced from
the zone's geography (Atlas 5.2.4.i1063), the atlas borders from the 40 m atlas. Both are in the
fixture, and they share the outer outline.
