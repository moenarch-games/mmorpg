# Gameplay geometry export

The game's half of an asset review (#1434, Production Studio #1431): one self-describing JSON
file with the gameplay geometry and animation context a candidate asset is reviewed against.
The review service stores only the file's SHA-256 and a reference to its bytes; the synchronized
viewer (#1435) reads the file itself. Nothing in the file is generated for the review: every
shape and timing is read from the code that simulates or presents it, and a layer the game does
not have is listed under `missing`, never approximated.

```sh
cargo run -p mmorpg-presentation --example export-gameplay-geometry -- --out DIR --check
cargo run -p mmorpg-presentation --example export-gameplay-geometry -- --class ranger --sex female --bundles web/public/characters
```

`--out DIR` writes `DIR/gameplay-geometry.json` and `DIR/gameplay-geometry.json.sha256` (the
export hash a review binds); without it the JSON goes to stdout. `--check` exports twice and
fails unless the bytes are identical. The game revision is the checkout's commit (`-dirty` with
local changes), or `MMORPG_GAME_REVISION`.

## What it runs

The exporter runs `mmorpg-core`'s zone in its own process on a flat review stage (200 m of
ground, gravity, no creature or NPC) — no zone host, network or database. The subject is created
through the ordinary character path (`ChooseClass`) and wears its class's standard gear
(`EphemeralCharacterBuild::standard`, as the Action Lab's `standard` gear). It then:

1. stands (`idle`, sampled 10, 20 and 30 ticks in);
2. runs forward under Concussive Shot's snare (`walk`): a player has no walk gait, and the zone's
   slowed movement (3.15 m/s) is what both clients play with the walk clip (below
   `RUN_CLIP_SPEED`). The snare's caster is a second player 30 m behind, removed afterwards;
3. runs forward (`run`, 6.3 m/s);
4. stops, then presses a basic strike (`Swing`) and is sampled every tick from the press through
   its contact and six ticks of recovery (`attack`);
5. settles, dodge-rolls (`Roll`) and is sampled every tick of the roll and six after (`roll`);
6. settles, jumps (`Jump`) and is sampled every other tick for a second (`jump`), through the
   flight and the landing (#1604).

Each tick the player's projection goes to the shared `UnitPresenter`, which both clients draw
with, at 60 frames a second, so its clip clocks run as in a client. The figure's
`humanoid-clips` durations and motions come from the fetched bundle
(`scripts/fetch-kits.sh`); without it the presentation fields are `null` and `missing` says
why.

One static prop stands beside the subject: `settlement.props.barrel`, whose collision the one
generator (`content/greyhaven/authoring/collision.py`) wrote from asset-tooling's descriptor into
core's committed collision file.

## Layers

Every shape names its layer, and the layers are deliberately kept apart: a reviewer compares a
candidate against them, and they are not expected to coincide.

| Layer | Meaning | Source |
| --- | --- | --- |
| `authored-proxy` | The asset's own collision proxies as asset-tooling authored them, in the asset's frame | `settlement_props::parts`, with the collision file's SHA-256 and its recorded descriptor/bundle hashes |
| `simulation` | What the zone simulates and tests | the physics body (`capsule_dimensions`), `ZoneSimulation::hitbox_debug` (the functions the hit tests use), the placed `StaticMesh` |
| `presentation` | How both clients draw it | `UnitPresenter` (clips, times, layers, aim), `placements` (sockets), the figure bundle's sockets and clips, the shared orbit camera |

## Frame and units

- Simulation lengths are game units, `unitsPerMetre` (100) to the metre; presentation lengths are
  metres. Right-handed, +Y up; yaw 0 faces +Z and turns toward +X; `yawUnitsPerTurn` is 65 536.
  Every yaw is also given in radians.
- The stage's origin is flat ground at y = 0. A body's `centreUnits` is its box centre; its feet
  are the centre less the half height.
- A prop's `authoredProxy` is in its asset frame (feet at y = 0, front toward +Z, units); its
  `simulation` mesh is placed (`placement.originUnits`, `placement.yaw`).
- Bundle socket transforms are in their joint's frame, metres, rotation `[x, y, z, w]`
  (`humanoid-sockets-v2`). The exporter checks the descriptors are metres, right-handed +Y up and
  facing +Z, that each socket rotation is a unit quaternion and that the files' bytes match the
  kit's `.sha256sums`.

## Time

- `tick` is the zone tick at 60 Hz; `seconds` is `tick / 60`.
- A sample's `simulation` is the zone's state after that tick. `presentation` is what the
  presenter draws for that tick's projection: `lower` and `upper` are each region's target clip
  and time in seconds, `layers` every blended clip with its weight and mask (`Mask` of Atlas
  6.6.45), `upperBodyAimRadians` the strike's bend about the upper body.
- A strike's `contactTick` is when the zone resolves it; while it winds up, `ticksToContact`
  counts down. The presenter fits the strike clip so its authored contact frame (the bundle
  clip's `contact.seconds`) lands on the zone's contact (#900); the test holds it within a
  frame.
- Locomotion clips loop; their phase follows the presentation clock and carries no gameplay
  meaning.

## File

| Field | Content |
| --- | --- |
| `format`, `schemaVersion` | `mmorpg-gameplay-geometry`, 2 (2 since #1539: the hurt volume is the body's capsules, not one box). The schema version changes only when a reader must. |
| `game` | `revision` (commit), `protocolId`, Greyhaven's `contentRevision`, the review stage's `stageContentRevision`, the exporter's path |
| `frame` | units, axes, yaw and tick conventions above |
| `camera` | the shared orbit camera's pivot, shoulder offset, distances and resting pitch; the clients' default 50° field of view (a player setting may change it). Each sample carries the camera's `eyeMetres` and `targetMetres` behind the facing |
| `subjects[0]` | the humanoid: `id`, `profiles`, class, sex, equipment by slot; `simulation` (movement capsule, the hurt volumes' body plan and parts, `perBoneHitboxes: true`, the weapon family's `strikeRules` per variant: contact and interval ticks, reach, half width, band, blade sweep, trace segments, clip names); `presentation` (figure, outfit preset, replaced armour sockets, loadout, its items and dressed sockets, the bundle's release, file hashes, the sockets and clips used); `samples` |
| `subjects[0].samples[]` | `id` (`<state>-<n>`), `state`, `tick`, `seconds`; `simulation`: centre, exact centre, feet, facing, velocity, speed, weapon drawn, the movement capsule at that tick and the hurt volumes (`hurtVolume`: `shape: capsules`, each volume's `part`, axis `endsUnits` and `radiusUnits`, placed by the zone from its pose and facing, #1539), and the winding `strike` (apex at the feet, facing, reach, half width, band, ticks to contact, contact tick and the placed slash: segments, radius, `segmentsPerSecond`, `contactSegment` and `sweptSegments`, [below](#strike-timing)); `presentation`: root feet and rotation, height the model is scaled to, clips, layers, aim, loadout, bow shot, items carried away from their dressed socket; `camera` |
| `subjects[1]` | the prop: `authoredProxy` parts and provenance, `simulation` triangle mesh with placement and bounds |
| `catalogue` | what a figure can wear and hold, for Production Studio's compose and try-on (#1541): `rules`, `figures`, `looks`, `items` and its own `missing` ([below](#catalogue)) |
| `missing` | each layer the game does not have or this export does not compute, and why |
| `checks` | the validations that passed, the press and contact ticks |

Identifiers are stable: a subject's `id` derives from its class, sex and gear or its asset key,
and a sample's from its state and order. Arrays keep the game's order.

## Catalogue

The `catalogue` (#1541) lists, from the game's own tables and the fetched bundles both clients
dress from (`examples/export-gameplay-geometry/catalogue.rs`):

- `figures`: each body (`Figure::body`, `humanoid.body.male` and `.female`) with every socket of its
  `humanoid-sockets` (joint, offset in the joint's frame, `accepts`, `attachFrame`), its
  `heldItemScale` (`appearance::held_item_scale`, the body's `stature.ofMale`) and the rig's shared
  clip libraries (`<body>.clips.*.glb`) with their digests;
- `looks`: each class's starter outfit on each body (`garments::items::starter_outfit`, each mesh
  fitted by the garment library): the body and every garment as an asset ID
  (`humanoid-clothing.<mesh>.<variant>`, as asset-tooling's part candidates name them), the body
  regions a garment hides, the accepted release files of each part, and the class loadout's dressed
  items (`Loadout::attachments`);
- `items`: every `humanoid-equipment` entry with its roles, frames (the `grip`) and files.

Every file is listed with the URI its glTF names it by, its bundle path, SHA-256 and length, so a
viewer draws it from verified bytes. The `rules` say how an item fits and rides a socket: it fits
when one of its roles is among the socket's `accepts`, and it is drawn at the posed joint times the
socket's offset times the held-item scale (not for headwear or hair) times the inverse of its attach
frame, as both clients attach socket items. Loadout-specific placements (the crossbow bolt's groove,
stow sockets while sheathed, the bow's draw) and the outfits' zone looks are listed under the
catalogue's own `missing`.

## Hurt volumes

Every attack tests a unit's hurt volumes (#1539, Atlas 5.2.i1539): `sim-combat`'s measured head,
torso and limb capsules of its body plan, posed from the zone's state (standing, the run's stride,
a jump, a jumping strike's touchdown, a creature's bite reaching out) and turned to its facing. A
humanoid player follows measured tracks (#1604, #1645): its dodge roll, basic standing or
running strikes, class casts and channels, jump and landing every 3 ticks of the action (the
roll, running strikes and the sword's strikes every tick: `hurt::track_step`), fitted to the body the shared presenter draws at that tick of the zone's action (a strike fitted to its
contact, through its recovery), so they move with the drawn body tick by tick, turned to the
roll's travel. Standing, walking (a snared run) and running each way from the facing, weapon
drawn or sheathed, follow measured loops: 6 to 24 keys evenly over the clip's cycle, about one
every 2 ticks of play, blended between. The zone tick phases a loop in the zone and in both
clients (`hurt::loop_phase`): the presenter pins a player's idle, gait, guard and stance loops
to it at the gait's nominal pace, so the volumes swing with the drawn legs. A creature's quick
or heavy attack follows its clip every tick from its wind-up to its contact. Hit reactions
(#1627) are measured on their own, every tick from the blow: the humanoid's through the drawn body,
and the wolf's, rat's, boar's, bear's, spider's and marsh lurker's own clips (#1672) at their
own speed, as both clients play them on the beast's whole body. A dead body has none. A basic strike covers a body when its
slash passes within its thickness of one of them; the strike's sector (reach, half width, band) is
what a jumping strike slams, and only a basic strike's broad phase. Production Studio draws them in
its combat layer and compares the posed mesh with their bounds.

Each body plan's body description (#1692, Atlas 5.2.i1692) adds its idle footprint, each creature
attack's striking-part path and how far the
zone's shapes are from the drawn body, in `sim-combat`'s `hurt::body`, checked by
`bodies_agree_with_their_shapes`. Regenerate it after the hurt tables move (about 6 minutes;
`body_description_is_current` fails until then):
`MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client --lib --locked body_description -- --ignored`
([the harmony review](reviews/geometry-harmony/README.md#body-description-and-checks-the-proposals-slice-1)).

## Strike timing

A basic strike's slash is its weapon's segment every 1/120 s (`segmentsPerSecond`) from four ticks
before its contact to two after, measured from the clip both clients play (#1315):
`contactSegment` (8) is the blade at the clip's contact frame, which the clients fit to the zone's
contact tick, the four after it the follow-through. The segments are 1/120 s of the clip as the
clients play it (#1692): its wind-up at the rate fitted to the contact tick (1.17–1.60× for the
sword, mace, staff and spear chains), the follow-through at authored speed, so every segment is the
blade drawn at that moment. The family's band is derived from those segments: their heights at
every pitch the aim allows, thickness included (`sim-combat`'s `family_band`). The zone tests each tick the segments the blade
passes then against the bodies where they stand, and a body takes the blow on the first tick the
blade meets it, once per strike; the contact tick also tests the follow-through (#1618).
While the strike winds up, `sweptSegments` counts the segments the blade has passed by the sample
(`sim-combat`'s `trace::swept_frames`): none before its approach, two a tick, through the contact
segment at the contact. Production Studio draws the passed segments solid and the rest of the cut
faint, so the hitbox follows the drawn weapon instead of standing finished from the press on, and at
the contact draws the whole cut magenta, the follow-through fainter.

## Missing capabilities

The export says so rather than inventing a shape:

- **No posed joint or socket world transforms.** The export names the clips, times, weights and
  masks the presenter plays; joint poses are those clips evaluated on the bundle's skeleton, which
  the viewer does with its own skinning.
- **No player walk gait** (see the `walk` state above).
- **The prop's drawn mesh** is the bundle model; the clients' fallback boxes are not exported.

## Checks

`cargo test -p mmorpg-presentation --example export-gameplay-geometry` exports twice and compares
the bytes, then checks the samples against the rules they come from: the capsule against
`capsule_dimensions`, the hurt volumes (the joint-chain skeleton's 18 capsules, #1718), the speeds against the run
speed and the snare, the strike's reach, band and contact against the family row and its slash
against the trace, the prop against `settlement_props::placed`, and, with the bundle fetched, the
clips the presenter plays and the strike clip's contact frame against the zone's contact.
