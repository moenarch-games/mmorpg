#!/usr/bin/env python3
"""The one collision generator for Greyhaven's world structures (#683, owner decision 2026-11-29).

The art is the only collision source: everything here is read from what the clients draw, and
the zone reads only the committed output, so a new art release changes no collision until this
is rerun and its diff reviewed (TECH-008/TECH-009). It writes the following files under
`crates/mmorpg-greyhaven/content/collision/`:

- `kit-rooms.json`: the walk-in kits' descriptor solids and a hull of each detachable
  roof. The same pass emits the room volumes and placements for both clients in
  `content/greyhaven/kit-rooms.json`.
- `greyhaven-dressing.json`: each world dressing placement (`content/greyhaven/dressing/*.json`)
  that names a `collider` collides as its kit asset's `collisionMesh` (a closed, outward-wound
  triangle mesh in metres in the asset's frame; or, for a kit that declares only
  `collisionProxies` boxes, its solid boxes as one such mesh), scaled by the placement's `scale`
  (thousandths per axis), turned by its `yaw` (65 536 per turn about +Y) and placed at its
  `position`. A solid box named `ramp…` is the wedge inside it (`wedge`): the footbridge's
  sloped ends. The placements that share a collider are one mesh at the first one's position:
  a fence's modules, the brook sink's limestone.
- `outpost-buildings.json`: each Outpost kit composition (house, smithy, farmhouse;
  `outpost-buildings.json` here) as its modules' `collisionProxies`, turned by each module's
  quarter turns into the composition's frame (origin at the footprint's floor centre, door in
  the +Z wall). Each part says whether it lies within the footprint (`body`), outside it
  (`outside`: corners, chimney, verges) or is the door (`door`); the zone places the parts at
  every building's frame (`mmorpg_greyhaven::greyhaven_vale::kit_buildings`).
- `settlement-props.json`: each `settlement.props` asset's solid proxies, one closed part each in
  its own frame, which the zone places where its content stands the props: the villages'
  clutter, the market square, the walk-in houses' furniture and the Outpost layout's lamps and
  signposts (`mmorpg_greyhaven::greyhaven_vale::settlement_props`).
- `kit-props.json` (#2118): the same of the kits whose assets a zone's sites place by name:
  camps, stockades, dens, veins, finds and old stones (`mmorpg_greyhaven::site`).
- `structures.json`: the structures no kit declares collision for collide as the convex hulls of
  the objects they draw. The authored fort bundle's objects (`web/public/authored/greyhaven-fort`:
  the Outpost's keep, palisade, towers and gates, Millbrook's barn and windmill, the brook mill,
  the Hollow camp) go to the body whose region in `content/greyhaven/fort-bodies.json` holds
  their centre; the procedural models' parts (`mmorpg-presentation`'s `export-structure-parts`
  example: keeps, barns, windmills, wells, tents, campfires, palisades, gate posts, gravestones,
  ruins, mine entrances, docks, placed cliff rock and the village brook's crossing) to their
  prop's collider, and a climbing aid or a ramp (ladders, ropes, the mill's and the dock's ramps)
  as one hull of everything it draws, a ladder or a rope with its grip; the walk-in inn's and
  Elden's house's roofs (their bundles' `roof` entries and ceiling boards) are one hull each in
  the building's frame, their walls and furniture their descriptors' collision boxes and their
  door leaf its descriptor's closed and open boxes, which the zone places.

Climbability is the asset's property (rock, timber, ladder, rope or sheer; sheer by default),
which a placement's `grip` can set: a kit asset that declares a climbing grip (`climb.grip`, or a
`ladder` proxy) climbs so, `asset-grips.json` names the grips of assets whose descriptors do not
declare one yet, and a placement's `grip` overrides both. A procedural ladder or rope climbs as
one. A generated collider that climbs carries its `grip`; the zone's climbing reads only these.
Buildings, towers and palisades are sheer.

Run after `scripts/fetch-bundles.sh`, from anywhere, with the standard library and cargo:

    python3 content/greyhaven/authoring/collision.py

or, for the props in their own frames alone, with `--props`.

A terrain candidate's added dressing (#1598) collides the same way, into the candidate's own
folder instead of the committed files:

    python3 content/greyhaven/authoring/collision.py --candidate DIR   # DIR/dressing.json -> DIR/collision.json
"""
import hashlib
import json
import math
import pathlib
import struct
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[3]
AUTHORING = ROOT / 'content/greyhaven/authoring'
DRESSING = ROOT / 'content/greyhaven/dressing'
OUT = ROOT / 'crates/mmorpg-greyhaven/content/collision'
# Each kit by its asset-key prefix: the fetched bundle and its descriptor attachment.
KITS = {
    'crag.kit.': (ROOT / 'web/public/scenery/crag.kit', 'crag-descriptor'),
    'wolf-den.kit.': (ROOT / 'web/public/kits/wolf-den.kit', 'wolf-den-descriptor'),
    'gatherables.kit.': (ROOT / 'web/public/kits/gatherables.kit', 'gatherables-descriptor'),
    'settlement.props.': (ROOT / 'web/public/kits/settlement.props', 'settlement-descriptor'),
    'discoveries.kit.': (ROOT / 'web/public/kits/discoveries.kit', 'discoveries-descriptor'),
    'sandstone.kit.': (ROOT / 'web/public/buildings/sandstone.kit', 'sandstone-descriptor'),
    'shrine.kit.': (ROOT / 'web/public/kits/shrine.kit', 'shrine-descriptor'),
    'limestone-rocks.kit.': (ROOT / 'web/public/scenery/limestone-rocks.kit',
                             'limestone-rocks-descriptor'),
    'climbing.kit.': (ROOT / 'web/public/kits/climbing.kit', 'climbing-descriptor'),
    # Placed only by a terrain candidate under review so far (#1598, `--candidate`).
    'greyhaven-masonry.kit.': (ROOT / 'web/public/kits/greyhaven-masonry.kit',
                               'greyhaven-masonry-descriptor'),
    # The Wolfrun ruins' stone (#1693).
    'monuments.kit.': (ROOT / 'web/public/kits/monuments.kit', 'monuments-descriptor'),
    # The ruins' hero trees' trunks and mossy boulders (#1706).
    'greyhaven-old-growth.kit.': (ROOT / 'web/public/scenery/greyhaven-old-growth.kit',
                                  'greyhaven-old-growth-descriptor'),
    # The cathedral forests' trunks and fallen wood (#1302).
    'greyhaven-pines.kit.': (ROOT / 'web/public/scenery/greyhaven-pines.kit',
                             'greyhaven-pines-descriptor'),
    'greyhaven-deadwood.kit.': (ROOT / 'web/public/scenery/greyhaven-deadwood.kit',
                                'greyhaven-deadwood-descriptor'),
    # Placed only by a zone's sites (`kit_props`).
    'greyhaven-workings.kit.': (ROOT / 'web/public/kits/greyhaven-workings.kit',
                                'greyhaven-workings-descriptor'),
}
# The procedural models walked as a whole: one hull of all they draw.
WHOLE = ('Ramp',)
OUTPOST_KIT = (ROOT / 'web/public/buildings/outpost.kit', 'outpost-descriptor')
FORT = ROOT / 'web/public/authored/greyhaven-fort'
# The walk-in buildings whose roofs are generated: bundle directory and the entries that close
# the room's top, its roof and ceiling (both hidden from a viewer indoors, both solid).
WALK_IN = {
    'greyhaven.inn': ('greyhaven.inn.roof', 'greyhaven.inn.ceiling'),
    'greyhaven.marshal-house': ('greyhaven.marshal-house.roof', 'greyhaven.marshal-house.ceiling'),
}
UNITS_PER_METRE = 100
GRIPS = ('rock', 'timber', 'ladder', 'rope', 'sheer')
# The authored fort's materials whose objects are decoration, not structure: glass, recesses,
# hanging cloth, heraldry, rope, ironmongery and foliage.
DECORATION = ('fern', 'hemp', 'glass', 'recess', 'linen', 'heraldry', 'binding', 'iron')
# A drawn object thinner than this on any axis (3 cm) is a decal on a surface, not a solid.
THIN = 3
# A detail attached to a body (a buttress, a jamb, a brace) still belongs to it this far out.
MARGIN = 50
# Relief: a piece thinner than this (25 cm) within this of a mass at least `MASS` (1 m) thick.
RELIEF = 25
MASS = 100
# A procedural part's foot sinks this far (0.3 m) into the ground, so no gap opens under a wall
# where the presentation's surface stands above the zone's terrain.
FOOTING = 30


