# Gameplay geometry harmony: audit (#1692, first slice)

Where the shapes the zone simulates disagree with the body both clients draw, measured for every
body plan across its clips. No gameplay, content or fixture changed; this is the evidence the
campaign's derivation proposal ([#1692](https://github.com/moenarch-games/mmorpg/issues/1692)) is
built on.

Game revision: `07d43931` (main, 2026-12-07) with the bundles `scripts/fetch-bundles.sh` fetched
then. **The bear and boar are being redesigned (asset-tooling #961, not yet published): their
rows below are the shipped models and will change.**

## How it was measured

`print_geometry_harmony` (`crates/mmorpg-client/src/presentation/skinned/hurt_volumes/harmony.rs`,
`#[ignore]`d) reuses the hurt-volume generator's own machinery rather than a second pose system:
its CPU skinning of the shipped models, its joint groups per volume, and its zone driver, which
runs `ZoneSimulation` on a flat stage and draws the subject with the shared `UnitPresenter` at
60 frames a second as a client does.

- **Humanoid**: a player holding each weapon family is driven through the zone (idle, run,
  snared walk, the four basic strikes; with a sword also the dodge roll, the jump and landing
  and the five hit reactions). Each tick compares the drawn, skinned figure with what the zone
  has for that tick: the hurt volumes and collision capsule from `hitbox_debug` (the functions
  the hit tests and the physics body use), and each strike's slash frames.
- **Beasts**: each model posed every tick of its idle, walk, run, quick and heavy attack (the
  wind-up clip running on into its strike clip), its own hit reactions and its death, fitted to
  its shipped template's box height as the presenter draws it, against the volumes the zone
  picks for that state (the standing pose through idle, the one run stride through locomotion,
  the bite and reaction tracks by tick) and the template's collision capsule.
- The Druid's wolf form and companion are the wolf model at their own drawn, hurt and collision
  sizes. Humanoid creatures (Redbrands, marauders, Mirefin, ogres), NPCs and skeleton minions are
  drawn by procedural models this tooling cannot skin; they take the Ranger-measured humanoid
  volumes scaled to their box height and are **not covered**. The humanoid figure is the body
  mesh the generator fits: garments and held items are separate models and not measured.

The measures, per frame:

| Check | Measure |
| --- | --- |
| Collision vs mesh | How far the mesh reaches past the capsule's radius across (within its height), above its top; the air the capsule leaves beside the body (radius less the mesh's half width); share of vertices outside it |
| Mesh outside hurt volumes | Vertices of the joints the volumes list (a tail, ear tips or a weapon are listed apart as "unlisted") outside every volume: share, 95th percentile and largest distance; per part the 95th percentile of its own vertices |
| Volume where no body is | Share of each volume outside the mesh's visual hull (front, side and top silhouettes): a lower bound of the volume that lies outside the body |
| Strike vs drawn weapon | Each tick from 4 before the contact to 2 after, the drawn weapon segment against the slash frame the zone tests that tick (frame `8 + 2·offset`), the strike's reach against the drawn tip, its band against the drawn blade's heights |
| Bite vs jaw | The blow ball (striking part's end, radius and the 30 cm slack) against the jaw's furthest reach over the attack clip, and when that reach happens against the zone's contact tick |
| Bound vs mesh | Each plan's whole-body bound (#1653) against the furthest any living frame's mesh reaches |

The baseline to read the rest against: the generator fits each capsule as thick as three in four
of its vertices lie from its axis, so a standing humanoid has about 37 % of its vertices just
outside its volumes, 6 cm at the 95th percentile and 15 cm at most (fingers and the nose).

## Worst mismatches by body plan

Centimetres, and in brackets the share of the body's height. Living clips only (a dead body has no
volumes); the clip and frame are where the worst value was. Full per-clip tables:
[report.md](report.md).

| Body (height) | Mesh past capsule radius | Capsule air beside body | Mesh outside volumes p95 / max | Worst part p95 | Volume outside silhouette | Notes |
| --- | --- | --- | --- | --- | --- | --- |
| Humanoid (180) | 87 (48 %) roll +9; 61 (34 %) running strike; 80 (44 %) spear finisher; 11 (6 %) idle | none (shoulders 6 past) | 41 (23 %) / 51 (28 %) after landing, +81…+87 | Head 47 (26 %) after landing | right forearm 100 % late in a sword strike's recovery | capsule held at 120 cm while the drawn body stands up to 63 cm above it (roll +0…+6, +24…+33) |
| Wolf (90) | 73 (81 %) knockback; 57 (63 %) run; 51 (57 %) idle | 22 (24 %) each side | 27 (30 %) / 46 (51 %) walk | Leg 45 (50 %) walk | leg 87 % run | tail up to 70 cm outside every volume (unlisted by design) |
| Rat (30) | 38 (127 %) quick bite | 5 (17 %) | 16 (53 %) / 19 (63 %) run | Leg 18 (60 %) run | leg 80 % run | tail up to 46 cm outside |
| Boar (90) ⚠ #961 | 47 (52 %) heavy bite | 24 (27 %) | 21 (23 %) / 26 (29 %) run | Leg 25 (28 %) run; Head 18 (20 %) at heavy contact | leg 69 % run | |
| Bear (130) ⚠ #961 | 81 (62 %) knockback; 66 (51 %) above the capsule rearing (heavy) | 12 (9 %) | 56 (43 %) / 62 (48 %) walk | Leg 62 (48 %) walk | leg 68 % run | |
| Spider (46) | 96 (209 %) heavy bite | legs 23 (50 %) wider than the capsule | 9 (20 %) / 15 (33 %) | Leg 14 (30 %) run | legs 91–96 % | its blow strikes from a front leg, not the fangs (below) |
| Lurker (30) | 77 (257 %) quick bite | body 23 (77 %) wider than the capsule | 21 (70 %) / 32 (107 %) run | Tail 29, Leg 23 | legs 100 % walk, run | |
| Druid wolf form (drawn 80) | 71 (89 %) knockback; 51 idle | the player's capsule: 180 cm tall, 100 cm above the wolf | 23 (29 %) / 41 (51 %) walk | Leg 41 walk | head 60–87 % | volumes scaled to 90 cm on an 80 cm drawn wolf (+12.5 %) |
| Companion wolf (80) | 76 (95 %) knockback | 9 | 24 (30 %) / 34 (43 %) run | Leg 40 walk | leg 87 % run | |

The other beasts (lynx, adder, bat, crayfish, stag, badger, ram, toad) are in [report.md](report.md);
their pattern is the same: locomotion is the worst (stag walk leg p95 46 cm, bat wings 39 cm,
ram run leg 34 cm), and long or low bodies overhang their round capsule (adder 98 cm, stag 145 cm
dying).

### What the numbers say

1. **Beast locomotion has one pose.** The zone holds a beast's single "passing stride" through its
   whole walk and run cycle, so the legs the clients draw are up to 62 cm (bear walk) away from
   the volumes; a player's loops are measured over their cycle (#1645), the beasts' are not.
2. **Humanoid tracks end before the drawn action does.** After a dodge roll (+36…+60) and after a
   landing (+81 on), the zone is back on the idle loop while the clients still draw the recovery:
   head 47 cm, legs 35 cm off. Late in a strike's recovery, once its measured keys have run out,
   the zone falls back to the standing pose (`hurt_pose`'s rest) while the drawn weapon stance
   holds the forearm elsewhere. A running strike's first two
   ticks put the volumes on the strike's first key while the drawn body is still mid-stride
   (p95 21 cm).
3. **Quadrupeds collide as a round post.** One upright capsule as wide as the box: a wolf's
   muzzle and tail stand 51–73 cm past it while 22 cm of air is left either side; a lurker or
   spider is wider than its capsule. The Druid in wolf form keeps the 1.8 m player capsule.
4. **One body, three heights.** The Druid's wolf form is drawn 80 cm tall (the companion's
   height), hurt at 90 cm (`WOLF_FORM_HEIGHT_UNITS`) and collides at 180 cm.
