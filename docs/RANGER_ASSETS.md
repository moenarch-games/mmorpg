# Ranger assets in both clients

The accepted default remains the Dark archer. Both clients draw asset-tooling's rolling [`humanoid-ranger-male` release](https://github.com/moritzbrantner/asset-tooling/releases/tag/humanoid-ranger-male) as published, file by file, through its `asset-downloads-v1` index. The weapons, throwables, archery pieces and headwear come from the rolling [`humanoid-equipment` release](https://github.com/moritzbrantner/asset-tooling/releases/tag/humanoid-equipment) (asset-tooling #517), built once for both figures and fetched beside them; both clients read an `equipment.*` entry from that release's index and directory.

```sh
scripts/fetch-bundles.sh
```

`fetch_rolling_files` (#866) keeps every file of each release but its review tar (the index, `export.ref.json`, glTF/bin files, shared KTX2 textures, attachment JSON and the shared clips) in the ignored `web/public/characters/humanoid.ranger.male/`, `humanoid.ranger.female/` and `humanoid.equipment/`, about 70 MB in all. The Greyhaven inn keeps its existing release and acquisition path.

The rolling releases are read at whatever they currently hold, unpinned (#507). Acquisition reads each live release's per-file SHA-256 digests (GitHub's release asset `digest`), records them in the copy's `DIGESTS`, and downloads again exactly the files whose digest changed, so an upload that changes only the downloads (for example re-encoded clips) reaches both clients without a consumer re-pin, even when `export.ref.json` is unchanged. Each downloaded file is checked against its digest. When a release cannot be reached, an existing local copy is kept outside CI. To keep a comparison input across uploads, preserve it outside that directory. Source and license information is maintained in [asset-tooling's humanoid source documentation](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/humanoid-sources.md); `export.ref.json` identifies the corresponding bundle.

Tanner Hilda Brook is drawn on the female figure (#493), asset-tooling's rolling [`humanoid-ranger-female` release](https://github.com/moritzbrantner/asset-tooling/releases/tag/humanoid-ranger-female) (#378), fetched the same way into the ignored `web/public/characters/humanoid.ranger.female/`. It is read unpinned like the male release. `imported::Figure` names the two figures and `Resident::figure` puts Hilda on the female. Both clients load each figure as its own bundle, with its own skeleton, clips, sockets and `humanoid-appearance`. The female bundle has no headwear, beards, painted head skins or variety options, so her look simply has none. `presets::figure_appearance` adds the enemy presets to the male figure only.

## Generic bodies and the garment library (#1332)

The character architecture of [#1338](https://github.com/moenarch-games/mmorpg/issues/1338) (Atlas 6.3.i1332): one humanoid rig, one shared clip set, and clothing as garments with three independent axes, a **mesh** (fitted to the rig and both bodies, split into material zones), a **texture** per zone (a layer of its material family's texture array) and a **colour** per zone (a palette tint). `scripts/fetch-bundles.sh` fetches asset-tooling's generic bodies in underwear, `humanoid-body-male` and `humanoid-body-female`, file by file into `web/public/characters/humanoid.body.{male,female}/`, and the `humanoid-clothing` garment library (a rolling kit) into `web/public/characters/humanoid.clothing/` ([asset-tooling humanoid-bodies.md](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/humanoid-bodies.md), [humanoid-clothing.md](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/humanoid-clothing.md)). The bodies share the Ranger figures' joints, clips and sockets, so held items, grips, sway and every clip work on them unchanged.

**One runtime path** (`mmorpg_presentation::units::garments`, pure and renderer-neutral, used by both clients):

1. **Resolver** (`resolve`): the body, its morph weights (the viewer's physique) and the worn items → the garment meshes in the body's fit, per zone a texture layer, a tile scale and a palette colour, and the body regions (`hides`) and parts (`forcesOff`: the hood takes the hair off) to hide. One mesh per slot; a later item replaces an earlier one. Its `AppearanceKey` hashes everything that shapes the merge, with morph weights kept to 1/256.
2. **Merge** (`merge`): the worn zones become one skinned mesh per material family. Each vertex carries its zone's texture-array layer and palette colour, `TEXCOORD_0` is scaled to tiles (`/ metresPerTile`), the morphs are baked into positions and normals once, and the joints are bound to the rig by name. A client may also merge the visible skin.
3. **Cache** (`AppearanceCache`): merges by key, so everyone wearing the same look shares one merge and one upload; a character re-merges only when what it wears or its shape changes.

What a character wears is game data (`garments::items`, #1338 f): an item names its library slot (the resolver checks it against the mesh's), its mesh, and a texture and palette colour per zone. Each zone takes its own tint (`zones[].tint` in the descriptor, asset-tooling #850): cloth, `trim`, `lining`, `patch`, leather, `sole` and metal. An outfit's look gives every zone a texture and colour, and an item may override zones for its own mesh (`GarmentItem::overrides`; a mantle lined differently from its robe), as asset-tooling's review set (`review/humanoid-clothing/examples.json`) names them. A class starter outfit (`starter_outfit`) and a resident's clothes (`resident_outfit`) are lists of items. A catalog armour drop is a `DropGarment`: library items, which a chest plate makes two (its pauldrons), in a drop look, and any colours the drop dyes them (`Worn::with_colour`). `wardrobe` lays the equipped drops over the outfit, each replacing the item in its slot. The hood choice puts the Ranger's hood in the helm slot's place; a cap, the iron helm or no headwear takes the helm slot off.

| Look | Garments |
| --- | --- |
| Ranger, and the unclassed look | `ranger.hood`, `.tunic`, `.pauldron`, `.bracers`, `.belts`, `.trousers`, `.boots`: wool in forest green, saddle leather, iron |
| Warden (both bodies) | `plate.helm`, `.cuirass`, `.pauldrons`, `.vambraces`, `.gauntlets`, `.legs`, `.sabatons` in steel over an undyed coat, a teal `tabard` edged in ash |
| Arcanist | indigo `robe` and `sleeves.bell` lined in lavender, a lavender `mantle` trimmed in weld, a weld `belt.sash`, `footwear.shoes`; gold brass |
| Necromancer | a violet `hood`, charcoal `robe.tattered`, `sleeves.tattered` and violet `mantle.tattered` with bone horn, `belt`, `footwear.ankleboots` |
| Rogue | a charcoal `cowl`, `jerkin`, ash `wraps.forearm`, a walnut `cape.shoulder`, an oxblood `belt.sash`, the Ranger's trousers and boots |
| Cleric | an ivory `robe` and `sleeves.fitted`, a white `tabard` edged in weld, gold steel `plate.pauldrons`, `belt`, `footwear.sandals` |
| Druid | `circlet.antler` in bone horn, a moss `robe` and `sleeves.tattered`, `mantle.leaves`, a straw `belt.rope`, `footwear.wraps` |
| Cloth and leather drops | Cloth Hood: the hood in coarse undyed linen; Padded Tunic and Trousers: the Peasant's shirt and trousers in coarse ash wool; Worn Boots: the Peasant's boots in dark leather; Greyfang Scout Jerkin: the Ranger tunic dyed moss and black; Hollow-Delver's Cowl: the hood dyed charcoal |
| Plate drops | Captain's Scarred Brigandine: `plate.cuirass` and `plate.pauldrons` in blackened steel over woad (`DROP_BLACKENED`); Marshal's Commendation Greaves: `plate.sabatons` in polished steel (`DROP_STEEL`); `DROP_IRON` is the third drop look |
| Named residents, guards and humanoid enemies | still `humanoid-ranger-*` in their presets (#418, #39, #380): the library has no guard, marshal, healer, innkeeper or enemy clothes. The villagers' `resident_outfit` names the commoners' clothes (the labourer's, the farmwife's), which the clients do not draw on the bodies yet |

The Necromancer's grey skin is a body variant the library does not cover; he is drawn on the default skin.

The `humanoid-ranger-*` figures and their fetch stay: the browser draws the residents and humanoid enemies on them, the native body plays the shared clips embedded from the Ranger bundle, and both clients keep a player on them, in the class outfit and the knight's plates, while the body or the kit is missing or loading.

The outfit a player's projection carries (`imported::Outfit`) holds the viewer's equipped drops' catalog ids; the browser receives them in the unit layout's outfit string (`preset;sockets;items`). Without the bodies or the kit (nothing fetched), or until they have loaded, players keep the Ranger figure; the first look then swaps to the dressed body once its body and garments have loaded.

**Normal maps.** Each texture layer carries a normal map beside its base colour. The merge gives every garment vertex a tangent frame from its tiled UVs (`MergedPart::tangents`: summed per-triangle `u` directions made orthogonal to the normal, with the bitangent sign in w; a tiling texture needs a consistent frame, not MikkTSpace's exact one), and both clients apply the layer's normal map in it.

**Browser.** `web/src/world/units/garment-wardrobe.ts` decodes each garment scene once with three.js and hands its primitives to the shared wardrobe (`mmorpg-wasm`'s `GarmentWardrobe`), stacks each family's textures (`humanoid-clothing.textures.<family>`, KTX2) level by level into one compressed array texture, and uploads each key's merged parts once, shared by every character wearing them. A family draws with one `LitMaterial` patched to sample its array at the vertex's layer and UV and multiply it by the vertex colour, and its normal maps, stacked into a second array, at the same layer through `LitMaterial`'s own normal mapping on the merged `tangent` attribute: three garment draws per dressed character (cloth, leather, metal), plus the merged skin, eyes, brows, hair and held items as before. `?debug` exposes `__valeDebug.garments()`: the cache's hits, merges and evictions and the dressed characters' draws.

**Native.** `presentation/skinned/garments.rs` embeds the man's body entry (he plays the Ranger's embedded clips) and the kit, decodes the garment scenes with the `gltf` importer into the same source primitives and builds one `Model` per look: the body's skeleton, clips and sockets, the covered regions dropped, and the merged parts added. render-engine samples one 2D texture per draw and has no texture arrays, so the native merge groups by family and texture layer (`Grouping::FamilyLayer`): the Ranger is still three garment draws, each with its layer's texture and its layer's normal map (linear RGBA8), drawn on the merged tangents through render-engine's skinned normal-map path, at the layer's library roughness and metalness (the metal family draws as metal). The body's eyebrows use the tintable hair texture and follow the player's hair colour, as its `humanoid-appearance` `eyebrows.followsHairTint` declares. Since #1371 it also embeds the woman's body (her default entry, her own long hair and buns, her sockets; she plays the female figure's clips) and dresses each player on the body of their body base in their projected look: face options and cosmetic morphs baked into the body, the build morphs into the merged garments, hair on the body's `head.hair` socket in the chosen colour; the woman's body is lifted to the one player stature (one over her `stature.ofMale`), and her weapons, throwables and carried loads sit on her own sockets scaled back about their grips to the man's world size (`appearance::held_item_scale`, the rule the browser's `playerStatureScale` applies), while headwear follows her head.

**Stature.** Both clients used to fit each figure's own rest bounds to the collision height, which drew the woman as tall as the man, her head and held items about 10 % larger. Every humanoid figure is now drawn at one scale, the collision height over the man's barefoot stature (`garments::MALE_STATURE_METRES`, 1.8196 m, `figureScale` in the browser), so the woman stands her `stature.ofMale` (0.93) of him, residents included; animals still fit their own bounds.

### Player hair and facial hair (#1373)

`mmorpg_presentation::units::hair` is the one fit catalogue: per stable option of the durable look
(Atlas 5.1.i1373) its kit entry and, per player body, the kit and variant fitted to that head.
Both clients and the editors read it; a renderer holds no per-style branch.

| Source (`scripts/fetch-bundles.sh`) | Man's body | Woman's body |
| --- | --- | --- |
| `hair.kit` (#677, asset-tooling #525), `hair-1` on `head.hair` | parted, buzzed, long, receding, swept, balding, tied | — |
| The body's own hair, `hair-1` on `head.hair` | — | long, buns |
| `textured-hair.kit` (asset-tooling #557), `male`/`female` variants | short coils, rounded afro, cornrows, box braids, tied box braids, loose curls, curly bun | the same seven in her fit |
| `hair.kit` beards, `default` on `head.armor` | short, full, long, goatee, moustache, walrus | — |
| The body's `headSkins` (`skin.head`) | stubble: its skin's base-age stubble texture in the facial colour's `stubbleShades` shade | — |

The textured pieces ride the kit's own fit socket (`fits.<variant>.socket`) on the body's head
joint, so each piece's `Head` lands on the body's whatever height the kit fitted it at; the
box braids' declared chains (`secondary.<variant>`) swing like the other hair chains. Hair and
the beard take their colour's tint on their `tintMaterials`; the eyebrows, stubble and beard follow
the facial hair colour, which follows the hair colour unless chosen. A hood or helm among the
equipped garments (`forcesOff: hair`) or the chosen headwear (`hides: hair`) hides the hair, never
the beard. Each look's pieces are loaded and tinted once and dressed when the look changes, never per
frame. Not yet published: female fits of the straight hair kit styles, more styles and more facial
hair (asset-tooling #856) would add rows to the catalogue; the man's body has no textured
eyebrow or stubble variants beyond the two shades.

### Face detail (#1372)

`mmorpg_presentation::units::face` reads what each body's published `humanoid-appearance`
(asset-tooling #854, #855) declares for the durable face detail (Atlas 5.1.i1372); both bodies
publish the same set:

| Descriptor | Drawn as |
| --- | --- |
| `face.controls` (25 besides the jaw's width and projection) | each control's `lower` or `upper` morph target on `face.nodes` (head, eyes, brows) by how far it leaves 0.5 |
| `face.presets` | editor shortcuts that set controls and face options; never recorded |
| `complexion.skinTone` over `skinTones.tones` | the base colour factor between the six stops (fair … deep) multiplying the skin materials; 0.2, the light tone, is the authored skin |
| `complexion.irises` (`skin.complexion`) | the option material's base colour map on `MI_Eyes`; brown is the eye's own |
| `ages` | the age option's morphs on the head and brows and the beards that follow (`followers`); the man's painted age skin (`headSkins`, with or without stubble), the woman's wrinkle overlay |
| `complexion.overlays` (`skin.complexion`) | the head's base colour times `mix(1, overlay / neutral, weight)` per mark, in linear light |

The native client draws the head with a texture of its painted skin and marks sampled per fragment
(one cached upload per distinct head), the rest of the body baked into vertex colours as before; the
browser multiplies the marks into the lit head material. The beards carry no face control targets,
so they follow the age but not the jaw or chin sliders.

### The approved LOD figure (#1436)

The dressed male Ranger is the first asset integrated from a [Production Studio](PRODUCTION_STUDIO.md)
review (Atlas 6.3.i1436): asset-tooling#896's `humanoid.ranger.male.dressed`, the man's body without
the regions the garments hide plus the seven Ranger garments, welded losslessly (62,318 → 28,412
vertices) with two index-only levels over LOD0's vertices: 33,078 / 16,432 / 6,516 triangles,
switching at 15 m and 35 m on the 50° camera. Studio task 1, revision 2 approved exactly these bytes.

- **Integration content**, committed: `content/approved/humanoid.ranger.male.dressed/integration.json`
  (the studio revision and review identity, the candidate's and every level's SHA-256, the switch
  distances, the composition it replaces, the hidden body regions and each welded garment primitive's
  material zone) and `levels.bin` (`MMLODIX1`: the levels' indices per primitive, 137,880 bytes, all
  that `lod1.glb` and `lod2.glb` add). `uv run content/approved/integrate.py --candidate DIR … --check`
  re-derives both from the approved files and fails unless they match; it also proves each level's
  vertices, skins and morph targets are LOD0's byte for byte, and that the candidate's geometry
  sources are the fetched body and garment files.
- **Bytes**: `scripts/fetch-bundles.sh` downloads the welded `lod0.glb` from the approving commit's
  `review/ranger-lod-pilot/` (Git LFS) into `web/public/characters/humanoid.ranger.male.dressed/` and
  places it only when its SHA-256 is the record's. Both clients check it again before decoding it
  (`mmorpg_presentation::units::garments::approved::Approved::load`, through `mmorpg-wasm`'s
  `setApproved` in the browser), and the compiled-in `levels.bin` against its hash; other bytes are
  refused and logged.
- **Where it applies**: only to exactly the reviewed composition, the man's body wearing the seven
  Ranger garments (the class Ranger and the unclassed look under the hood, no armour drop), the hidden
  regions the record's. Any other look, and that look without the file or with other bytes, keeps the
  library merge described above: the accepted content before this integration.
- **Drawing it**: the garments merge from the welded primitives through the same `merge` (each zone
  its texture layer and colour, build morphs baked once), and each merged part carries its levels'
  indices over its vertices (`MergedPart::levels`); the body's visible parts (face, eyes, brows,
  neck, hands) are the welded figure's own, on the body's materials, clips and sockets, with their
  levels. `Record::level` chooses a figure's level each frame from its camera distance (to its
  middle, 0.9 m above the feet), scaled by the camera's field of view against the approved 50°,
  with the static-LOD hysteresis (`lod::HYSTERESIS`, 8 %) and a LOD bias (`FIGURE_LOD_BIAS`, 1 as
  approved; the quality presets of #1383 may set it). The browser swaps the index of geometries that
  share one vertex upload (`levelGeometries`, `showLevel`), choosing all figures' levels in one wasm
  call a frame (`QuaterniusUnits.selectLevels`); the native client draws a level as a compact mesh
  of the vertices its indices use, gathered once from the baked LOD0 (render-engine keeps one vertex
  buffer per mesh). Levels change no gameplay shape: the figure stands on the man's full-body rest
  bounds, and hit and movement volumes never follow the mesh.
- **Evidence**: `?debug`'s `__valeDebug.garments().levels` counts the approved figures per level and
  their triangles; native `Presentation::level_work` per frame; `outpost_frame_time` with
  `MMORPG_PROFILE_CROWD_LOOK=ranger` stands only men in this look.
- **Not covered** (asset-tooling#896): the female Ranger, other outfits and drops, hair (the hood
  forces it off) and the skin variant `skin.light`.

## Browser

### Player physique (#635)

The local browser picker and world use each selected player's real male or female base.
Appearance is cosmetic only (Atlas 5.1.i1370): the loader reads `humanoid-appearance.physique.controls`
and enables only the cosmetic morphs, bust and glute fullness and jaw projection, when their
declared lower/upper targets exist on the loaded base and variant; jaw width composes
`face.narrow`/`face.broad` with the chosen face. The retired frame, muscularity, body fat,
shoulder, waist, hip and height controls (and the bundle's `heights` root scale) are never drawn
for players; NPC build and height variety still use theirs.

Both player bodies stand at the one player stature: every humanoid figure is fitted at the collision
height over the man's stature (`figure_scale`, #1332), and a player body additionally takes one over
its descriptor's `stature.ofMale` as a uniform root scale, so the woman (0.93 of him) is lifted to his
height with her rig and sockets. Loadout and chore items held on her sockets are scaled back by
`stature.ofMale` about their grips, so held weapons keep the man's world size; headwear, hair and
armour plates follow her body. Female NPCs keep their authored stature.

| Path/base | Cosmetic morphs | Clothing and other limits |
| --- | --- | --- |
| Browser local, male | Glutes, jaw width and projection | Existing class outfits, armor and fitted hair; no bust target |
| Browser local, female | Bust, glutes, jaw width and projection | Archer tunic/pants and published fitted knight armor (15 body plates, no bascinet); her long hair, buns, the seven textured styles or bald; no ranger cap, iron helm, buzzed or parted entries, no beards |
| Browser online / Battle Royale | Average body; editor unavailable | The morphs are not carried by those sessions |
| Native | Projected look; no editor | Every player is drawn on the body of their body base at the player stature, with their projected hair, face and cosmetic morphs (#1371) |

The female Warden wears the actual `outfit.knight`/`skin.light` with the descriptor's
`armor.knight` pieces when those entries are available. Other equipped armor uses the knight's
pieces only on the replaced sockets. This is a game-owned selection of an existing outfit, not
an invented female class catalog. Older catalogs keep the archer outfit and disclose the gap.
Other female class outfits remain unavailable. Acquisition selects the knight variants only
when present in the release. Headwear/hair buttons follow the loaded entries and preserve
unavailable saved choices. Three deliberate female face compositions (Refined, Bright, Resolute)
reuse the existing face, eye, nose and mouth targets and the same appearance save.

Deformation is applied to the dressed look, including its fitted garments, plates and hair,
before the existing mesh merger bakes it. It does not rebuild geometry each pose frame or
change bind matrices, clips, sockets, distance/detail policy, collision, reach, authoritative
stats or animation event timing. New physique targets are authored on the full
detail variants; no additional physique LOD is adopted here. The capability table describes
wiring and catalog support, not a substitute for the issue's in-game visual acceptance.

```sh
cd web
bun run dev
```

Open `/mmorpg/ranger-loader.html` for the small loading example, or `/mmorpg/` for the game. The example calls the same `QuaterniusUnits` loader and `ThreeSceneRenderer` as the game, loads the default character with bow and quiver, and plays `Walk_Loop` from the shared animation library. A successful load reports the clip count; a failed load reports an error and details remain in the console.

With a running server and the existing Playwright setup, check that same example with `python3 scripts/smoke-ranger-loader.py http://localhost:5173/mmorpg/ranger-loader.html` (optional `--screenshot <path>`).

The production loader uses Three.js `GLTFLoader`, `MeshoptDecoder`, `KTX2Loader`, `SkeletonUtils.clone` and `AnimationMixer`. KTX2 support is detected against the actual renderer that draws the scene. Vite copies the Basis JS/WASM transcoder from the pinned Three.js package. Relative glTF resources remain beside the index. The animation-only GLB is loaded once; its tracks bind to each cloned character's named joints. Each drawn unit then merges its meshes per material class into skinned meshes on one shared skeleton (`web/src/world/units/merged-unit.ts`, #615): base colours move into vertex colours, plain materials' metallic and roughness into a palette texture, and armour plates' baked occlusion maps into one atlas, so a unit is a handful of draws per pass. In the sun cascades it is fewer still: three-lighting draws every opaque caster with one shared shadow material, so the unit's opaque meshes also merge into a position-and-skin-only shadow proxy per sidedness, which only the shadow views draw (its `LitMaterial` is invisible to the main pass), and the meshes it stands for cast nothing. The static scenery batches (`web/src/world/static-batches.ts`) cast the same way, one shadow-only `BatchedMesh` per part.

The named Greyhaven residents wear their authored `humanoid-appearance` presets (#418). The four Greyhaven Guards share `resident.guard`, but each guard wears his own look that stays the same between frames and sessions (asset-tooling #380). The shared presenter marks them `Resident::varied` and seeds each look with the guard's NPC id. `presets::vary_preset` in `mmorpg-presentation` (the browser calls it through `mmorpg-wasm`) keeps the preset's uniform, faction colour and sword, and draws the rest from the bundle's own options: skin, hairstyle, hair tint (the beard and brows take the same tint), facial hair and face features. It also picks an age, a build, a height and a skin tone when the bundle offers `ages`, `builds`, `heights` and `skinTones`. Acquisition therefore fetches the uniform in both skins and every hairstyle's tintable `hair-1` variant. A guard wears the plain preset until his own look has loaded, or if it fails to load. When the bundle has painted head skins (`headSkins`), half the varied men also show stubble, and both clients put the `skin.head` texture of the man's skin, his age's painted skin (`ages[].skin`) and, with stubble, his hair tint's `stubbleShades` shade on the head material before the skin tone multiplies it. A man with no matching texture (the plain adult without stubble) keeps the authored skin. Acquisition fetches `skin.head` when the release has it.

Loose gear sways a little (Atlas 6.6.39, #498). Items stowed on the hanging sockets (`back.quiver`, `back.bow.stowed`, `back.stowed`, `hip_l.stowed`: the Ranger's quiver and bow) swing behind the body and settle when it starts, stops, sidesteps or turns. `units::sway` in `mmorpg-presentation` runs one damped spring per unit from its presented root motion, and both clients turn those items about their grip by the result (`ImportedUnit::swing`). The settings: about 2.2 Hz with a 0.45 damping ratio, at most about 10° either way, full detail within 25 m of the viewer, fading out by 35 m. Farther away the gear rests as authored and the spring does no work. Reduced motion turns the sway off. A unit that teleports more than 2.5 m in a frame, comes back after an interest gap or changes loadout, preset or outfit starts again from rest. Hair, beards, skirts, robes, aprons and capes sway too, on the accessory-bone chains each `humanoid-appearance` declares under `secondary` (asset-tooling #391, the Ranger bundles and the rolling `hair-kit` and `redbrand-kit`; `sway::chains_of` finds them by data): the same spring drives a three-stage cascade down each chain, so the tip trails the root, plus a light jolt when a strike or reaction starts. A chain turns about each joint's sampled rotation in the unit's own frame, so its rest target is the clip's keyed `secondaryPose` weighted by the clip's blend when one plays (kneel, sit, sleep, ride, mantle, climb, swim) and the bind pose otherwise (owner decision on #498), and a whole chain's swing stays within its declared `swingLimitDegrees` (20° for skirts, 25° for capes and tied hair, 15° for long hair and aprons, 12° for beards; 20° when undeclared), bounded around that rest target. A chain's stiffness falls and its damping eases from 2 Hz at the root to about 1.3 Hz at the tip. The same fade, distance cutoff and reset as the hanging gear apply, and a settled chain costs nothing. On an unsupported or chainless asset the mesh stays skinned as authored.

The humanoid enemies wear the Ranger too (#39), in presets the game authors over the bundle's own outfits: `presets::enemy_presets` in `mmorpg-presentation`, which both clients read, keyed by `Resident::preset` (`enemy.*`). Field Marauders wear the farmer's smock with long hair and a dagger. Redbrand Bandits and Crossbowmen wear the Redbrand coat, red mantle, belt and bracers from asset-tooling's [`redbrand-kit` release](https://github.com/moritzbrantner/asset-tooling/releases/tag/redbrand-kit) (#675, asset-tooling #522), bareheaded, the bandits with a sword and the crossbowmen with a crossbow (#607, below). Redbrand Brutes wear the knight's plate in red under the Ironcrest helm, with sword and shield. Garrick Redbrand wears the plate bareheaded in a deeper crimson, with long black hair and a full beard. The rank and file vary like the guards, each seeded by its creature id; Garrick keeps his authored look. The models scale to each template's collision height, and bodies and hitboxes stay as they are. Acquisition also fetches the knight and farmer outfits in both skins.

The Redbrand kit is a rolling `gltf-resources-v1` tar that `scripts/fetch-bundles.sh` fetches unpinned (`fetch_rolling`, keyed on its `export.ref.json`) into the ignored `web/public/characters/redbrand.kit/`. Its `redbrand.kit.outfit` entries (`default` Dark skin, `skin.light`) are whole figures on the male rig with no clips: they play the male figure's clips by joint name. Its `redbrand-descriptor` carries the `outfit.redbrand` record, whose skins name the kit `entry` and variant. `presets::figure_appearance` merges that record and the kit's face and variety morph variants into the male appearance and dresses the bandits and crossbowmen in it; both clients then load the skin's kit entry and the `redbrand.kit.armor` plates from the kit instead of the Ranger release. The browser reads the kit's `manifest.json` (its KTX2 textures go through the shared KTX2Loader); the native build embeds the kit and packs each entry into a GLB with its KTX2 textures transcoded by `basisu`. The kit is optional: without it, both clients dress the bandits in the soldier's gambeson as before (the crossbowmen with the kettle hat).

The male figures' hair and beards come from asset-tooling's [`hair-kit` release](https://github.com/moritzbrantner/asset-tooling/releases/tag/hair-kit) (#677, asset-tooling #525), a rolling `gltf-resources-v1` tar that `scripts/fetch-bundles.sh` fetches unpinned into the ignored `web/public/characters/hair.kit/`. Its keys are the Ranger's option ids (`hair.*` in `hair-1` and `hair-2`, one `beard.*` entry per beard), so the presets do not change, and `presets::with_hair_kit` puts the kit's `hair[]` and `facialHair` into the male appearance. A beard option names its own `entry` there (the bundle's shared `facialHair.entry` is absent). Each piece is one skinned scene on a `Head` joint at the head's rest pose, placed under the `head.hair` or `head.armor` socket like the Ranger's own hair, so the skin follows the head with no new binding. The kit is the source of the male hair and beards: asset-tooling #517 retires the Ranger bundle's own hairstyles and `facial-hair.beards`, and acquisition takes them only while the release still offers them. Without the kit (nothing fetched) both clients keep whatever hair and beards the Ranger bundle still has, which after #517 is none. The female figure keeps her own hair: the pieces are fitted to the male head.

Swimmers wade, tread, stroke, dive and surface with authored clips (Atlas 6.6.41, #499). The zone's water mode at the projected position (`WaterMode::of_player`) picks them in `imported::Playback`, never the rendered water: `Wade_Fwd_Loop` in wading depth, `Swim_Idle_Loop` treading, `Swim_Fwd_Loop` travelling, `Swim_Down_Loop` and `Swim_Up_Loop` from 0.4 m/s of vertical travel, and the one-shots `Swim_Enter` and `Swim_Exit` on reaching or leaving swimming depth. Strokes keep pace with the projected travel (1.8 m/s plays a clip at its authored rate). A swimmer never jumps, falls or lands, and a strike while swimming stays on the upper body. Land↔water changes crossfade over at least 0.3 s. `units::swim` leans the drawn body forward about its chest as it travels, 70° at the surface and level when submerged, up to 50° further head-down into a dive and 80° head-up out of one, and turns it at most 45° toward a sideways travel. Treading, a backward paddle and wading stay upright, and the lean eases in and out over about a quarter second. Both clients draw the leaned root (`ImportedUnit::root`; the page's `pitch` and `yaw`), and the projected position never moves. The bundle doesn't have these clips yet (asset-tooling #393). Until it does, each missing clip falls back in place to the nearest land clip: the walk for wading and strokes (leaned, it reads as a kick), the idle for treading, and no entry or exit transition.

Climbers and mantlers move with the authored traversal clips (Atlas 6.6.43, #500, asset-tooling #416). The zone projects what a climber holds (a rock or timber face, a ladder or a rope) and the height class of a mantled ledge (low 0.2–1 m, mid 1–1.6 m, high 1.6–2.2 m), and `imported::Playback` picks the clips from that. On a face, `Climb_Up/Down_Loop` plays when the body moves up or down at 0.15 m/s or more, otherwise `Climb_Left/Right_Loop` when it moves sideways, and `Climb_Idle_Loop` when it is still. Ladders and ropes play `Ladder_*` and `Rope_*` up, down or idle. Each loop's rate is the projected speed divided by the clip's `climbSpeedMetersPerSecond`, clamped to 0.5–1.6. A mantle from the ground plays `Mantle_Low/Mid/High` by the ledge class. A mantle that starts while climbing plays `Climb_TopOut`. Letting go of a face plays `Climb_LetGo` over the fall. A mantle clip is paced to end about when the zone's mantle does, at 1–1.6× its authored rate. It keeps playing after the zone's mantle ends, until the unit moves. The clips are in place and the zone moves the capsule. Through a mantle or top-out, `units::traversal::Align` holds the drawn root on the clip's `travelSamples` path from where the mantle began. The drawn root only ever trails the projected body, by at most 0.6 m up or toward the ledge, and it settles back onto the body over 0.2 s. This keeps the hands near the edge when the clip's `contacts` plant them. Both clients play each clip's `secondaryPose` as rotation channels of the `skirt_*_01` and `cape_01` chains, on every outfit that has them. No cloth spring exists yet (#498 sways only hanging gear), so the authored swing plays as it is. No `Grip_*` overlay plays while climbing. Before the bundle had these clips, climbers fell back in place to the idle and walk clips. A bundle that lacks a clip still falls back that way. Review with `?scenario=mantle-low`, `mantle-mid`, `mantle-high`, `climb`, `climb-ladder` or `climb-rope` (#621).

The Warden's sword-and-shield clips and the Redbrand specials (#582, asset-tooling #447) are picked in the shared presenter, so both clients play them:

- **Slashes.** A directed Heroic Strike plays `Sword_Slash_{High,Mid,Low}_{L,C,R}` by the aim the zone's `StrikeSwept` event carries. Its local wind-up shows the slash toward the aim being held. An ordinary swing (the free-aim swing of #517, and a sword-bearing Redbrand's attack) picks its slash on the client from the projection; no wire field was added. The side is where the target stands from the swinger's facing (more than 15° off is left or right), and the height is the band (`mmorpg_core::lane_of`) of the target's middle above the swinger's feet, so a wolf takes a low slash. A swing that covers nobody slashes level, forehand and backhand in turn. The slashes and the undirected `Sword_Heroic` play on the upper body only.
- **Timing.** A local wind-up holds at 0.18 s into a slash, and at 0.6 of the `humanoid-clips` `contact.seconds` of any other strike that has one. The Redbrand whirl (ability 24) and overhead smash (25) wind up the same way through their cast and hold there; the zone's resolved strike swings on from the hold, whole body and in place.
- **Cleave** plays `Sword_Cleave` with footwork.
- **Charge** plays `Charge_Run_Loop` (rate: speed ÷ 9 m/s, clamped to 0.8–1.6) while the zone carries the charger. Once the charger slows below 4 m/s after 0.2 s, or after 1.1 s, it plays `Charge_Impact` on the whole body.
- **Guard.** The viewer's protecting guard raises `Shield_Guard_{High,Mid,Low}_Loop` by its projected lane on the upper body. The legs keep `Idle_Shield_Loop`.
- **Stun.** A stunned unit plays `Stun_Loop`. The client knows the viewer's and its target's stuns from their projected auras, and anyone else's from the stun auras it saw applied.
- **Rooted (#956).** A unit an Entangling Roots or Frost Nova aura holds strains against it on the upper body, `Rooted_Struggle_Loop` or `Rooted_Struggle_Frozen_Loop` (asset-tooling #767), from the same projected auras, or else the roots the client saw the zone apply. The shared effects presenter plays `spell-effects`' `roots-hold-loop` or `frost-hold-loop` at its feet and swaps to its `-end` clip when the zone lifts the root (asset-tooling #772; procedural vines and ice without the bundle), and Corruption's rising wisp and poison's droplets, only from `AuraApplied` until `AuraRemoved`, expiry or death.
- **Respawn.** A unit that comes back from death plays `Respawn_Rise`.

A bundle without these clips falls back to what played before: `Sword_Attack`, `Idle_Shield_Loop`, the idle and the shared casts. Review with `?scenario=warden-slashes`, `warden-guards`, `warden-charge`, `warden-cleave`, `warden-stun`, `warden-respawn`, `redbrand-whirl` or `redbrand-smash`.

The Rogue's dagger, throw, flourish and bandage clips (#603, asset-tooling #418) are picked in the shared presenter too (`Kind::dagger_strike`), and all of them play on the upper body only:

- **Two daggers.** The Rogue carries a blackened dagger in each hand (`Loadout::TwinDaggers`, `hand_r.weapon` and `hand_l.weapon`), as the clips are authored. Dual-wielding awaits the owner's confirmation on #603. `imported::ROGUE_LOADOUT` is the one switch: `Loadout::Dagger` gives back the single dagger. The field marauders keep one dagger.
- **Stance and auto-attack.** A standing dagger holder (the Rogue and the marauders) plays `Dagger_Idle_Loop` over the idle legs. Its auto-attack plays `Dagger_Stab_R`. With two daggers it alternates `Dagger_Stab_R` and `Dagger_Slash_L`, counted per unit on the client.
- **Abilities.** Sinister Strike (30) plays `Dagger_Sinister`, Poisoned Blade (31) `Dagger_Poison` and Gouge (32) `Dagger_Gouge`. Adrenaline Rush (33) and the Ranger's Rapid Fire (8) play `Flourish_Haste`. Throwing Knife (42) plays `Throw_Knife`, and Venom Flask (43) and Blasting Bomb (44) play `Throw_Lob`. The local wind-ups hold at 0.6 of each clip's `contact.seconds`, which for a throw is its release.
- **Throws.** The throw's item is the bundle's `equipment.throwing-knife`, `equipment.venom-flask` or `equipment.blasting-bomb` (asset-tooling #467, `Throwable::item`), each with its origin at its grip frame. From the clip's start it hangs on `belt.throwable`. At the clip's `drawSeconds` the right dagger moves to `hip_r.stowed`, and the item moves to `hand_r.weapon` with `Grip_Knife_Pinch_R` or `Grip_Flask_R`. At `releaseSeconds` it leaves the hand, and the dagger comes back when the clip ends (`imported::Carry`). Both clients draw the `default` level only: at the game camera the items are a few pixels. The flask's glass is alpha-blended in both. On the belt the flask hangs cork-down and the bomb fuse-down (asset-tooling #470). The zone's projectile still appears when the zone accepts the throw: nothing on the wire ties a projectile to its thrower.
- **Bandage.** A Redbrand's Crude Bandage (14) loops `Bandage_Self` through its 3 s cast. A dagger holder would sheathe both daggers at `hip_l.stowed` and `hip_r.stowed` for it; the bandits keep their swords.

A bundle without these clips falls back to what played before: the slashes or `Sword_Attack`, the idle arms, the bow release for Rapid Fire and the spell hold for the bandage. Without `hip_r.stowed` the dagger stays in hand. Review with `?scenario=rogue-daggers`, `rogue-throws` or `redbrand-bandage`.

The ranged clips (#607, asset-tooling #419) are picked in the shared presenter too, and every one plays on the upper body only:

- **Shots on the move.** Whenever a clip of the full-body bow cycle would play on the upper body alone, it plays its hips-square twin instead (`Bow_Aim_Upper_Loop`, `Bow_Draw_Upper`, `Bow_Hold_Upper_Loop`, `Bow_Release_Upper`, `Bow_Recovery_Upper`, `Bow_Cancel_Upper`; `BowClips::upper_of`). That covers every shot taken walking, running or strafing (Aimed Shot, Serpent Sting, Concussive Shot, Piercing Shot, Ricochet Shot and the free-aim shots of #517), a shot that starts standing and goes on moving, and the local aim wind-up, which never moves the legs. A shot standing still keeps the full-body cycle. The twins carry the cycle's `bow` object, so the nock follows their `drawMeters` as before (#563).
- **Rapid Fire.** While Rapid Fire's haste lasts, every bow shot plays `Bow_Rapid_Release` (0.33 s, no recovery): it starts and ends on the set string, so shots chain back to back. The client knows the viewer's haste from its projected auras, and anyone else's from the haste auras it saw applied. Using Rapid Fire still plays `Flourish_Haste`.
- **Power draw.** Aimed Shot and Piercing Shot loose with `Bow_Release_Upper` and recover with `Bow_Recovery_Upper`. Their wind-up is `Bow_Power_Draw`, begun when the key goes down and held at its end until the key's release sends the shot (#607, [hold-to-draw](CONTROLS.md#hold-to-draw-power-shots-607)); a tap looses from the partial draw.
- **Crossbowmen.** A Redbrand Crossbowman holds `equipment.crossbow` on `hand_r.crossbow` (`Loadout::Crossbow`), with `Grip_Crossbow_R` and `Grip_Crossbow_L`. It plays `Crossbow_Idle_Loop` out of combat and on the move, and `Crossbow_Aim_Loop` standing in combat (the projected `in_combat` flag) and through Crossbow Bolt's 1 s cast. Each shot, its 2.2 s swing and Crossbow Bolt alike, plays `Crossbow_Fire` (0.4 s) and then `Crossbow_Reload` (1.6 s).
- **Reload.** Over the reload's `crankSeconds` the left hand plays `Grip_Crank_L`. Over `leftHandSeconds` the crossbow rides `hand_l` where it was in the world when the hand-off began, and the right hand lets go. The arrow scaled to 0.35 m (`imported::BOLT_SCALE`) stands in for the bolt, since the bundle has no bolt item. It rides `hand_r.arrow` from `boltDrawnSeconds`, lies in the groove from `reloadedSeconds` (`imported::BOLT_GROOVE`, where the hand lays it, lifted 1.5 cm out of the stock) and leaves at the fire's `crossbow.releaseSeconds` (`imported::CrossbowCarry`). The native client measures the hand-off from the reload's pose; the browser reparents the crossbow with three.js's `attach`.

A bundle without these clips falls back to what played before: the full-body cycle on the upper body, the bow release, the aim wind-up and the idle arms. Review with `?scenario=ranger-moving-shots` (walk or strafe and shoot), `ranger-rapid-fire`, `ranger-power-draw` or `redbrand-crossbowman`.

The casters' kit (#609, asset-tooling #420) is picked in the shared presenter too (`Kind::cast_style`, `Kind::caster_strike`). The clips are cast styles shared by every school. The school should show through VFX instead. All of them play on the upper body only, except `Cast_Nova` and `Cast_Summon_Raise`, which play on the whole body standing:

- **Casts.** Firebolt (9), Fire Blast (16), Chain Lightning (23), Shadow Bolt (26), Smite (34), Wrath (38) and Muck Bolt (13) loop `Cast_Charge_Loop` over the whole cast bar. When the zone resolves the cast, the bolts play `Cast_Release_Push` and the blasts `Cast_Release_Overhand`, crossfading from the charge.
- **Channels.** Lightning Beam (22) and Holy Beam (36) loop `Cast_Channel_Beam_Loop`, Drain Life (28) `Cast_Channel_Drain_Loop` and Blizzard (12) `Cast_Channel_Sky_Loop` while they channel.
- **Interrupts.** When the zone interrupts any of these casts or channels, the caster plays `Cast_Interrupted` (0.4 s) on the upper body instead of the spell hold's let-down.
- **Instants.** Frost Nova (10) and Stomp (18) play `Cast_Nova`, Frost Breath (21) `Cast_Cone`, Corruption (27) `Cast_Curse_Point` and Entangling Roots (39) `Cast_Ground_Sweep`. Arcane Barrier (11), Bone Shield (29), Barkskin (41), and Divine Shield (37) cast on oneself play `Cast_Self_Ward`. Renew (35), Rejuvenation (40), and Divine Shield on another player play `Cast_Ally`. The Warden's Rallying Cry (3) plays `Warcry`.
- **Summons.** Raise Skeleton (45) plays `Cast_Summon_Raise` from the start of its 1.5 s cast; its `secondaryPose` plays on the robe like the traversal clips. Call Companion (46) loops the charge and then plays `Cast_Summon_Call` timed to end with the 2 s cast. Neither plays anything more when the cast resolves.
- **Auto-attacks.** A staff holder (Arcanist, Necromancer, Druid) alternates `Staff_Strike_A` and `Staff_Strike_B`, and the Cleric's mace alternates `Mace_Swing_A` and `Mace_Swing_B`. The count is kept per unit on the client.
- **Hands.** The caster clips key the left hand's fingers, so the left hand gets no grip over them. The two exceptions are the staff swings, which play `Grip_Staff_L` for the second hand on the staff, and a held shield, which keeps `Grip_Shield_L` (the Warden's war cry). The tome rides the back of the left hand, so `Grip_Book_L` comes back only once the arms are idle or in locomotion. The right hand keeps `Grip_Staff_R` or `Grip_Weapon_R`.
- **Spell origin.** Each clip's `cast.channelJoint` and `cast.channelPoint` are read with its other marks (`traversal::CastMarks`). They are exposed as `Animation::channel`, and to the browser as the imported unit's `channel` (`{ joint, point }`). Each client hands the point posed on its hand back to the shared presenter (`UnitPresenter::set_channel_origins`, `setChannelOrigins` in the browser, #612). From the next frame, the Lightning and Holy Beams leave from there along the facing, Chain Lightning's first arc starts there, and Drain Life's motes end there. Without a channel point these effects use the chest, as before.
- `Cast_Raise_Wall` is listed (`CasterClips::wall`) but no ability plays it until summoned terrain exists (#293).

A bundle without these clips falls back to what played before: `Spell_Simple_Idle_Loop` held through casts and channels, `Spell_Simple_Shoot` for releases, instants and auto-attacks, and `Spell_Simple_Exit` on an interrupt. Review with `?scenario=arcanist-casts`, `necromancer-casts`, `cleric-casts`, `druid-casts` or `warden-warcry`.

The social and interaction clips (#619, asset-tooling #421) are picked in the shared presenter too (`SocialClips`), from what the projection shows plus what the viewer's own windows are open toward (`UnitPresenter::set_interaction`, `setInteraction` in the browser). Sitting and getting up are the zone's own state (Atlas 5.4.i619, [wire](PROTOCOL.md)). Upper-body clips play over any gait; anything the zone accepts for the unit (a strike, a cast or a blow) ends them at once. Emotes (Atlas 6.6.i745) play on the speaker for every observer the zone sends the emote to, when that player is drawn with the model: `Emote_Bow` takes the whole body only while the player stands, and finishes on the upper body over the gait once it moves, so a pose never holds the legs against the zone's motion. Without the model or the clip, the chat line and the neutral pose remain.

- **Emotes.** A projected `/wave`, `/point`, `/cheer` or `/laugh` plays on its speaker's upper body, the viewer's and other players' alike. `/bow` plays `Emote_Bow` on the whole body only while the unit stands, and is dropped the moment it moves. A pointing viewer turns toward its target.
- **Doors.** A door whose projected state flips plays `Door_Push` when it opens away from the nearest player or NPC within reach, and `Door_Pull` when it opens toward them or closes. The zone projects no opener, so this is the client's reading; a door closing by itself plays nothing. The leaf waits 0.228 s (`buildings::CONTACT_SECONDS`) for the palm.
- **Knocks.** The viewer plays `Door_Knock` on a `NoAnswer` refusal, or when a private home's resident starts getting up while the viewer stands at that door. Other players' knocks are not projected, so they show nothing.
- **Loot.** With the loot window open and the projected corpse within the zone's reach, the viewer turns to it and plays `Loot_Kneel_Enter`, then `Loot_Kneel_Loop`, and `Loot_Kneel_Exit` when the window closes or the claim ends. Other players' loot windows are not projected, so only the viewer kneels.
- **Talk and trade.** An NPC with the viewer's dialogue, quest or vendor window open toward it loops `Talk_Idle_Loop`. A quest accepted or turned in plays `Talk_Gesture_A`, or `Talk_Gesture_B` when its line names a place to go (Scout the Lake, Into Redbrand Hollow), with the NPC turned so its left faces it. A `VendorClosed` or `NotAtNight` refusal `Talk_Gesture_C`. A copper change with a vendor window open plays `Trade_Handover` on both the vendor and the viewer.
- **Bed.** A resident the zone projects asleep (`PostureView::Asleep`, a private-home resident at home at night) plays `Sleep_Bed_Enter` then `Sleep_Bed_Loop`. Only Elden has one: his drawn root eases onto the mattress and turns away from it, and the zone's position stays at the bedside. A knock wakes him through the zone's 1.5 s rise (`Waking`): he plays `Sleep_Bed_Wake`, holding its last frame until the zone walks him off.
- **Sitting.** A sitter the zone projects (`Sitting`) on a seat's body spot plays `Sit_Chair_Enter`, `Sit_Chair_Loop` and, standing up by asking again, `Sit_Chair_Exit`; its drawn feet stand at the seat's `root`. Anywhere else it plays `Sit_Ground_Loop` from `/sit`. Residents sit by routine: Hilda at the inn's table at night, Finn on the market bench by day.
- **Interruptions.** Movement, a blow, a strike, a guard, a stun or death breaks a kneel, a seat or a bed at once, without its exit, and it stays off until its cue goes away, so a looping pose never pins a walking unit. Standing still, moving input can cut an exit once its `standSeconds` has passed.

A bundle without one of these clips shows what played before: the idle, the gait or the talk loop. The Point turn does not apply to other players, whose targets are not projected.

Held items close the hand round them (#503, asset-tooling #285). The bundle's `Grip_*` clips are static finger poses. `imported::Playback` layers the one for each held item over whatever body clip plays, as a `fingers_l` or `fingers_r` layer (`Mask::Fingers`). While a pose has such a layer, only that layer drives that hand's 15 finger and thumb joints, in both clients. This holds even over the clips that key the fingers, such as the strafes, the swims and the sword clips. `Loadout::hands` names what each hand holds:

| Item | Socket | Grip |
| --- | --- | --- |
| Arming sword, blackened dagger, flanged mace | `hand_r.weapon` | `Grip_Weapon_R` |
| The Rogue's second dagger (#603) | `hand_l.weapon` | `Grip_Weapon_L` |
| Heater shield | `hand_l.shield` | `Grip_Shield_L` |
| Tome | `hand_l.shield` | `Grip_Book_L` |
| Bone, crystal and gnarled staffs | `hand_r.staff` | `Grip_Staff_R` |
| The Crossbowmen's crossbow (#607) | `hand_r.crossbow` | `Grip_Crossbow_R` and `Grip_Crossbow_L` (`Grip_Crank_L` while winding) |

Players, the guards, the Redbrands and the marauders all grip this way. Empty hands grip nothing. The Ranger's bow is the one exception: it comes to hand only through the bow clips, which curl their own fingers, so `Grip_Bow_L` never plays. The grips let go over the upper body's blend while the zone projects a climb or a mantle, and stay off until a mantle or let-go clip plays out. A bundle without a grip clip leaves that hand open. Review with `?scenario=grips`: a Warden stands 3 m from a Greyhaven guard, facing him. For the other classes, use `?scenario=action-lab&class=<class>`.

The native `held_items_sit_in_their_gripping_hand_through_the_clips` test checks these holds on the bundle through idle, the jog and each loadout's strikes. The gripped fingers sit within about 3.5 cm of the handle's axis. Each item's long axis leaves the fist on the thumb side. The staff swings bring the second hand onto the shaft.

Gaits keep their feet planted (#804). Each walk, run, sprint, backpedal, side-step and wade plays at the projected ground speed divided by the clip's own `groundSpeedMetersPerSecond`, or `sourceRootSpeedMetersPerSecond` for the side-steps (`imported::gait_rate`). The authored stride is kept (Atlas 6.6.12), so the rate is the legs' cadence, and it is bounded to 0.5–1.5×: a clip whose stride is too short for the speed slides its feet rather than spinning its legs. The player's 6.3 m/s run and side-runs play `Run_Fwd_Loop` and `Run_Strafe_*_Loop` (asset-tooling #746, authored at 6.3 m/s) at 1×; without them the jog and its side-steps stand in. A 2.4 m/s creature walk plays `Walk_Loop` (1.04 m/s) and the 3.9 m/s backpedal `Jog_Bwd_Loop` (1.76 m/s) at 1.5×, sliding. #919 bounded the rate only at 5×, so those gaits, and the jog under the run, played at 2.2–3.6×: legs at double speed. A model whose clips record no ground speed, such as the animals, keeps the earlier fixed pacing.

Heavy running (#1073, asset-tooling #823). A unit carrying a great weapon (`imported::GreatWeapon`: maul, great hammer, great axe, greatsword) runs forward in its full-body carrying run, `TwoHand_Run_Loop` or the greatsword's `TwoHand_Sword_Run_Loop`, instead of the light run and the sprint, and its running strike plays `TwoHand_Run_Strike` (maul, great hammer), `TwoHand_Axe_Run_Strike` or `TwoHand_Sword_Run_Strike`, fitted to the zone's contact like the other running strikes and settling into `TwoHand_Guard_Loop`. A `load.*` chore item at run speed plays `Heavy_Run_Fwd_Loop` on the legs with the upper-body `Carry_Run_Loop` over it in the stride's phase; at walk speed the load keeps `Carry_Walk_Loop`. Light weapons keep `Run_Fwd_Loop`. A Warden holding one of the Outpost smith's great weapons (the two-handed family, Atlas 5.2.i1073) carries it this way: the projected great weapon picks its loadout (`Loadout::holding`), the standing chain plays `TwoHand_Swing_A/B/C` on the whole body, the jumping strike `TwoHand_Jump_Strike`, a drawn great weapon stands in `TwoHand_Idle_Loop` and a sheathed one rides across the back on `back.stowed` (`imported::stow_socket`). Changing the weapon mode plays `TwoHand_Draw` or `TwoHand_Sheathe` on the upper body, the weapon changing sockets at the clip's `ready.swapSeconds`; a strike or cast cuts it short. Other families still swap sockets at once. Residents walk with their loads, so the loaded heavy run waits for players carrying loads (#1077).

### Hold and gait inventory (#804)

Measured on the male Ranger bundle by posing the clips in the native client (13 samples per clip):

| Defect | State | Cause | Owner |
| --- | --- | --- | --- |
| Feet slid about 2.4× at the 6.3 m/s run and 1.7× at walking speeds. Side-steps slid a further 25%. | Any gait | The playback rates used fixed guesses (5 m/s run, 1.8 m/s walk), clamped to 1.5–1.6×. The side-steps used the forward clips' speeds. | mmorpg presentation, fixed here |
| The 6.3 m/s run played the jog at 3.6× and the side-steps at 4.5×, a hurried cadence. | Running and strafing | The source gaits' strides are short for the game's speed: about 0.8 m per jog step and 0.35 m per side-step. | fixed: asset-tooling #746 runs at 6.3 m/s, played here |
| The blade passes within the torso. | `Sword_Cleave` at 0.41 s | Clip pose | asset-tooling clip |
| The shaft passes within the torso. | `Staff_Strike_A` at 0.41 s, `Staff_Strike_B` at 0.29 s | Clip pose | asset-tooling clip |
| The mace's grip end passes within the torso. | `Mace_Swing_B` at 0.12 s | Clip pose | asset-tooling clip |
| The tome stays on the left hand while that hand grips the staff, so the two overlap. | Arcanist staff swing | No stowed socket for the tome | asset-tooling socket, then presentation |
| `hand_l.carry` is not the mirror of `hand_r.carry`: its rotation's components are permuted. This affects both figures. The socket is unused. | Not shown in game | Socket data | asset-tooling sockets |
| The female figure uses the male's ground speeds. Her jog is 10% slower at the same rate. | Female gaits | Motions are kept per model kind, not per figure | mmorpg presentation (follow-up) |
| No two-handed weapon or tool is held in game, although the bundle has their `grip.offhand` frames and items. | — | Not wired | mmorpg content |

The sword, dagger, mace, shield and staff holds measure as correct: knuckles are 2.2–2.9 cm off the handle, and the staff grip's index finger 4.8 cm. Every item points to the thumb side. Both clients place an item at its socket times the inverse of its grip frame. Every grip frame is identity, so the browser and native placements agree.

- **Movement-state strikes (#885).** A player's basic strike plays its weapon family's clip when it begins (`StrikeBegan`), started so the clip's authored contact meets the zone's contact tick: `<Family>_Run_Strike` and `<Family>_Jump_Strike` (whole body, asset-tooling #709) for running and jumping strikes, and the chain's first, second and finisher (`Mace_Swing_A/B/C`, `Staff_Strike_A/B/C`, `Spear_Thrust_A` twice then `Spear_Thrust_B`, the dagger's stab, slash and `Dagger_Sinister`, the sword's mid slashes and `Sword_Attack`; `Unarmed_Jab/Cross/Hook` and `Bow_Bash_A` twice then `Bow_Bash_B` from asset-tooling #711). Until a bundle carries them, the existing clips stand in (`imported::melee_clips`), on the upper body over the legs' run or jump. A unit that is hit flinches with `Hit_Light_L`/`Hit_Light_R` in turn and `Hit_Heavy_Front` for a critical hit, and falls with one of `Death_Back`, `Death_Fwd` and `Death_Spin`, when the bundle has them; otherwise `Hit_Chest`, `Hit_Head` and `Death01` as before.
- **Combat feel (#900).** A strike's wind-up is fitted to the zone's contact tick (`imported::Fit`): the clip's `strike.contactSeconds` (asset-tooling #741) shows exactly on that tick, the wind-up played at 0.6–1.75× its authored pace and the follow-through at authored speed; a jumping strike holds its `landSeconds` frame until the unit touches down. The sword's chain plays `Sword_Regular_A/B/C`, and those, `TwoHand_Swing_A/B/C`, `Spear_Thrust_A/B`, `Mace_Swing_A/B/C`, `Unarmed_Jab/Cross/Hook`, `Staff_Strike_A/B/C`, the dagger's stab, slash and `Dagger_Sinister` and `Bow_Bash_A/B` drive the whole skeleton while the unit stands (`imported::FULL_BODY_STRIKES`, #1378), as the zone's slash is measured on the whole clip. A player holds the weapon of the family it strikes with (`Loadout::holding`, #1378): its class's own when that is the family's, otherwise the family's (the Warden's shield kept beside a mace, the Ranger's bow and quiver kept on its back beside a sword, daggers or spear and in hand only through a shot), and the Ranger's bash swings its longbow. Running and jumping strikes settle into the family guard (`Sword_Idle`, `Spear_Guard_Loop`, `Mace_Guard_Loop`, …) for 0.45 s, on the whole body on the ground and over the gait's legs on the move, instead of `Jump_Land`. A confirmed blow from a swing holds the attacker's and victim's clips for 50–90 ms by weapon weight at a tenth of their pace, kicks the viewer's camera and pushes the victim's drawn body back (`units::contact`); a strike's `footPlants` hold the drawn root still within 0.3 m, and footwork blends in and out faster at speed. All of it is presentation only and off under reduced motion.

## Native

The native client reads the same published files; there is no separate preparation step (#866):

```sh
scripts/fetch-bundles.sh
cargo run -p mmorpg-client --locked
```

`build.rs` embeds every entry of both figures' and the equipment's downloads, with the original sockets, appearance and clip descriptors; it performs no downloads. At import, `presentation/skinned/packed.rs` decodes the `EXT_meshopt_compression` buffer views with meshoptimizer's own decoder (the `meshopt` crate) and turns `KHR_mesh_quantization` attributes and animation outputs into floats, and the KTX2 textures are transcoded by the pure-Rust `basisu` transcoder, as for every other kit; each entry then becomes one GLB for the standard `gltf` importer. The shared animation library is decoded once per figure, its targets map to character joints by name, and the existing native pose/skinning path draws them.

The native client draws the named residents and the humanoid enemies on the Ranger in the same shared presets and seeded variations as the browser, so a guard or bandit is the same man in both clients. It uses the outfit variant, armour less `hiddenArmor`, beards and hair in the preset's tint, headwear, faction colour, skin tone and height. It bakes the face, age and build morph targets into each look once (the face on `face.nodes`; age and build on the figure, plates, beards, hair and headwear, each mesh taking the targets it has), and the class starter outfits wear their preset's face. The painted head skin is sampled at the head's vertices, as every native texture is, so fine wrinkles show less than in the browser. If a preset’s entries are missing, the client reports the bundle files it needs and keeps the units hidden.

The processing contract and producer commands are documented in [asset-tooling's release-download guide](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/release-downloads.md). Acquisition, runtime presentation and gameplay remain separate owners.