def units(metres):
    # Half away from zero, the same on every platform.
    scaled = metres * UNITS_PER_METRE
    return int(math.floor(scaled + 0.5)) if scaled >= 0 else -int(math.floor(-scaled + 0.5))


def descriptor(bundle, name):
    manifest = json.loads((bundle / 'manifest.json').read_text())
    for asset in manifest['assets']:
        for attachment in asset.get('attachments', []):
            if attachment.get('name') == name:
                data = (bundle / attachment['path']).read_bytes()
                return json.loads(data), hashlib.sha256(data).hexdigest()
    raise SystemExit(f'{bundle} attaches no {name}; run scripts/fetch-bundles.sh')


def release(bundle):
    """The bundle's export identity, from its release's `export.ref.json`."""
    path = bundle / 'export.ref.json'
    return json.loads(path.read_text())['sha256'] if path.exists() else None


# A wedge's six corners (`wedge`) and its outward faces: the foot's two corners on the floor at
# the far end, the two at the near end on the floor and the two at the top of the near end.
WEDGE = [(0, 3, 2), (0, 1, 3), (0, 5, 1), (0, 4, 5), (2, 5, 4), (2, 3, 5), (0, 2, 4), (1, 5, 3)]


def wedge(centre, size):
    """The wedge inside a `ramp` box (#683): it rises toward the asset's origin along the
    horizontal axis the box is offset furthest on, from the box's floor at its far end to its top
    at its near end, as a footbridge's or a coop's ramp is drawn. Corners in `WEDGE` order,
    wound outward whichever way it rises."""
    (cx, cy, cz), (sx, sy, sz) = centre, size
    along_x = abs(cx) > abs(cz)
    # The far end (the foot) and the near end (the top), along the axis; across it, both sides.
    offset = cx if along_x else cz
    half_along, half_across = (sx, sz) if along_x else (sz, sx)
    half_along, half_across = half_along / 2, half_across / 2
    far = offset + (half_along if offset >= 0 else -half_along)
    near = offset - (half_along if offset >= 0 else -half_along)
    across = cz if along_x else cx
    low, high = cy - sy / 2, cy + sy / 2

    def point(a, b, y):
        return [a, y, b] if along_x else [b, y, a]

    corners = [point(far, across - half_across, low), point(far, across + half_across, low),
               point(near, across - half_across, low), point(near, across + half_across, low),
               point(near, across - half_across, high), point(near, across + half_across, high)]
    # `WEDGE` winds outward for a wedge rising toward -X with its sides at -Z then +Z; each
    # mirror (the other direction, or along Z) reverses it.
    mirrored = (far < near) != (not along_x)
    return corners if not mirrored else [corners[i] for i in (1, 0, 3, 2, 5, 4)]