5. **Straight capsules on bent limbs.** A single capsule per two-joint leg (spider, lurker, the
   beasts' legs) is fitted along a bent limb, so 70–100 % of its volume is outside the drawn leg.
6. **The bound is a bound of the volumes, not the body.** Every placed volume is inside its plan's
   bound (#1653), but the mesh reaches past it by up to 9 cm (stag), 7 cm (humanoid roll, ram), as
   the volumes sit inside the skin.

<img src="wolf-run-t8.svg" width="640" alt="Wolf at the eighth tick of its run: the zone's single stride pose against the drawn legs, and the round capsule against the long body">

*Wolf, run, tick 8: grey the drawn body's silhouette, coloured the zone's hurt volumes (head red,
torso amber, legs green), dashed blue the collision capsule. The zone holds one stride; the drawn
legs are elsewhere.*

<img src="humanoid-sword-jump-t81.svg" width="640" alt="Humanoid 81 ticks after a jump: the zone's standing volumes against the drawn landing crouch">

*Humanoid, about 1.35 s (82 ticks) after the jump: the landing track has ended and the zone's
volumes stand while the body is still drawn in the landing crouch.*

<img src="humanoid-sword-roll-t9.svg" width="640" alt="Humanoid nine ticks into a dodge roll: the tumbling body reaches far past its lowered capsule">

*Humanoid, roll +9: the volumes follow the drawn tumble; the capsule, lowered to 120 cm, stays on
the feet while the body dives 87 cm past it.*

<img src="druid-wolf-form-idle-t0.svg" width="640" alt="Druid wolf form standing: an 80 cm wolf inside a 180 cm player capsule, its volumes scaled to 90 cm">

*Druid wolf form: the wolf drawn at 80 cm, its volumes at 90 cm, inside the player's 180 cm capsule.*

<img src="spider-idle-t0.svg" width="640" alt="Cave spider standing: thick straight leg capsules around thin bent legs">

*Cave spider: one straight capsule per bent leg.*

[Bear idle](bear-idle-t0.svg) and [humanoid after a roll](humanoid-sword-roll-t45.svg) are also
included.

## Strikes: drawn weapon against the zone's slash

| Family | Variant | Clip | Clip rate | Gap at contact | Worst gap, −4…+2 ticks | Reach vs drawn tip + 30 | Band vs drawn blade |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Sword | First | `Sword_Regular_A` | 1.60 | 2 | **82** (−4) | 155 vs 125+30 | [−100, 200] vs [63, 222] |
| Sword | Second | `Sword_Regular_B` | 1.33 | 3 | **39** (−3) | 158 vs 129+30 | [−100, 200] vs [123, 190] |
| Sword | Finisher | `Sword_Regular_C` | 1.57 | 2 | **101** (−4) | 173 vs 140+30 | [−100, 200] vs [47, 246] |
| Mace | Second | `Mace_Swing_B` | 1.33 | 2 | **39** (−4) | 130 vs 100+30 | [−100, 200] vs [111, 181] |
| Mace | Finisher | `Mace_Swing_C` | 1.29 | 2 | **38** (−3) | 138 vs 107+30 | [−100, 200] vs [62, 230] |
| Staff | Second | `Staff_Strike_B` | 1.33 | 2 | **33** (−3) | 109 vs 69+30 | [−100, 200] vs [25, 222] |
| Staff | Finisher | `Staff_Strike_C` | 1.17 | 3 | **32** (−3) | 184 vs 156+30 | [−100, 200] vs [34, 235] |
| Spear | Finisher | `Spear_Thrust_B` | 1.27 | 4 | 16 (−4) | 242 vs 214+30 | [−60, 200] vs [70, 156] |
| every strike at rate 1.00 (running strikes, two-handed) | | | 1.00 | 2–3 | ≤ 4 | tip + 30 | |

All 32 strikes are in [report.md](report.md). At the contact frame the drawn weapon is within
2–4 cm of the zone's slash everywhere: the presenter's fit of the clip's contact to the zone's
contact tick (#900) works. Away from the contact it does not for clips played faster or slower
than authored: the slash's frames are taken every 1/120 s of **clip** time, while the clients play
those clips at the fitted rate (1.17–1.60×), so the frames the zone tests 3–4 ticks before contact
lie up to a metre from the blade drawn then. Since a body takes the blow on the first tick the
blade meets it (#1618), these strikes can land on a body the drawn blade has not reached yet, or
miss one it has. The reach is the drawn tip plus 30 cm within 1 cm everywhere. The height band is a
separate hand-tuned number: its top (200 cm) is below the drawn overhead blades (up to 246 cm) and
its bottom far below anything drawn; it only broad-phases a basic strike, so it is harmless today,
but it is a second source. Unarmed's running strike strikes with the shoulder (`upperarm_r`), a
joint ball with no weapon segment.

## Bites: blow ball against the jaw

| Beast | Attack | Striking part | Ball front | Jaw furthest (tick vs contact) | Ball − jaw |
| --- | --- | --- | --- | --- | --- |
| Wolf | quick / heavy | Head | 124 / 130 | 102 (0) / 108 (−2) | +22 / +22 |
| Rat | quick / heavy | Head | 82 / 69 | 53 (0) / 46 (**+30**) | +29 / +23 |
| Boar ⚠ | quick / heavy | Head | 105 / 118 | 79 (+7) / 92 (−1) | +25 / +26 |
| Bear ⚠ | quick / heavy | **Leg** / Head | 141 / 151 | 103 (**+13**) / 123 (+3) | +38 / +28 |
| Spider | quick / heavy | **Leg** | 120 / 140 | fangs 30 (0) / 49 (+1) | **+90 / +91** |
| Lurker | quick / heavy | Head | 119 / 83 | 92 (0) / 76 (**−10**) | +27 / +7 |
| Bat | both | **Wing** | 64 | 24 (**−24**) | +40 |
| Badger | heavy | Head | 84 | 64 (**−50**) | +20 |
| Crayfish | heavy | Arm (claw) | 105 | 75 (**−18**) | +30 |

Centimetres ahead of the body's centre at the template's size; all beasts in [report.md](report.md).
The ball reaching 20–40 cm past the jaw is the designed 30 cm slack plus the part's radius. The
outliers: the striking part is "the volume reaching furthest ahead at contact", so the spider bites
from a front leg 81–102 cm out while its fangs are at 30–49 cm, the bear's quick attack from a paw
and the bat's from a wing; and several clips reach furthest well before or after the zone's contact
tick (bat 24 ticks early, badger's heavy 50 early, rat's heavy 30 late).

## Bounds

| Plan | Bound reach | Mesh reach (where) | Bound − mesh | Capsule radius |
| --- | --- | --- | --- | --- |
| Humanoid | 110 | 117 (roll +10) | −7 | 30 |
| Wolf | 109 | 113 (knockback) | −5 | 40 |
| Boar ⚠ | 89 | 92 (heavy bite) | −3 | 45 |
| Bear ⚠ | 129 | 131 (knockback) | −2 | 50 |
| Spider | 122 | 119 (heavy bite) | +2 | 23 |
| Lurker | 89 | 92 (quick bite) | −3 | 15 |
| Stag | 177 | 185 (quick bite) | −9 | 45 |

The bound encloses every volume by construction (debug builds assert it); it is not meant to
enclose the drawn body, and the table shows by how much the drawn body exceeds it.

## Reproduce

```sh
scripts/fetch-bundles.sh
MMORPG_HARMONY_OUT=artifacts/geometry-harmony \
  cargo test -p mmorpg-client --lib --locked print_geometry_harmony -- --ignored --nocapture
# the export the review stage reads, for the humanoid's capsule, posture trims and strike rules
cargo run -p mmorpg-presentation --example export-gameplay-geometry --locked -- --out artifacts/gameplay-geometry --check
```

The audit prints the tables of [report.md](report.md) (about 4 minutes on a test build) and, with
`MMORPG_HARMONY_OUT`, writes the side and front views as SVG. Two runs give identical tables. The
export agreed with the audit on what it covers (capsule radius 30, a roll's capsule trimmed to
120 cm, the dagger's reaches 136/115/130/132); it has no posed mesh (`missing`: "posed joint and
socket world transforms"), which is why the mesh comparison lives beside the hurt-volume
generator.

## Body description and checks (the proposal's slice 1)

The audit now also generates each body plan's **body description** (Atlas 5.2.i1692) into
`sim-combat`'s `hurt::body`, beside the pose and track tables it adds to:

- `crates/sim-combat/src/hurt/body/description.rs`: the idle footprint, each creature attack's
  striking-part path per tick, each basic strike's drawn blade per played tick, and the manifest's
  values (striking parts, collision shape kind, one height per body).
- `crates/sim-combat/src/hurt/body/agreement.rs`: per body and clip, how far the zone's shapes are
  from the drawn body (the numbers of [report.md](report.md), with the frame each is worst at),
  and the fingerprint of the inputs it was measured from.
- The authored manifest: `crates/mmorpg-client/src/presentation/skinned/hurt_volumes/manifest.rs`.

`bodies_agree_with_their_shapes` (`crates/sim-combat/src/hurt/body/checks.rs`) holds them to the
approved thresholds; each failure names its body, clip, check and frame. Today's failures are
listed there in `KNOWN`, which only shrinks: a fixed one fails the test until it leaves the list.
`body_description_is_current` fails when the models, the zone's hurt or trace tables, the
manifest or the templates' heights or collision boxes move without the description being measured again:

```sh
scripts/fetch-bundles.sh
MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client --lib --locked body_description -- --ignored
cargo test -p sim-combat --locked bodies_agree_with_their_shapes
```

## Strike slash at the played rate (slice 2)

The slash and blade sweep are now measured through the presenter's own fit (`Fit`, #900): each
1/120 s of a slash is the clip time the clients draw then, the wind-up at its fitted rate and the
follow-through at authored speed (`blade_sweeps.rs`). Every basic strike's drawn weapon is now
within 6 cm of the frame the zone tests on every tick from −4 to +2 (worst: the dagger finisher,
6 cm at −4), where the fitted-rate chains were 16–101 cm; the nine strike exceptions left `KNOWN`.
Reaches move by at most 1 cm (tip + 30 as before). The height band is no longer tuned by hand: it
is the family's slashes at every pitch the aim allows, thickness included (`family_band`,
checked by `every_family_band_is_its_slashes_at_every_aim`):

| Family | Band before | Band now |
| --- | --- | --- |
| Unarmed | [−80, 180] | [−13, 194] |
| Sword | [−100, 200] | [−59, 265] |
| Mace | [−100, 200] | [−38, 250] |
| Dagger | [−60, 180] | [−21, 216] |
| Staff | [−100, 200] | [−85, 276] |
| Spear | [−60, 200] | [−101, 252] |
| Bow | [−100, 200] | [−42, 257] |
| Two-handed | [−100, 200] | [−113, 306] |

The band only broad-phases a jumping strike's slam and a running strike's lunge stop; basic
strikes hit by their slash.

First contact against a standing humanoid straight ahead, in ticks after the press (60 per
second), before → after; unchanged strikes are left out:

| Strike | 0.6 m | 1.0 m | 1.4 m | 1.8 m |
| --- | --- | --- | --- | --- |
| Sword first | 12 → 13 | 13 → 14 | 13 → 14 | – |
| Sword second | 11 | 13 → 14 | 14 | – |
| Sword finisher | 20 → 21 | 21 → 22 | 22 | – |
| Mace second | 17 | 17 → 18 | – | – |
| Mace finisher | 25 → 26 | 26 → 27 | – | – |
| Dagger finisher | 7 | 8 → 9 | – | – |
| Staff second | 17 | 19 → 20 | – | – |
| Staff finisher | 20 | 21 → 22 | 22 | miss → 23 |
| Spear finisher | 18 | 18 | 18 | 19 → 20 |
| Bow finisher | 22 | 23 → 22 | – | – |

The fitted chains no longer land up to two ticks before the drawn blade arrives. Contact ticks are
unchanged, so every strike still lands by its contact tick.

<img src="warden-sword-first-approach.jpg" width="960" alt="A Warden's first sword strike (played at 1.60×) at ticks 134, 135 and 136 from the side, front three-quarter and game cameras: the slash's passed segments follow the drawn blade overhead, and the blow lands as the blade reaches the cleric's head">

*The Warden's sword chain, first strike (`Sword_Regular_A` at 1.60×), three ticks of its approach
in the congruence video (`MMORPG_COMBAT_VIDEOS=DIR MMORPG_COMBAT_ONLY=warden-sword-chain cargo
test -p mmorpg-client --lib combat_congruence_videos -- --ignored`): yellow the slash frames the
zone has tested, red its contact frame, green plate the tick the zone deals damage. The tested
frames follow the drawn blade down, and the blow lands as it reaches the cleric; the hitstop then
holds the blade there.*

## Humanoid track tails (slice 3)

The zone's humanoid tracks used to end with the zone's action, while both clients kept drawing
the body finishing it: the landing clip playing on after its 0.3 s recovery (head 47 cm off), a
roll's clip blending out as the drawn heading eases back from the roll's travel to the facing
(30–35 cm), a strike's clip blending into the weapon's stance after its keys ran out, and a
running strike's first two ticks blending out of the stride (21–30 cm). The generator now
measures each through the presenter's own blend:

- **Roll and landing tails.** After a roll that ran its full length, and after a plain landing's
  recovery, the zone keeps following the action's track (`TrackTail`, canonical) while the body
  stands still and begins nothing else; a step, an action, a blow's reaction or death ends it
  for good. The roll's tail turns its frame from the roll's travel back to the facing by the
  share the drawn heading still holds each tick (`ROLL_TURN`, measured); the roll track is 97
  keys (36 rolling, 61 tail), the landing's 29 (18 recovery, about 69 tail).
- **Strike recovery.** Each basic strike is measured for as long as the zone holds its track,
  through the clip's blend into the stance. (Handing a blended-out strike to the idle loop
  measured worse: the drawn stance is not the idle loop.)
- **Per-tick keys.** The roll and the running strikes keep a key every tick, as the hit reactions
  do, since their tumble and stride blend change faster than a blend of keys 3 ticks apart.

Agreement, worst over the clip (cm, p95 / max / volume outside the silhouette %):

| Body | Clip | Before | After |
| --- | --- | --- | --- |
| Humanoid, sword | jump and landing | 41 / 51 / 100 (+82, idle loop) | 7 / 18 / 19 |
| Humanoid, sword | roll | 30 / 48 / 100 (+48, idle loop) | 6 / 16 / 17 |
| Humanoid, unarmed | running strike | 21 / 30 / 100 (+1…+2) | 6 / 16 / 17 |
| Humanoid, sword | running strike | 14 / 30 / 50 (+1…+2) | 6 / 16 / 17 |
| Humanoid, unarmed | second strike | 13 / 18 / 96 (+53) | 9 / 16 / 16 |

The known exceptions went from 369 to 333: the roll, the jump and landing and every running
strike pass, and so do several first and second strikes' recoveries. This moves gameplay on
purpose: during a tail an attack has to reach the crouched or turning body that is drawn, not
a standing one. Protocol and scenario outputs: the canonical snapshot closes with the tails
(`docs/PROTOCOL.md`, previous layout `7d0044` with its fixture); no bot scenario output moved.

<img src="warden-landing-tail.jpg" width="960" alt="A Warden 26 ticks after touching down from a plain jump, past its landing recovery, from the side, front three-quarter and game cameras: the cyan hurt volumes crouch with the drawn landing pose instead of standing">

*A plain landing 26 ticks after touchdown, eight ticks past its recovery, in the congruence video
(`MMORPG_COMBAT_VIDEOS=DIR MMORPG_COMBAT_ONLY=landing-tail cargo test -p mmorpg-client --lib
combat_congruence_videos -- --ignored`; `roll-recovery` is the standing roll left to settle).
The cyan volumes crouch with the drawn body where the zone used to stand them up.*

## Beast locomotion loops and two-joint legs (slice 4)

A beast creature walking or running no longer holds one stride. Like a player's loops (#1645),
each beast plan's walk and run is measured evenly over its clip's cycle
(`hurt::gait_track`, generated with the other tracks), and the zone keys it by the beast's
**gait clock**: the zone tick offset by a spread of its id (`hurt::gait_clock`), so a pack does
not stride in lockstep. Both clients phase the drawn gait by the same clock
(`Cues::tick`, `GaitPace::Creature`) at a nominal pace, the creatures' 5.7 m/s chase when it runs
and their 2.4 m/s walk otherwise, so the rate never changes with the projected speed's rounding
(a beast at evade speed or slowing near its target slides its feet a little instead). The gait
is the one the clients pick: faster than 3.2 m/s and not backing away it runs, else it walks
(`Gait::of`). A beast with its own attack winding up, or a hit reaction running, keeps those
tracks. No canonical or projected state changed: the clock is the tick and the id.

Each two-joint leg is now two volumes, its upper leg and its lower leg, split at the sharper of
its bends (the manifest's `groups`): the quadrupeds at the knee and hock, the wolf and stag
there too with their IK paws still unlisted, the lynx's hind legs and the rat's and toad's feet
at the paw, the spider's eight legs at the knee (19 volumes, so a body holds up to 20). The
crayfish, bat and adder keep theirs. Bites still strike from the whole-leg fit (`whole_legs`),
so every blow point is unchanged until slice 5 declares the striking part; a creature's attack
track is now keyed every tick, as a reaction's is, since a blend over three ticks trailed the
thinner shins.

Walk and run against the drawn body, centimetres (mesh outside every volume p95 / max, and the
volume most outside the silhouette in percent), before → after:

| Beast (height) | Walk p95 | Walk max | Run p95 | Run max | Run, volume outside |
| --- | --- | --- | --- | --- | --- |
| Wolf (90) | 27 → 6 | 46 → 9 | 27 → 6 | 38 → 10 | 87 → 34 % |
| Rat (30) | 14 → 2 | 15 → 6 | 16 → 2 | 19 → 7 | 80 → 84 % |
| Boar (90) ⚠ #961 | 16 → 3 | 28 → 10 | 21 → 3 | 26 → 10 | 69 → 18 % |
| Bear (130) ⚠ #961 | 56 → 7 | 62 → 11 | 52 → 7 | 59 → 11 | 68 → 21 % |
| Spider (46) | 7 → 4 | 12 → 13 | 9 → 4 | 14 → 13 | 91 → 79 % (fangs) |
| Lurker (30) | 17 → 3 | 25 → 5 | 21 → 3 | 32 → 6 | 100 → 52 % |
| Lynx (80) | 19 → 3 | 33 → 9 | 24 → 4 | 35 → 8 | 70 → 51 % |
| Stag (200) | 29 → 15 | 48 → 23 | 24 → 16 | 44 → 24 | 83 → 98 % (head) |
| Ram (100) | 11 → 9 | 33 → 19 | 18 → 9 | 35 → 19 | 69 → 29 % |
| Toad (36) | 13 → 5 | 20 → 11 | 13 → 6 | 25 → 14 | 100 → 64 % |
| Bat (38), flying | | | 27 → 9 | 46 → 24 | 98 → 93 % (wings) |

46 known exceptions pass now and left `KNOWN` (333 → 291). Four were added: the wolf's and the
companion's knockback and shove, where the hip of the body lying on its side stands 11 cm
(10 cm) outside its volumes against a 10.8 cm (9.6 cm) limit, between the torso and the upper
hind leg. What remains for locomotion is mostly the stag's nodding head and the thin parts whose
round capsule cannot fill them (the rat's flat feet, the spider's fangs, the bat's wings).

Gameplay moves on purpose: a moving beast is hit where its legs are drawn, and a body is
reached through its thinner legs only where they stand (`coop_root_pierce` now lines its two
wolves up to 10 cm, as its arrow passes the rooted wolf low between its legs). The bot scenarios'
outputs did not move.

<img src="wolf-run-loop.jpg" width="960" alt="A Greyhaven wolf running in at a Ranger at ticks 230, 242 and 254 from the side, front three-quarter and from behind: the magenta hurt volumes follow the drawn legs through the stride, each leg two capsules">

*A Greyhaven wolf the Ranger pulled with Aimed Shot, running in, every 12 ticks (`MMORPG_COMBAT_VIDEOS=DIR
MMORPG_COMBAT_ONLY=wolf-chase cargo test -p mmorpg-client --lib combat_congruence_videos --
--ignored`): magenta the zone's volumes at the drawn body's place, white the blow ball. The legs'
two capsules each follow the drawn stride.*

## The humanoid as a joint-chain skeleton (#1718, slice 1)

Owner direction (2026-12-08, Atlas 5.2.i1718): a body is a pictogram stick figure, each limb
segment a capsule between two joints, so the thigh's and the shin's capsules share one end,
exactly the knee. Hidden first: the drawn art is unchanged. The humanoid's ten capsules fitted
part by part are now 18 segments between rig joints (`hurt_volumes/manifest.rs`, `HUMANOID`):

| Segments | Joints |
| --- | --- |
| Trunk (2) | pelvis → chest (`spine_03`) → neck (`neck_01`) |
| Neck and head (2) | neck → the head's ball (the middle of the head bone's vertices), and the ball |
| Each arm (4) | neck → shoulder (the collarbone) → elbow → wrist → the middle finger's last knuckle |
| Each leg (3) | hip → knee → ankle → toe tip |

The hips sit inside the pelvis's end (its radius reaches them), so the legs take no pelvis bar
and a body stays under its 20 volumes. Each segment keeps the radius it has standing, as thick
as three in four of its bones' vertices lie from it (the fitted capsules' rule): standing, the
trunk 14 and 13 cm, the head's ball 12.6 cm, the neck 8.6 cm, the collarbones 12 cm, the upper
arms 10 cm (left, whose bone carries more of the shoulder) and 6 cm, forearms 6 cm, hands 5 cm, thighs 11 and 10 cm, shins
9 cm, feet 6 cm. The generator poses the rig's joints for every pose, track and loop key
through the same presenter as before; each joint is rounded once, so the segments meeting at it
share that end exactly. `bodies_agree_with_their_shapes` now also checks every humanoid list
the zone may place (poses, strike, roll, jump, landing, cast and reaction tracks, loops): the
segments at a joint share that end, and each segment keeps its standing radius, naming the
track and key of a failure. Those checks have no known exceptions.

Standing, the thigh used to end 66 cm up and the shin 40 cm up, and their rounded ends left the
knee 50 to 55 cm up uncovered; both now end at the knee, 54 cm up. Litres of the standing body,
gained / lost against the fitted capsules (1 cm grid):

| Height | Gained | Lost | Kept |
| --- | --- | --- | --- |
| Feet, 0–15 cm | 5.6 | 1.1 | 3.8 |
| Shins, 15–45 | 1.2 | 4.5 | 13.7 |
| Knees, 45–62 | 8.2 | 0.2 | 3.8 |
| Thighs, 62–92 | 5.0 | 2.4 | 22.3 |
| Pelvis, 92–115 | 8.2 | 2.8 | 13.3 |
| Chest and arms, 115–145 | 12.6 | 5.2 | 22.0 |
| Neck and head, 145+ | 11.1 | 1.2 | 8.2 |

The body is 139 litres where it was 104: the knee and the feet are covered, the collarbones
join the shoulders to the trunk, and the head's ball (its hood included) is rounder. A blow now
lands on a knee, an ankle or a foot where it used to pass between the capsules. An aimed shot
aims at the first trunk segment's middle, 109 cm up where it was 125 cm. Against the drawn
body: 7 known exceptions pass now (the unarmed first strike's p95, the spear's first and second strikes' p95 and max, the mace's
second's p95 and the sword finisher's max), and 6 were added, all strike frames where the zone's
key three ticks away puts the thin forearm and hand (5 cm) beside the drawn arm (mace, staff
and spear first strikes, the spear's second, the two-handed first): 322 → 321 (main after #1720). No bot scenario
output moved, nor any `mmorpg-core` combat or zone test besides the volume count.

<img src="warden-skeleton-standing.jpg" width="960" alt="A Warden standing, from the side, front three-quarter and game cameras: the cyan hurt volumes are a stick figure of capsules running joint to joint, the thigh and shin meeting at the knee">

*A Warden standing (`MMORPG_COMBAT_VIDEOS=DIR MMORPG_COMBAT_ONLY=warden-sword-idle cargo test
-p mmorpg-client --lib combat_congruence_videos -- --ignored`): cyan the zone's volumes, the
joint-chain skeleton, at the drawn body's place.*

The monsters kit's upright bodies (#1704: the Mirefin, the ogre and the raised skeleton) have a
rig of their own and keep their fitted capsules in this slice.

## One size per body (slice 6)

**Beasts collide at their width** (owner decision (a), Atlas 5.2.i1692). A beast template now
gives only its one height (`height_cm` in `content/greyhaven/creatures/*.json`); its box is that
height and as wide as its body description's idle footprint at that height
(`hurt::body::collision_half_width`, half the idle width), so its muzzle and tail overhang the
capsule by half its length less its width, which `bodies_agree_with_their_shapes` checks per body
(`collision.overhang`, named with the overhang and the accepted amount). The loader refuses an
authored width for a body whose width is derived, and a height for one that has none.

| Template (height) | Capsule radius before → after | Overhang fore and aft (accepted) |
| --- | --- | --- |
| Timber Wolf (90) | 40 → 18 | 71 |
| Grain Rat (30) | 15 (box 25) → 10 | 35 |
| Young Boar (90) ⚠ #961 | 45 → 21 | 50 |
| Ironback (120) ⚠ #961 | 60 → 28 | |
| Brown Bear (130) ⚠ #961 | 50 → 38 | 60 |
| Old Scarback (156) ⚠ #961 | 60 → 45 | |
| Forest Lynx (80) | 30 → 15 | 28 |
| Highland Ram (100) | 49 → 33 | 32 |
| Southwood Stag (200) | 45 → 45 | 40 |
| Druid companion wolf (80) | 25 → 16 | 64 |

Centimetres; the overhang is the first template of each plan's idle body, as the agreement
measures it. Every capsule is its body's height, as before.

**The Druid's wolf form is one size.** It was drawn 80 cm tall (the companion's height), struck
at 90 cm and collided as the 180 cm player. It is now drawn, struck and collides at the Timber
Wolf's 90 cm and the wolf's width (`WOLF_FORM_HALF_EXTENTS_UNITS`, [18, 45, 18]). Its box stays
the player's, so its feet, projections and every rule read the same body; its capsule is trimmed
inside it (`WOLF_FORM_TRIM`: 90 off the top and 12 all round), a new `side` of the physics
`Trim` of #1605 that narrows the capsule as tall as before. Shifting shrinks the capsule at once;
shifting back grows its top only into room a cast finds clear, as a roll's does, then its width
only where the wider capsule overlaps no other body, players and creatures included (a Druid
that returns to caster form in a gap narrower than 60 cm, or pressed against another body, stays
narrow until it is clear), raised the little a slope needs
(`sim_movement::posture::settle_to`). The companion is drawn, struck and collides at its own
80 cm and the wolf's width there.

**Wider than tall: a ball as wide as the body** (owner decision 2026-12-08 on #1692). Six bodies
are wider than they are tall, so a radius from their width would pass half their height. They
take the same derived radius, and their capsule is a ball as wide as the body, standing on the
box's feet and taller than the body (`physics::capsule_dimensions` no longer clamps the radius to
half the height; `capsule_lift` raises the ball so its bottom is the box's). Their box, feet,
drawn and struck height stay the body's. The checks accept the ball's height for exactly these
bodies (`BALLS` in `checks.rs`; any other body whose capsule rises above it fails
`collision.ball`).

| Template (height) | Before: box half extents, capsule | After: box half extents, ball radius (top) | Half length |
| --- | --- | --- | --- |
| Cave Spider (46) | [40, 23, 40], 23 sphere | [46, 23, 46], 46 (92) | 71 |
| Marsh Lurker (30) | [38, 15, 38], 15 sphere | [38, 15, 38], 38 (76) | 76 |
| Marsh Adder (20) | [22, 10, 22], 10 sphere | [21, 10, 21], 21 (42) | 22 |
| River Crayfish (32) | [50, 16, 50], 16 sphere | [34, 16, 34], 34 (68) | 69 |
| Bog Toad (36) | [34, 18, 34], 18 sphere | [28, 18, 28], 28 (56) | 42 |
| Millbrook Badger (36) | [34, 18, 34], 18 sphere | [19, 18, 19], 19 (38) | 51 |

**The cave bat collides at its body's width, its wings overhanging** (owner decision 2026-12-08
on #1692, after a ball as wide as its 99 cm wingspan kept its dive from biting: 8 dives, 0 hits).
The generator measures every body's idle width and length without the joints of its wing
volumes, so the bat's footprint is its body: 510‰ of its 38 cm, a 10 cm radius (it collided as
a 19 cm sphere before), a capsule as tall as the bat. Its wings overhang that capsule by about
40 cm each side, like a wolf's muzzle, accepted; the measured overhang across is in the audit's
report (`capsule.across`). It dives, bites and recovers as before (`cave_bat`), and its
`collision.overhang` exception left `KNOWN`.

Exceptions: 321 → 285 (main's count includes the #1704 monsters' and #1718's). Every collision
exception of the wolf, rat, boar, bear, lynx, ram, bat, wolf form, companion, spider, lurker,
adder, crayfish and toad left `KNOWN` (the badger already passed), and so did the wolf form's
height and its hurt exceptions, which came from drawing an 80 cm wolf over its 90 cm volumes.
Hits still land on the volumes; collision only moves bodies, and the tests where it moved an
outcome say why:

- `vale-wolf-hunt`: a pack crowds the player less; the hunter steps in to its second wolf from
  27 cm further along and falls there (`corpse-loot-resume`: a swing faces a wolf 0.26° apart).
- `weapon_family_group`: the narrow wolves stand in line along a spear's thrust as often as two
  stand in a sword's sweep, so the spear's multi-hits no longer trail the sword's.
- `coop_root_pierce`: the wolves line up 21 m out, where an arrow arced through the near wolf
  falls under the rooted one's belly; the Ranger now selects the far wolf, so the arc meets it.
- `vale_basin`'s cave walk: the three cave spiders' balls fill the cavern mouth's passage when
  they close on a walker, so the walk, which tests the way in, finds them dead.
- The Greyfang bats stand 80 cm apart: their wingless 10 cm capsules leave them clear.

## Bites from their declared part (slice 5)

A beast's blow point is now the end of its **declared striking part** (the manifest's jaw, claw,
paw or horns) reaching furthest ahead at its contact frame, not whichever volume reached
furthest. The manifest gains two declarations: the bear's quick attack is a swipe (its jaw
sweeps across while the paw leads) and the badger's flurry opens with its claw, both `Paw`;
their heavy attacks bite. A paw strikes from the end of the whole leg.

| Beast (height) | Attack | Strikes from, before → after | Blow front, before → after (cm) | Begins its blow at, before → after (cm) |
| --- | --- | --- | --- | --- |
| Cave Spider (46) | quick | front leg → fangs | 90 → 31 | 114 → 76 |
| Cave Spider (46) | heavy | front leg → fangs | 110 → 50 | |
| Cave Bat (38) | dive | wing → jaw | 34 → 22 | 58 → 47 |
| Millbrook Badger (36) | claw | head → paw | 63 → 48 | 88 → 73 |

The blow front is the part's end plus its radius ahead of the body's centre (the blow ball adds
`BLOW_SLACK_UNITS`); "begins its blow at" is the centre distance to a player. Every other blow
point is unchanged, and so is every contact tick: no timing moved.

**A creature begins its blow no nearer than where the bodies meet** (`ai::creature_reach`): its
blow's reach, or its own capsule's radius if that is larger, plus the target's half width. The
spider's fangs sit inside the 46 cm ball its legs span (slice 6), so it now steps in to its ball
and bites from there; for every other beast the blow reaches further than its body.

**The peak check reads a reach that holds level** (`bite.peak`): some tick within 3 of the
contact must reach within 2 cm of the clip's furthest. Plateaus pass (the wolf's quick bite is
0.3 cm short at contact, its furthest 14 ticks later), and so does the bat: its dive carries the
whole body 2.4 m while the jaw moves 1.6 cm in the body's frame. Three heavy attacks stay known
exceptions because their furthest reach ahead is not their blow, so their authored contacts
stay: the rat rears and strikes down (it reaches furthest back in its rest pose), the lurker
sweeps its head aside (furthest at its start), and the badger's flurry lunges with its claw
before it bites (furthest at the claw, 50 ticks before the bite).

Exceptions: 285 → 274 (the spider's and bat's blow points, the bear's quick one, and the wolf, boar,
bear and bat peaks). No scenario output moved; protocol and canonical layout are unchanged.
Videos: `MMORPG_COMBAT_ONLY=-bite cargo test -p mmorpg-client --lib combat_congruence_videos --
--ignored` records a cave spider and a cave bat biting a Warden who stands guard.
## Two-handed grips on the skeleton (#1718, slice 2a)

A great weapon (maul, great hammer, great axe, greatsword) or a spear held in the right hand is
now held by the left at the item's own `grip.offhand` frame (asset-tooling's `humanoid-item`
descriptor), where the clips alone left the off hand up to 32 cm off the haft (84 to 110 cm
through a draw or sheathe). `mmorpg-presentation`'s `units::grip` fits the left arm after the
clip mix by two-bone IK, in both clients: the native posing (so the drawn arm, the zone's hurt
tracks and this audit see one arm) and the browser through `mmorpg-wasm`'s `offhandArmPose`.