def boxes_mesh(proxies, gables=False):
    """A kit's solid `collisionProxies` boxes (the wolf den's, #963), with the walkable decks and
    ladders of the discoveries kit (#913), as one closed, outward-wound triangle mesh in the
    asset's frame. A placed door never opens, so its `dynamic-door` leaf is solid; a `roof` box
    (the sandstone kit's) is the gable prism inside it, its ridge along X at the box's top; a
    solid box named `ramp…` is the wedge inside it (`wedge`). With
    `gables` (the Outpost kit's, #683), a solid box named `gable` is the triangular wall inside
    it, its apex at the middle of the box's top, as the module is drawn."""
    vertices, triangles = [], []
    # Each face's corners counter-clockwise seen from outside, as bit masks of (x, y, z).
    faces = [(0, 2, 6, 4), (1, 5, 7, 3), (0, 4, 5, 1), (2, 3, 7, 6), (0, 1, 3, 2), (4, 6, 7, 5)]
    # The prism's eaves (-Z, +Z) and ridge at each end, -X then +X, and its outward faces.
    prism = [(0, 1, 2), (3, 5, 4), (0, 3, 4), (0, 4, 1), (1, 4, 5), (1, 5, 2), (2, 5, 3), (2, 3, 0)]
    # A gable's foot corners (-X, +X) and apex at each face, -Z then +Z, and its outward faces.
    gable = [(0, 2, 1), (3, 4, 5), (0, 1, 4), (0, 4, 3), (1, 2, 5), (1, 5, 4), (2, 0, 3), (2, 3, 5)]
    # A flight of steps (asset-tooling's greyhaven-masonry) collides as its `tread…` boxes,
    # treads and risers: characters step up and down them (#1640).
    for proxy in proxies:
        if proxy.get('tag') == 'solid' and str(proxy.get('name', '')).startswith('ramp'):
            base = len(vertices)
            vertices += wedge(proxy['center'], proxy['size'])
            triangles += [[base + a, base + b, base + c] for a, b, c in WEDGE]
            continue
        if gables and proxy.get('tag') == 'solid' and proxy.get('name') == 'gable':
            base = len(vertices)
            (cx, cy, cz), (sx, sy, sz) = proxy['center'], proxy['size']
            for z in (cz - sz / 2, cz + sz / 2):
                vertices += [[cx - sx / 2, cy - sy / 2, z], [cx + sx / 2, cy - sy / 2, z],
                             [cx, cy + sy / 2, z]]
            triangles += [[base + a, base + b, base + c] for a, b, c in gable]
            continue
        if proxy.get('tag') == 'roof':
            base = len(vertices)
            (cx, cy, cz), (sx, sy, sz) = proxy['center'], proxy['size']
            for x in (cx - sx / 2, cx + sx / 2):
                vertices += [[x, cy - sy / 2, cz - sz / 2], [x, cy - sy / 2, cz + sz / 2],
                             [x, cy + sy / 2, cz]]
            triangles += [[base + a, base + b, base + c] for a, b, c in prism]
            continue
        if proxy.get('tag') not in ('solid', 'walkable', 'ladder', 'dynamic-door'):
            continue
        base = len(vertices)
        for corner in range(8):
            vertices.append([c + (s / 2 if corner >> (2 - axis) & 1 else -s / 2)
                             for axis, (c, s) in enumerate(zip(proxy['center'], proxy['size']))])
        for a, b, c, d in faces:
            triangles += [[base + a, base + b, base + c], [base + a, base + c, base + d]]
    return {'shape': 'triangle-mesh', 'vertices': vertices, 'triangles': triangles}


def asset_grip(entry):
    """The climbing grip a kit asset declares: its `climb.grip`, or `ladder` for an asset with a
    `ladder` proxy (the discoveries kit's lookout ladder, #913)."""
    grip = (entry.get('climb') or {}).get('grip')
    if grip in GRIPS:
        return grip
    if any(proxy.get('tag') == 'ladder' for proxy in entry.get('collisionProxies', [])):
        return 'ladder'
    return None


def entries(value):
    """Every object with a `key`, wherever the descriptor lists it, a parent before its children."""
    if isinstance(value, dict):
        if isinstance(value.get('key'), str):
            yield value
        value = value.values()
    elif not isinstance(value, list):
        return
    for child in value:
        yield from entries(child)


def kit_assets(value):
    """Every entry with a `collisionMesh`, or else `collisionProxies` boxes, by key, with the grip
    it declares."""
    found = {}
    for entry in entries(value):
        if isinstance(entry.get('collisionMesh'), dict):
            found[entry['key']] = (entry['collisionMesh'], asset_grip(entry))
        elif isinstance(entry.get('collisionProxies'), list):
            found[entry['key']] = (boxes_mesh(entry['collisionProxies']), asset_grip(entry))
    return found


def header(generated, sources):
    return ['{', f'"generator":"content/greyhaven/authoring/collision.py","generated":"{generated}",',
            f'"sources":{json.dumps(sources, sort_keys=True, separators=(",", ":"))},']


def lines_of(items):
    """One item per line, so a review diff shows which one changed."""
    return [json.dumps(item, separators=(',', ':')) + (',' if i + 1 < len(items) else '')
            for i, item in enumerate(items)]


# --- The world dressing -------------------------------------------------------------------------

def kit_rooms():
    """Emit the camera volumes and the solid body and roof in the same placement frame.
    A kit room's roof is a separate, hideable draw. Its hull still closes the room."""
    rooms = json.loads((AUTHORING / 'kit-rooms.json').read_text())['placements']
    sources, assets, roofs = {}, {}, {}
    placements, occupied = [], set()
    for room in rooms:
        key, collider = room['asset'], room['collider']
        if room['quarters'] not in range(4) or collider in occupied:
            raise SystemExit(f'{room["id"]}: invalid turn or duplicate collider')
        occupied.add(collider)
        prefix = next(p for p in KITS if key.startswith(p))
        if key not in assets:
            directory, name = KITS[prefix]
            kit, digest = descriptor(directory, name)
            sources[name] = digest
            body = next(a for a in kit['assets'] if a['key'] == key)
            assets[key] = {field: body[field] for field in ('key', 'interior', 'collisionProxies')}
            roof = prefix + body['interior']['roof']
            manifest = json.loads((directory / 'manifest.json').read_text())
            entry = next(a for a in manifest['assets'] if a['key'] == roof
                         and a['path'].endswith('/default.gltf'))
            sources[roof] = entry['sha256']
            vertices, triangles = hull(tuple(units(c) for c in point)
                                       for _, positions, _ in gltf_primitives(directory / entry['path'])
                                       for point in positions)
            roofs[roof] = {'shape': 'triangle-mesh', 'triangles': triangles,
                           'vertices': [[c / 100 for c in vertex] for vertex in vertices]}
        for asset in (key, prefix + assets[key]['interior']['roof']):
            placements.append(dict(room, asset=asset, yaw=room['quarters'] * 16384,
                                   scale=[1000] * 3, grip='sheer'))
    lines = header('kit-rooms', sources) + ['"assets":['] + lines_of(list(assets.values()))
    lines += ['], "placements":['] + lines_of(rooms) + [']', '}']
    (DRESSING.parent / 'kit-rooms.json').write_text('\n'.join(lines) + '\n')
    write_dressing(placements, OUT / 'kit-rooms.json', roofs, sources)


def dressing():
    placements = []
    for path in sorted(DRESSING.glob('*.json')):
        placements += json.loads(path.read_text())['placements']
    write_dressing(placements, OUT / 'greyhaven-dressing.json')


def candidate_dressing(folder):
    """A terrain candidate's added dressing (#1598): `folder`/dressing.json's placements collide
    as their art, written to `folder`/collision.json, which a candidate build reads beside its
    `candidate.bin` (docs/TERRAIN_CANDIDATE.md). The same generator as the committed dressing's."""
    folder = pathlib.Path(folder)
    placements = json.loads((folder / 'dressing.json').read_text())['placements']
    write_dressing(placements, folder / 'collision.json')


def write_dressing(placements, path, roofs=None, extra_sources=None):
    kits, sources = {}, dict(extra_sources or {})
    asset_grips = json.loads((AUTHORING / 'asset-grips.json').read_text())['grips']
    meshes = {}
    for placement in placements:
        asset, collider = placement['asset'], placement.get('collider')
        if collider is None:
            continue
        prefix = next((p for p in KITS if asset.startswith(p)), None)
        if prefix is None:
            raise SystemExit(f'{placement["id"]}: no kit draws {asset}')
        if prefix not in kits:
            bundle, name = KITS[prefix]
            value, digest = descriptor(bundle, name)
            kits[prefix] = kit_assets(value)
            sources[name] = {'descriptor': digest, 'bundle': release(bundle)}
        mesh, declared = kits[prefix].get(asset, (None, None))
        if roofs and asset in roofs:
            mesh = roofs[asset]
        grip = placement.get('grip', asset_grips.get(asset, declared))
        if grip is not None and grip not in GRIPS:
            raise SystemExit(f'{placement["id"]}: unknown grip {grip!r}')
        if mesh is None or mesh.get('shape') != 'triangle-mesh':
            raise SystemExit(f'{placement["id"]}: {asset} has no triangle collisionMesh')
        generated = meshes.get(collider)
        if generated is None:
            generated = {'id': collider, 'position': placement['position'], 'vertices': [],
                         'triangles': []}
            # A sheer placement says so for review; the zone climbs only the other grips.
            if grip is not None:
                generated['grip'] = grip
            meshes[collider] = generated
        elif generated.get('grip') != grip:
            raise SystemExit(f'{placement["id"]}: collider {collider} climbs two ways')
        # A placement sharing its collider with an earlier one joins that one's mesh.
        offset = [p - o for p, o in zip(placement['position'], generated['position'])]
        sx, sy, sz = (s / 1000 for s in placement['scale'])
        turn = placement['yaw'] / 65536 * math.tau
        c, s = math.cos(turn), math.sin(turn)
        # A lean after the turn (`Placed::frame`, #1693): about the asset's X, then its Z.
        pitch, roll = (t / 65536 * math.tau for t in placement.get('tilt', (0, 0)))
        cp, sp, cr, sr = math.cos(pitch), math.sin(pitch), math.cos(roll), math.sin(roll)
        base = len(generated['vertices'])
        for x, y, z in mesh['vertices']:
            x, y, z = x * sx, y * sy, z * sz
            # mmorpg_presentation::geometry::rz, then rx; level placements pass unchanged.
            x, y = cr * x - sr * y, sr * x + cr * y
            y, z = cp * y - sp * z, sp * y + cp * z
            # mmorpg_presentation::geometry::ry: +Z turns toward +X.
            generated['vertices'].append([units(c * x + s * z) + offset[0], units(y) + offset[1],
                                          units(-s * x + c * z) + offset[2]])
        generated['triangles'] += [[base + i for i in t] for t in mesh['triangles']]
    meshes = [meshes[id] for id in sorted(meshes)]
    lines = header('dressing', sources) + ['"meshes":[']
    lines += lines_of(meshes)
    lines += [']', '}']
    path.write_text('\n'.join(lines) + '\n')
    shown = path.relative_to(ROOT) if path.is_relative_to(ROOT) else path
    print(f'{len(meshes)} dressing meshes into {shown}')