- **On the haft.** The hand goes to the off-hand point, or, where the clip holds the arm too far
  for it, as far along the haft toward the main hand as the arm needs (never nearer than a hand's
  width). It closes round the haft at the turn that puts its wrist nearest the clip's, and the
  elbow bends in the clip's plane, pushed out of the skeleton's trunk capsules. Each choice moves
  smoothly with the clip, so nothing pops between frames: the elbow's largest step over the
  great-axe idle is 4.1 cm and over the first swing 11.7 cm (the clip's own 7.4 cm).
- **When.** While both hands' shaft grips hold, as the presenter eases them in and out. The fit
  lets go while the great weapon is drawn or sheathed, or while a cast frees the left hand.
- **Joint limits** (owner, 2026-12-08) are data in the body description (`Skeleton::limits`),
  measured over every frame of every humanoid clip plus 5°, never chosen by hand. Shoulders,
  hips and wrists are balls (swing cone and twist arc); elbows and knees are hinges (axis, its
  wobble, signed bend range). The elbow bends −7° to 159°, the knee −3° to 168°, and the wrist
  stays within a 96° cone and about ±50° of twist. The shoulders and hips use nearly their
  whole sphere in the clips, so their cones barely limit anything. The fit clamps the elbow's
  bend to its range. The other limits are reported, not enforced: a clip frame never exceeds
  them by construction, and the fitted frames that do are listed by `print_two_handed_holds`
  (info, not a failure).

Fitted against the clips' own arm, worst over each clip (cm, and degrees past a limit):

| Clip | Off hand off the haft | Arm into the trunk | Past a joint limit |
| --- | --- | --- | --- |
| Great axe idle | 17.3 → 1.6 | 8.1 → 8.1 (the right arm, the clip's) | 0 → 37 |
| Great axe guard | 3.3 → 0.0 | 0.0 → 0.6 | 0 → 32 |
| Great axe swing A / B / C | 9.0 / 13.3 / 18.4 → 0.0 / 2.4 / 1.1 | 5.0 / 8.5 / 7.2 → 6.0 / 8.5 / 13.6 | 0 → 31 / 44 / 43 |
| Great axe run, running strike | 4.2 / 10.5 → 0.0 / 5.8 | 8.2 / 9.1 → 7.6 / 8.9 | 0 → 0 / 29 |
| Spear idle, guard | 15.4 / 11.5 → 0.0 / 0.0 | 0.0 / 0.9 → unchanged | 0 → 12 / 29 |
| Spear thrust A / B | 32.5 / 40.2 → 0.2 / 5.7 | 3.8 / 4.1 → unchanged | 0 → 1 / 14 |

`two_handed_holds_keep_the_off_hand_on_the_haft` holds the stances and basic strikes within
3 cm. Where the haft passes close to the body (the great axe's third swing) the fitted forearm
still reaches into the trunk capsule; the right arm is the clips' own and not refitted.

The zone's hurt tracks for these weapons were measured again with the fitted arm. Agreement:
the two-handed idle no longer overhangs its capsule (one known exception fewer). The spear
finisher's recovery is one more: there the fitted forearm moves faster than the track's keys,
three ticks apart, follow. `KNOWN` holds at its count. Blade sweeps and strike timing are
unchanged (the right hand holds the item as before), and no bot scenario or `mmorpg-core` combat
or zone test moved.

<img src="great-axe-grip.jpg" width="960" alt="A Warden holding the great axe from the front and the side, before and after: before, the left hand hangs below the haft's end; after, it closes round the haft below the right hand">

*Before (left) and after (right): the Warden's great axe in its idle stance, front and side
(`MMORPG_HELD_SHOTS=DIR cargo test -p mmorpg-client --lib held_item_shots -- --ignored`).*

## Back, hip and belt items on the body's surface (#1718, slice 2b)

The body's surface (`mmorpg-presentation` `units::surface`) is the skeleton's two trunk segments
and two thighs, each reaching as far from its axis as the figure's clothes do. That reach is
measured once per dressed look from its rest vertices that the trunk and thighs carry (the arms,
head and hands left out): per eighth of a segment, as far as 98 % of them lie. It is never less
than the skeleton's radius plus 3 cm, so a robe stands further off than a tunic. Both clients
apply the same rules: the native posing and draws, and the browser through `mmorpg-wasm`
(`garmentShell`, `seatPlace`, `clearArmPose`).

- **Back, hip and belt items** (the quiver and bow worn on the back, a weapon stowed across the
  back or at a hip, the belt's throwables, the stowed crossbow) touch the body where they lie.
  Each moves along the body's outward normal (square to the nearest segment) until its vertices
  meet the figure's own trunk and thigh vertices in line with them (within 1.5 cm), clothes and
  plate included, one of them just touching. A first cut seated them on the skeleton's surface
  widened to the clothes' furthest reach all round; on the Warden that reach is his cuirass's
  width, and the owner saw the great axe floating off his back. A long haft or blade stowed
  across the back (great axe, greatsword, maul, great hammer, spear, staff) is first turned about
  its grip, which the draw clip reaches for, to lie from the right hip to the left shoulder in the
  back's plane, its narrowest side to the back; a shield keeps its authored turn. This is measured
  once per figure in its rest pose, and the socket's joint carries the item with the trunk after
  that. No strap or harness holds them yet: the equipment library has none (asset-tooling).
- **The tome** resting on the Arcanist's relaxed left hand is kept off his robe while the book
  grip holds: the left arm moves out by as far as the tome's deepest vertex lies in the clothes,
  the hand keeping its turn and the elbow its bend.

How far each item stands off the body it rests on (cm, negative into it), as authored → seated
(`back_hip_and_belt_items_rest_on_the_body`, every item of every loadout within 1 cm): on the
Warden in his class outfit the stowed great axe −6.7 → 0, the other great weapons −5.0 to −6.1,
the staffs −5.4 to −7.2, the spears −1.2, a sword at the hip −5.4, the quiver −6.2 and the bow
−8.2 → 0; on the Ranger figure the quiver +1.7 and the bow −1.2, a sword at the hip +2.7 and the
mace +10.8 (both floating as authored), the great axe +5.9 → 0, and the stowed crossbow −29.8 → 0.
The tome on the Arcanist's robe: −1.5 → 0 standing,
−1.0 → 0 running (`the_tome_on_a_relaxed_hand_stays_out_of_the_body`). What still covers the
tome's top edge in the close-up is the robe's own sleeve cuff, which hangs over the same hand.
That is the book's socket on the hand (`hand_l.shield`), not the body.

No hurt table, agreement or gameplay moved: the hurt generator draws the Ranger figure, on whose
tunic the tome is clear.

### The clips' own right arm against the trunk (for asset-tooling #988)

The two-handed and spear clips' own right arm (not refitted), the deepest its upper arm's or
forearm's axis reaches into the skeleton's trunk capsules, and where in the clip
(`print_right_arm_crossings`):

| Clip | Deepest | Part, at |
| --- | --- | --- |
| `TwoHand_Sheathe` | 10.9 | upper arm, 12 % |
| `TwoHand_Swing_B` | 8.5 | upper arm, 67 % |
| `TwoHand_Idle_Loop` | 8.1 | upper arm, 17 % |
| `TwoHand_Draw` | 6.7 | upper arm, 58 % |
| `TwoHand_Swing_C` | 3.3 | upper arm, 71 % |
| `TwoHand_Parry` | 0.3 | upper arm, 100 % |
| `Spear_Draw` | 11.4 | upper arm, 58 % |
| `Spear_Sheathe` | 8.8 | forearm, 38 % |
| `Spear_Thrust_B` | 5.4 | upper arm, 79 % |
| `Spear_Jump_Strike` | 4.3 | upper arm, 42 % |
| `Spear_Thrust_A` | 3.8 | upper arm, 71 % |
| `Spear_Parry` | 3.5 | forearm, 46 % |
| `Spear_Guard_Loop` | 0.9 | forearm, 0 % |

The rest (`TwoHand_Guard_Loop`, `_Run_Loop`, `_Swing_A`, `_Jump_Strike`, the running strikes,
`Spear_Idle_Loop`, `Spear_Run_Strike`) keep the right arm out of the trunk.

<img src="back-items.jpg" width="960" alt="The Warden's great axe stowed on his back from behind and the side, and the Ranger's quiver and bow, before and after: the axe floated off the back and now lies diagonally across it, the quiver rests on the back">

*Before (left) and after (right): the Ranger's quiver and bow, and the Warden's great axe stowed
across his back (`MMORPG_HELD_SHOTS=DIR cargo test -p mmorpg-client --lib held_item_shots --
--ignored`).*

## The quadrupeds as joint-chain skeletons (#1718, slice 3a)

Slice 1's skeleton now holds the quadrupeds' hurt volumes too: each segment a capsule between
two rig joints, so the segments meeting at a joint share that end exactly in every pose, track
and loop key (`hurt_volumes/manifest.rs`, `skeleton`). Nine plans, one chain per rig, no body
drawn differently: the wolf (and the Druid's wolf form and companion) and the stag share the
runner rig, the boar and bear the hoofed one, and the ram, badger, lynx, marsh lurker and rat
have their own.

| Plan | Segments | Chain |
| --- | --- | --- |
| Wolf, stag | 18 | back → chest → neck → head → its tip; each front leg shoulder → elbow → its tip, the IK paw; each hind leg hip → knee → hock → its tip, the IK paw |
| Boar, bear | 10 | body → head → its tip; each leg hip → knee → its tip |
| Ram | 11 | body → neck → head → its tip; legs as the boar's |
| Badger | 14 | body → head → its tip; each leg hip → knee → paw → its tip |
| Lynx | 16 | hips → chest → neck → head → its tip; legs as the badger's |
| Lurker | 13 | body → head → its tip; legs as the boar's; tail 1 → 2 → 3 → its tip |
| Rat | 16 | hips → torso → shoulders → head → its tip; each leg hip → knee → foot → its tip |

A leaf bone's tip is where 97 % of its vertices reach along it, drawn back by the segment's
radius, so the rounded end stops at the drawn snout or paw rather than a radius past it (the
wolf's head otherwise grew its whole-body bound 11 % and its fist-range strikes tested 108
volumes a tick, where 2 do now). Each segment is as thick as three in four of its bones'
vertices lying along it (between its ends' square planes) are from it, standing. Bites still
strike from the whole-leg fit, so every blow point is unchanged. Joint limits are measured from
each beast's clips as slice 2a's are and land in the body description (info only, no IK yet).

Against the drawn body, centimetres (p95 / max outside every volume, and the volume most
outside the silhouette in percent), main → skeleton:

| Beast | Idle p95 / max / outside | Run p95 / max / outside |
| --- | --- | --- |
| Wolf | 5 / 10 / 36 → 5 / 10 / 57 | 6 / 10 / 34 → 5 / 10 / 64 |
| Rat | 2 / 6 / 44 → 1 / 2 / 65 | 2 / 7 / 84 → 1 / 5 / 74 |
| Boar | 5 / 10 / 32 → 5 / 11 / 37 | 3 / 10 / 18 → 2 / 8 / 36 |
| Bear | 8 / 14 / 24 → 5 / 11 / 27 | 7 / 11 / 21 → 4 / 11 / 26 |
| Lurker | 7 / 11 / 62 → 6 / 12 / 100 (tail) | 3 / 6 / 52 → 2 / 4 / 51 |
| Lynx | 3 / 8 / 47 → 3 / 11 / 34 | 4 / 8 / 51 → 2 / 9 / 44 |
| Stag | 17 / 28 / 85 → 19 / 30 / 85 | 16 / 24 / 98 → 17 / 25 / 100 |
| Ram | 10 / 19 / 24 → 6 / 11 / 45 | 9 / 19 / 29 → 4 / 11 / 45 |
| Badger | 5 / 7 / 45 → 7 / 10 / 42 | 5 / 13 / 36 → 2 / 6 / 37 |

`KNOWN` 274 → 259: 101 exceptions pass now (mostly the wolves', rat's, bear's and ram's mesh
outside their volumes), 86 are added. The wolf's thigh skin is weighted to the bone below its
knee, so that long hind segment swells past the drawn shank (outside); the rat's
millimetre-thin legs stay rounder than drawn; the stag's antlers spread beyond its head's ball;
the lurker's thin tail tip leaves the drawn tail at one idle tick. The new skeleton checks
(shared ends, standing radii) pass for every plan with no exceptions.

Gameplay moves on purpose: a beast is struck where its chained parts stand. `coop_root_pierce`
now arcs its Piercing Shot through the near wolf, since an arrow aimed through the far wolf's
centre misses the running near wolf's thinner chained body, and `firing_line` lines its two
wolves up to 10 cm rather than 20; one warden hit in `class-abilities`
lands a tick later. Spider, adder, bat, crayfish and toad follow in slice 3b (below).

## The other beasts as joint-chain skeletons (#1718, slice 3b)

The cave spider, adder, cave bat, crayfish and marsh toad take slice 3a's skeletons too
(`hurt_volumes/manifest.rs`), so every beast plan's hurt volumes are now a joint chain; only the
monsters kit's Mirefin, ogre and raised skeleton keep fitted capsules on their own rig.

| Plan | Segments | Chain |
| --- | --- | --- |
| Spider | 20 | body → abdomen → its tip; each fang root → point; each of eight legs hip → knee → tip |
| Adder | 8 | head → its tip; the spine in two-bone segments from the neck to the tail's tip |
| Bat | 15 | body → head → its tip; each leg and the tail from the body; each wing shoulder → elbow → wrist tip and its three fingers |
| Crayfish | 18 | body → tail root; each antenna; each claw shoulder → wrist → pincer; each leg hip → tip in one segment; tail 1 → 2 → 3 → fan tip |
| Toad | 12 | body → head → its tip; each foreleg shoulder → wrist → tip; each hind leg hip → knee → ankle → tip |

The crayfish's legs are one segment each: their two bones are 3 cm, and two segments a leg would
take it past 20 volumes. The parts stay as fitted (the bat's legs and tail its torso's, its wings
`Wing`), so blows land on the same parts; #1692's decisions hold unchanged, since collision (the
flat bodies' balls, the bat's wingless capsule) and the declared striking parts are measured
apart from the hurt volumes.

Against the drawn body (p95 / max outside every volume in cm, the volume most outside the
silhouette in percent), main → skeleton:

| Beast | Idle | Run | Quick bite |
| --- | --- | --- | --- |
| Spider | 5 / 15 / 84 → 3 / 13 / 62 | 4 / 13 / 79 → 1 / 11 / 59 | 4 / 13 / 82 → 1 / 11 / 62 |
| Adder | 3 / 6 / 76 → 2 / 4 / 62 | 6 / 10 / 80 → 2 / 3 / 68 | 2 / 4 / 56 → 3 / 6 / 59 |
| Bat | 24 / 43 / 97 → 31 / 50 / 100 | 9 / 24 / 93 → 4 / 10 / 100 | 4 / 12 / 90 → 4 / 12 / 64 |
| Crayfish | 5 / 18 / 65 → 4 / 13 / 72 | 5 / 19 / 67 → 2 / 9 / 70 | 6 / 30 / 81 → 4 / 10 / 80 |
| Toad | 5 / 10 / 36 → 2 / 6 / 38 | 6 / 14 / 64 → 3 / 6 / 51 | 5 / 11 / 37 → 3 / 9 / 39 |

The hanging bat's folded wing membranes lie between its finger segments (idle); flying, its
wings are now covered. `KNOWN` 259 → 250: nine of the spider's exceptions pass and none were
added. No `mmorpg-core` test, bot scenario or `hurt-test` work count moved.

Video: `MMORPG_COMBAT_ONLY=spider cargo test -p mmorpg-client --lib combat_congruence_videos --
--ignored` records the cave spider biting a Warden and its collision ball, with the overlay.

## The monsters' exceptions (#1724)

The Mirefin, Hill Ogre and raised skeleton (#1720) entered with 31 known exceptions. Measured on
main's monsters kit and fixed by cause:

- **Bent limbs.** One capsule per forearm with hand and claws and per shin with foot spanned the
  wrist and the ankle, so a leg volume stood 64–75 % outside the drawn leg at rest. Each monster
  arm and leg is now three fitted capsules (upper arm, forearm, clawed hand; thigh, shin, foot).
- **The skeleton's gait.** A raised skeleton held the run's one stride, its swinging arms up to
  40 cm off. It now follows walk and run loops measured as the beasts' are (slice 4), keyed by
  its gait clock; both clients phase its drawn gait by that clock at the minions' run pace
  (6.3 m/s).
- **Strikes.** The kit records each attack's strike at the tip of a joint (`strike`,
  `strikeAtContact`). The striking part's path is now that tip carried by its joint through the
  clips, so the blow and its path agree at contact within 2 cm (the Mirefin's bite was 12 cm off
  its head volume's end). The ogre's club smash strikes with its club (`StrikingPart::Weapon`),
  not its arm, 130 cm before.
- **Weapons are not body.** The club and the sword (`HELD`) leave the body's footprint, top and
  reach: the ogre's idle top is its body's 280 cm (the club reached 312 cm), the skeleton is
  30 cm long fore and aft (its sword made it 98 cm).
- **The Mirefin's tail.** It overhangs like a beast's tail, so the Mirefin takes its radius from
  its width (owner decision on #1692): 42 cm across at 160 cm (from 35), Old Tarnjaw 58 cm at
  220 cm (from 52).

Mesh outside the volumes, centimetres p95 / max, and the volume most outside the silhouette in
percent, before → after:

| Body | Idle | Walk | Run |
| --- | --- | --- | --- |
| Mirefin | 7 / 16 / 64 → 6 / 16 / 54 | 9 / 20 / 65 → 5 / 12 / 43 | 15 / 20 / 64 → 6 / 13 / 42 |
| Ogre | 14 / 27 / 31 → 14 / 27 / 46 | 10 / 26 / 32 → 9 / 26 / 23 | 13 / 26 / 32 → 11 / 26 / 24 |
| Raised skeleton | 4 / 9 / 75 → 4 / 9 / 58 | 25 / 38 / 100 → 3 / 11 / 36 | 31 / 40 / 100 → 4 / 12 / 36 |

`KNOWN` loses 29 of the 31. Two remain: at rest the Mirefin's clawed right hand and the
skeleton's left forearm fit (16 % and 7 % outside) but the idle loop sways them past half
outside, as the zone holds one standing pose through it. An idle loop phased like the gait
loops, in the zone and both clients and with the fight's `Alert` clip, resolves them; it would
apply to every beast too, so it is left out here.

The joint-chain skeleton (#1718) was tried on the monsters' upright rig (spine, neck, head,
shoulders, three-bone arms and legs, the Mirefin's tail): its short spine bones leave the bulky
torsos far outside (Mirefin p95 23 cm at rest, 58 failures) and the Mirefin's 25 segments
exceed the 20 volumes a body may hold, so the monsters keep fitted capsules.

## Idle and rest loops (#1762)

A beast, Mirefin, ogre or raised skeleton standing still no longer holds one standing pose
through its idle. Its idle is measured evenly over the clip's cycle like its walk and run
(`hurt::gait_track(plan, Gait::Idle)`), and out of a fight its rest too where its model has one
(`Gait::Rest`: the bat's `Perch`, the `Eat` of the stag, badger, ram and toad). The zone keys
either by the body's gait clock (`hurt::gait_clock`) and picks the rest by the same
`in_combat` the clients draw it by; both clients already phase the standing clip by that
clock at its own speed. A creature winding up its attack or reacting to a blow keeps those
tracks. No canonical or projected state changed.

Left as they were: the alert a creature plays once as it turns to fight is a client-timed
gesture with no zone tick to key it by, so the zone shows the idle loop under it; a Druid's
wolf form and companion, which the clients do not phase by a gait clock, keep the standing
pose.

Mesh outside the volumes, centimetres p95 / max, and the volume most outside the silhouette in
percent, standing, before → after; the rest is new:

| Body | Idle | Rest |
| --- | --- | --- |
| Wolf | 5 / 10 / 57 → 5 / 8 / 58 | |
| Rat | 1 / 2 / 65 → 1 / 2 / 67 | |
| Boar ⚠ #961 | 5 / 11 / 37 → 2 / 8 / 36 | |
| Bear ⚠ #961 | 5 / 11 / 27 → 4 / 10 / 26 | |
| Spider | 3 / 13 / 62 → 1 / 11 / 62 | |
| Lurker | 6 / 12 / 100 → 2 / 5 / 51 | |
| Lynx | 3 / 11 / 34 → 2 / 11 / 34 | |
| Adder | 2 / 4 / 62 → 1 / 3 / 60 | |
| Bat | 31 / 50 / 100 → 4 / 11 / 41 | 3 / 7 / 100 |
| Crayfish | 4 / 13 / 72 → 3 / 9 / 76 | |
| Stag | 19 / 30 / 85 → 16 / 25 / 85 | 20 / 29 / 85 |
| Badger | 7 / 10 / 42 → 2 / 5 / 37 | 2 / 5 / 41 |
| Ram | 6 / 11 / 45 → 4 / 11 / 45 | 4 / 9 / 32 |
| Toad | 2 / 6 / 38 → 2 / 5 / 38 | 3 / 11 / 38 |
| Mirefin | 6 / 16 / 54 → 4 / 13 / 31 | |
| Ogre | 14 / 27 / 46 → 8 / 24 / 18 | |
| Raised skeleton | 4 / 9 / 58 → 3 / 8 / 28 | |

Eight known exceptions pass now and left `KNOWN`: the two the monsters left (the Mirefin's and
the skeleton's idle `hurt.outside`), the boar's idle p95 and max, the spider's, adder's and
ram's idle p95 and the bat's idle `hurt.outside` (it hovers in its idle in a fight, where the
standing pose was 31 cm off its wings). The ten new rest checks fail on the same thin parts as
those plans' idle (the bat's folded wings at its roost, the grazing stag's lowered antlers, the
badger's and toad's feet) and entered `KNOWN`, so it holds 223 entries (221 before).

Gameplay moves on purpose: a standing beast is hit where its swaying head, legs and tail are
drawn. The hurt-test work counters are unchanged (a loop key is a table lookup like the pose),
and the bot scenarios' outputs did not move.

*A Greyhaven wolf left alone 15 m from a Ranger (`MMORPG_COMBAT_VIDEOS=DIR
MMORPG_COMBAT_ONLY=wolf-idle cargo test -p mmorpg-client --lib combat_congruence_videos --
--ignored`), three angles with the volumes drawn: they follow its head down and up through
its idle.*