# --- The Outpost kit's buildings ----------------------------------------------------------------

def turn(x, z, quarters):
    """A quarter-turned point: +Z turns toward +X (`mmorpg_presentation::geometry::ry`)."""
    for _ in range(quarters % 4):
        x, z = z, -x
    return x, z


def outpost_buildings():
    bundle, name = OUTPOST_KIT
    kit, digest = descriptor(bundle, name)
    sources = {name: {'descriptor': digest, 'bundle': release(bundle)}}
    assets = {asset['key']: asset for asset in kit['assets']}
    templates = json.loads((AUTHORING / 'outpost-buildings.json').read_text())['templates']
    lines = header('outpost-buildings', sources) + ['"templates":{']
    for t, (template, modules) in enumerate(sorted(templates.items())):
        footprint = kit['compositions'][template]['footprint']
        half = [units(footprint['width'] / 2), units(footprint['depth'] / 2)]
        parts = []
        for module in modules:
            # A material variant (`outpost.kit.roof/slate`) collides as its module.
            key = module['asset'].split('/')[0]
            asset = assets.get(key)
            if asset is None:
                raise SystemExit(f'{template}/{module["id"]}: the kit has no {key}')
            mesh = boxes_mesh(asset['collisionProxies'], gables=True)
            if not mesh['triangles']:
                continue
            [mx, my, mz] = module['position']
            vertices = []
            for x, y, z in mesh['vertices']:
                x, z = turn(units(x), units(z), module['quarters'])
                vertices.append([mx + x, my + units(y), mz + z])
            if asset['role'] == 'door':
                part = 'door'
            elif any(abs(x) > half[0] or abs(z) > half[1] for x, _, z in vertices):
                part = 'outside'
            else:
                part = 'body'
            parts.append({'module': module['id'], 'part': part, 'vertices': vertices,
                          'triangles': mesh['triangles']})
        lines.append(f'"{template}":{{"half":{json.dumps(half, separators=(",", ":"))},"parts":[')
        lines += lines_of(parts)
        lines.append(']}' + (',' if t + 1 < len(templates) else ''))
    lines += ['}', '}']
    path = OUT / 'outpost-buildings.json'
    path.write_text('\n'.join(lines) + '\n')
    print(f'{len(templates)} compositions into {path.relative_to(ROOT)}')


# --- The settlement props the zone places -------------------------------------------------------

def settlement_props():
    """Each `settlement.props` asset's solid proxies, one closed part each in its own frame (feet
    at y = 0, front toward +Z) in units, in the descriptor's order. The zone places them where
    its own content puts the props: the villages' clutter, the market square and the walk-in
    houses' furniture (`mmorpg_greyhaven::greyhaven_vale::settlement_props`). A paper-thin proxy (a
    rug's) is walked over and collides not at all."""
    write_props('settlement-props', ['settlement.props.'])


# The kits whose assets a site's data places (#2118): camps and stockades, dens, veins, finds
# and old stones.
SITE_KITS = ['greyhaven-workings.kit.', 'discoveries.kit.', 'gatherables.kit.', 'monuments.kit.',
             'wolf-den.kit.']


def kit_props():
    """The same of the kits in SITE_KITS, for the sites a zone's data describes
    (`mmorpg_greyhaven::site`). An asset with a `collisionMesh` is that one part."""
    write_props('kit-props', SITE_KITS)


def write_props(generated, prefixes):
    sources, assets = {}, {}
    for prefix in prefixes:
        bundle, name = KITS[prefix]
        kit, digest = descriptor(bundle, name)
        sources[name] = {'descriptor': digest, 'bundle': release(bundle)}
        assets.update((entry['key'], entry) for entry in entries(kit)
                      if isinstance(entry.get('collisionMesh'), dict)
                      or isinstance(entry.get('collisionProxies'), list))
    lines = header(generated, sources) + ['"assets":{']
    for a, (key, entry) in enumerate(sorted(assets.items())):
        if isinstance(entry.get('collisionMesh'), dict):
            solids = [('solid', entry['collisionMesh'])]
        else:
            solids = [(proxy.get('name', ''), boxes_mesh([proxy]))
                      for proxy in entry['collisionProxies'] if proxy.get('tag') == 'solid']
        parts = []
        for part, mesh in solids:
            vertices = [[units(c) for c in v] for v in mesh['vertices']]
            if thin(vertices):
                continue
            parts.append({'name': part, 'vertices': vertices, 'triangles': mesh['triangles']})
        lines.append(f'"{key}":[')
        lines += lines_of(parts)
        lines.append(']' + (',' if a + 1 < len(assets) else ''))
    lines += ['}', '}']
    path = OUT / f'{generated}.json'
    path.write_text('\n'.join(lines) + '\n')
    print(f'{len(assets)} props into {path.relative_to(ROOT)}')


# --- Convex hulls of drawn objects --------------------------------------------------------------

def sub(a, b):
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def side(a, b, c, p):
    """Positive when `p` lies outside the face (a, b, c), counter-clockwise from outside."""
    return dot(cross(sub(b, a), sub(c, a)), sub(p, a))


def hull(points):
    """The convex hull of integer points as (vertices, outward-wound triangles), exactly; `None`
    for points with no volume."""
    points = sorted(set(points))
    if len(points) < 4:
        return None
    a = points[0]
    b = max(points, key=lambda p: dot(sub(p, a), sub(p, a)))
    c = max(points, key=lambda p: dot(cross(sub(b, a), sub(p, a)), cross(sub(b, a), sub(p, a))))
    if cross(sub(b, a), sub(c, a)) == (0, 0, 0):
        return None
    d = max(points, key=lambda p: abs(side(a, b, c, p)))
    if side(a, b, c, d) == 0:
        return None
    if side(a, b, c, d) > 0:
        b, c = c, b
    faces = {(a, b, c), (a, c, d), (a, d, b), (b, d, c)}
    for p in points:
        visible = [f for f in faces if side(*f, p) > 0]
        if not visible:
            continue
        edges = {(f[i], f[(i + 1) % 3]) for f in visible for i in range(3)}
        for f in visible:
            faces.discard(f)
        for u, v in edges:
            if (v, u) not in edges:
                faces.add((u, v, p))
    vertices = sorted({v for f in faces for v in f})
    index = {v: i for i, v in enumerate(vertices)}
    # A stable order: each face from its smallest vertex, faces sorted.
    triangles = []
    for f in faces:
        i = min(range(3), key=lambda k: index[f[k]])
        triangles.append([index[f[(i + k) % 3]] for k in range(3)])
    return [list(v) for v in vertices], sorted(triangles)


def thin(vertices):
    return any(max(v[axis] for v in vertices) - min(v[axis] for v in vertices) < THIN
               for axis in range(3))


def extents(vertices):
    return ([min(v[axis] for v in vertices) for axis in range(3)],
            [max(v[axis] for v in vertices) for axis in range(3)])


def masses(hulls):
    """A body's hulls without the relief on its masses: a piece thinner than `RELIEF` that stands
    within `RELIEF` of a mass (a hull at least `MASS` thick every way: a wall, a hall, a tower's
    base) is a post, beam, jamb or sill on its face. It is drawn, but it adds no collision of its
    own, so whoever walks along the face slides along it rather than catching on every timber."""
    bounds = [extents(shape[0]) for shape in hulls]
    solid = [(low, high) for low, high in bounds
             if min(high[axis] - low[axis] for axis in range(3)) >= MASS]

    def relief(low, high):
        return min(high[axis] - low[axis] for axis in range(3)) < RELIEF and any(
            all(m_low[axis] - RELIEF <= low[axis] and high[axis] <= m_high[axis] + RELIEF
                for axis in range(3))
            for m_low, m_high in solid)

    return [shape for shape, (low, high) in zip(hulls, bounds) if not relief(low, high)]


def merge(hulls):
    """Hulls as one mesh: their closed shells side by side."""
    vertices, triangles = [], []
    for hull_vertices, hull_triangles in masses(hulls):
        base = len(vertices)
        vertices += hull_vertices
        triangles += [[base + i for i in t] for t in hull_triangles]
    return vertices, triangles


def gltf_primitives(path):
    """Each primitive of a glTF's meshes as (material name, positions in metres, triangles)."""
    gltf = json.loads(path.read_text())
    buffers = [(path.parent / buffer['uri']).read_bytes() for buffer in gltf['buffers']]
    for node in gltf['nodes']:
        if any(key in node for key in ('matrix', 'translation', 'rotation', 'scale', 'children')):
            raise SystemExit(f'{path}: a transformed node is not supported')

    def read(accessor_index, width):
        accessor = gltf['accessors'][accessor_index]
        view = gltf['bufferViews'][accessor['bufferView']]
        data = buffers[view['buffer']]
        offset = view.get('byteOffset', 0) + accessor.get('byteOffset', 0)
        code, size = {5126: ('f', 4), 5123: ('H', 2), 5125: ('I', 4)}[accessor['componentType']]
        stride = view.get('byteStride', size * width)
        return [struct.unpack_from(f'<{width}{code}', data, offset + i * stride)
                for i in range(accessor['count'])]

    for mesh in gltf['meshes']:
        for primitive in mesh['primitives']:
            material = gltf['materials'][primitive['material']]['name'] \
                if 'material' in primitive else ''
            positions = read(primitive['attributes']['POSITION'], 3)
            indices = [i for (i,) in read(primitive['indices'], 1)]
            yield material, positions, [indices[i:i + 3] for i in range(0, len(indices), 3)]


def objects(positions, triangles):
    """The separate objects of a joined mesh: its connected pieces, vertices welded to the
    millimetre, as sets of centimetre points."""
    weld = [tuple(round(c * 1000) for c in p) for p in positions]
    parent = {}

    def find(x):
        while parent.setdefault(x, x) != x:
            parent[x] = parent[parent[x]]
            x = parent[x]
        return x

    for triangle in triangles:
        a = find(weld[triangle[0]])
        for i in triangle[1:]:
            b = find(weld[i])
            if a != b:
                parent[b] = a
    pieces = {}
    for triangle in triangles:
        for i in triangle:
            pieces.setdefault(find(weld[i]), set()).add(tuple(units(c) for c in positions[i]))
    return [pieces[key] for key in sorted(pieces)]


def fort(sources):
    """The authored fort's bodies as the hulls of the objects whose centre their region holds:
    the full level (`default`) of every piece (#1742); the coarser levels never collide."""
    pieces = [asset['path'] for asset in json.loads((FORT / 'manifest.json').read_text())['assets']
              if asset['variant'] == 'default']
    sources['greyhaven-fort'] = {
        path: hashlib.sha256((FORT / path).read_bytes()).hexdigest()
        for piece in pieces for path in (piece, piece.removesuffix('.gltf') + '.bin')}
    bodies = json.loads((ROOT / 'content/greyhaven/fort-bodies.json').read_text())['bodies']
    # The smallest region first, so a detail goes to the most specific body.
    bodies.sort(key=lambda b: (math.prod(b['max'][i] - b['min'][i] for i in range(3)), b['id']))
    hulls = {body['id']: [] for body in bodies}
    loose = 0
    primitives = (primitive for piece in pieces for primitive in gltf_primitives(FORT / piece))
    for material, positions, triangles in primitives:
        if any(word in material.lower() for word in DECORATION):
            continue
        for points in objects(positions, triangles):
            shape = hull(points)
            if shape is None or thin(shape[0]):
                continue
            low, high = extents(shape[0])
            centre = [(low[i] + high[i]) / 2 for i in range(3)]
            # The smallest region the whole object fits in, else the smallest its centre lies in.
            body = next((b for b in bodies if all(
                b['min'][i] - MARGIN <= low[i] and high[i] <= b['max'][i] + MARGIN
                for i in range(3))), None) or next((b for b in bodies if all(
                    b['min'][i] - MARGIN <= centre[i] <= b['max'][i] + MARGIN
                    for i in range(3))), None)
            if body is None:
                loose += 1
                continue
            hulls[body['id']].append(shape)
    empty = [id for id, shapes in hulls.items() if not shapes]
    if empty:
        raise SystemExit(f'the fort art draws nothing for bodies {sorted(empty)}')
    print(f'fort: {sum(map(len, hulls.values()))} objects in {len(hulls)} bodies, '
          f'{loose} decorative objects outside every body')
    return {id: (merge(sorted(shapes)), None) for id, shapes in hulls.items()}


def procedural(sources):
    """The procedural structures as the hulls of the parts their models draw."""
    exported = subprocess.run(
        ['cargo', 'run', '--quiet', '--locked', '-p', 'mmorpg-presentation',
         '--example', 'export-structure-parts'],
        cwd=ROOT, check=True, capture_output=True, text=True).stdout
    sources['export-structure-parts'] = hashlib.sha256(exported.encode()).hexdigest()
    meshes, kits = {}, {}
    for structure in json.loads(exported):
        if 'kit' in structure:
            meshes[structure['id']] = kit_structure(structure, kits, sources)
            continue
        ground = units(structure['ground'])
        whole = structure['kind'] in WHOLE
        parts = []
        for part in structure['parts']:
            points = {tuple(units(c) for c in p) for p in part}
            # A part standing on the ground sinks its foot into it.
            low = min(y for _, y, _ in points)
            if low <= ground + 2:
                points |= {(x, ground - FOOTING, z) for x, y, z in points if y <= ground + 2}
            parts.append(points)
        # A climbing aid is held, and a ramp walked, as a whole: one hull of all it draws.
        if whole:
            parts = [set().union(*parts)]
        shapes = []
        for points in parts:
            shape = hull(points)
            if shape is None or thin(shape[0]):
                continue
            shapes.append(shape)
        if not shapes:
            raise SystemExit(f'structure {structure["id"]} draws no solid part')
        meshes[structure['id']] = (merge(sorted(shapes)), None)
    return meshes


def kit_structure(structure, kits, sources):
    """A structure drawn as kit pieces presentation places (the ladders' and ropes' climbing kit
    sections, the brook sink's limestone): each piece's declared collision (its `collisionMesh`,
    or its solid proxies) at its frame, with the grip the pieces declare. A climbing aid's pieces
    (those that declare how they are climbed) tile one ladder or rope, held as one: the hull of
    all their proxies, the rope's anchor beam with its rope, up to where a piece says the climb
    tops out (a ladder cap's `topOut.parapetTop`: its rails hook over the parapet behind it)."""
    vertices, triangles, grips, held = [], [], set(), set()

    def place(m, t, p):
        return [units(m[3 * i] * p[0] + m[3 * i + 1] * p[1] + m[3 * i + 2] * p[2] + t[i])
                for i in range(3)]

    for piece in structure['kit']:
        asset = piece['asset']
        prefix = next((p for p in KITS if asset.startswith(p)), None)
        if prefix is None:
            raise SystemExit(f'structure {structure["id"]}: no kit draws {asset}')
        if prefix not in kits:
            bundle, name = KITS[prefix]
            value, digest = descriptor(bundle, name)
            kits[prefix] = (kit_assets(value), aid_proxies(value))
            sources[name] = {'descriptor': digest, 'bundle': release(bundle)}
        mesh, grip = kits[prefix][0].get(asset, (None, None))
        grips.add(grip)
        m, t = piece['m'], piece['t']
        aid = kits[prefix][1].get(asset)
        if aid is not None:
            proxies, top = aid
            for proxy in proxies:
                for x, y, z in boxes_mesh([dict(proxy, tag='solid')])['vertices']:
                    held.add(tuple(place(m, t, (x, y if top is None else min(y, top), z))))
            continue
        if mesh is None or not mesh['triangles']:
            raise SystemExit(f'structure {structure["id"]}: {asset} declares no collision')
        base = len(vertices)
        vertices += [place(m, t, p) for p in mesh['vertices']]
        triangles += [[base + i for i in triangle] for triangle in mesh['triangles']]
    if held:
        hull_vertices, hull_triangles = hull(held)
        base = len(vertices)
        vertices += hull_vertices
        triangles += [[base + i for i in triangle] for triangle in hull_triangles]
    if len(grips) != 1:
        raise SystemExit(f'structure {structure["id"]}: its pieces climb two ways')
    return (vertices, triangles), grips.pop()


def aid_proxies(value):
    """Every climbing aid piece's solid and `climbable` collision proxies, by key, with the height its climb tops out at (`climb.topOut.parapetTop`) or
    `None`: the entries that declare how they are climbed (`climb.grip`)."""
    found = {}
    for entry in entries(value):
        climb = entry.get('climb')
        if isinstance(climb, dict) and climb.get('grip') in GRIPS:
            proxies = [proxy for proxy in entry.get('collisionProxies') or []
                       if proxy.get('tag') in ('solid', 'climbable')]
            found[entry['key']] = (proxies, (climb.get('topOut') or {}).get('parapetTop'))
    return found


def ceiling_level(primitives):
    """The height in centimetres at which a ceiling's boards begin: the lowest level whose
    horizontal faces cover most of the room. A beam's underside covers little of it."""
    area = {}
    for _, positions, triangles in primitives:
        for triangle in triangles:
            a, b, c = (positions[i] for i in triangle)
            if units(a[1]) == units(b[1]) == units(c[1]):
                covered = abs((b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2])) / 2
                area[units(a[1])] = area.get(units(a[1]), 0) + covered
    return min(level for level, covered in area.items() if covered > max(area.values()) / 2)


def walk_in(sources):
    """Each walk-in building in its frame: its roof and ceiling as one hull, solid from the
    ceiling up to the ridge and out to the eaves, the attic between them included; and its walls
    and furniture as its descriptor's collision boxes (`colliders` tagged `wall` or `furniture`),
    one part each in the descriptor's order; and its door leaf, the descriptor's leaf boxes swung
    closed and open, which the zone's door moves between. The floor lies on the ground."""
    roofs = {}
    for bundle, entries in WALK_IN.items():
        directory = ROOT / 'web/public/kits' / bundle
        manifest = json.loads((directory / 'manifest.json').read_text())
        parts, door = [], None
        for asset in manifest['assets']:
            for attachment in asset.get('attachments', []):
                data = (directory / attachment['path']).read_bytes()
                building = json.loads(data)
                if not isinstance(building, dict) or 'colliders' not in building:
                    continue
                sources[attachment['name']] = hashlib.sha256(data).hexdigest()
                door = {swing: {end: [units(c) for c in building['door'][swing][end]]
                                for end in ('min', 'max')}
                        for swing in ('closed', 'open')}
                for collider in building['colliders']:
                    if collider['tag'] not in ('wall', 'furniture'):
                        continue
                    centre = [(lo + hi) / 2 for lo, hi in zip(collider['min'], collider['max'])]
                    size = [hi - lo for lo, hi in zip(collider['min'], collider['max'])]
                    mesh = boxes_mesh([{'center': centre, 'size': size, 'tag': 'solid'}])
                    parts.append({'name': f'{collider["tag"]} {collider["name"]}',
                                  'vertices': [[units(c) for c in v] for v in mesh['vertices']],
                                  'triangles': mesh['triangles']})
        if not parts or door is None:
            raise SystemExit(f'{bundle} attaches no descriptor with colliders and a door')
        points = set()
        for entry in entries:
            asset = next(a for a in manifest['assets'] if a['key'] == entry)
            sources[entry] = asset['sha256']
            primitives = list(gltf_primitives(directory / asset['path']))
            corners = {tuple(units(c) for c in p) for _, positions, _ in primitives for p in positions}
            if entry.endswith('.ceiling'):
                # The ceiling's boards close the room; the beams under them, hidden from inside
                # with the boards, leave the room its full height.
                boards = ceiling_level(primitives)
                corners = {p for p in corners if p[1] >= boards}
            points |= corners
        vertices, triangles = hull(points)
        roofs[bundle] = {'roof': {'vertices': vertices, 'triangles': triangles}, 'door': door,
                         'parts': parts}
    return roofs


def structure_mesh(id, mesh):
    (vertices, triangles), grip = mesh
    generated = {'id': id, 'position': [0, 0, 0], 'vertices': vertices, 'triangles': triangles}
    if grip is not None:
        generated['grip'] = grip
    return generated


def write_structures(sources, roofs, meshes):
    lines = header('structures', sources) + ['"walkIn":{']
    for i, (bundle, building) in enumerate(roofs.items()):
        lines.append(f'"{bundle}":{{"roof":' +
                     json.dumps(building['roof'], separators=(',', ':')) + ',"door":' +
                     json.dumps(building['door'], separators=(',', ':')) + ',"parts":[')
        lines += lines_of(building['parts'])
        lines.append(']}' + (',' if i + 1 < len(roofs) else ''))
    lines += ['},', '"meshes":[']
    lines += lines_of([structure_mesh(id, mesh) for id, mesh in sorted(meshes.items())])
    lines += [']', '}']
    path = OUT / 'structures.json'
    path.write_text('\n'.join(lines) + '\n')
    return path


def structures():
    sources = {}
    meshes = fort(sources)
    roofs = walk_in(sources)
    # The exporter runs the zone's content, which reads this file: write the art's part first.
    # What it exports does not depend on the procedural structures' collision: they stand at
    # their placements either way.
    write_structures(sources, roofs, meshes)
    for id, mesh in procedural(sources).items():
        if id in meshes:
            raise SystemExit(f'{id} is both the fort art and a procedural structure')
        meshes[id] = mesh
    path = write_structures(sources, roofs, meshes)
    print(f'{len(meshes)} structures and {len(roofs)} walk-in roofs into {path.relative_to(ROOT)}')


def main():
    if len(sys.argv) == 3 and sys.argv[1] == '--candidate':
        candidate_dressing(sys.argv[2])
        return
    if sys.argv[1:] == ['--props']:
        settlement_props()
        kit_props()
        return
    dressing()
    kit_rooms()
    outpost_buildings()
    settlement_props()
    kit_props()
    structures()


if __name__ == '__main__':
    main()
