#!/usr/bin/env python3
"""Generates the Outpost kit buildings' collision from their art (#683, owner decision 2026-11-29).

Each composition in `content/greyhaven/authoring/outpost-buildings.json` (the house, the smithy
and the farmhouse) is built from asset-tooling's Outpost kit modules. This turns every module's
`collisionProxies` from the kit's descriptor by the module's quarter turns, moves it to the
module's position and writes it, in units in the composition's frame (origin at the footprint's
floor centre, the door in the +Z wall), to `crates/mmorpg-core/content/collision/outpost-buildings.json`:
the walls round the doorway, the corner posts, the triangular gables, the roof's pitched prisms,
the chimney and the door leaf, as drawn. The zone places these parts at each building's frame
(`mmorpg_core::greyhaven_vale::kit_buildings`): a walk-in cottage or farmhouse leaves its door
out, a closed house keeps it shut. Each part says whether it stands within the composition's
footprint (`body`), outside it (`outside`: corners, chimney, verges) or is the door (`door`).

The output is committed and reviewed like any content change: the zone reads only that file, so
a new kit release changes no collision until this is rerun and its diff accepted.

Run after `scripts/fetch-bundles.sh`, from anywhere, with the standard library only:

    python3 content/greyhaven/authoring/building_collision.py
"""
import json
import pathlib

from dressing_collision import ROOT, boxes_mesh, descriptor, units

COMPOSITIONS = ROOT / 'content/greyhaven/authoring/outpost-buildings.json'
KIT = ROOT / 'web/public/buildings/outpost.kit'
NAME = 'outpost-descriptor'
OUT = ROOT / 'crates/mmorpg-core/content/collision/outpost-buildings.json'


def turn(x, z, quarters):
    """A quarter-turned point: +Z turns toward +X (`mmorpg_presentation::geometry::ry`)."""
    for _ in range(quarters % 4):
        x, z = z, -x
    return x, z


def main():
    kit, digest = descriptor(KIT, NAME)
    release = KIT / 'export.ref.json'
    sources = {NAME: {
        'descriptor': digest,
        'bundle': json.loads(release.read_text())['sha256'] if release.exists() else None,
    }}
    assets = {asset['key']: asset for asset in kit['assets']}
    templates = json.loads(COMPOSITIONS.read_text())['templates']
    lines = ['{', '"generator":"content/greyhaven/authoring/building_collision.py",',
             f'"sources":{json.dumps(sources, sort_keys=True, separators=(",", ":"))},',
             '"templates":{']
    for t, (name, modules) in enumerate(sorted(templates.items())):
        footprint = kit['compositions'][name]['footprint']
        half = [units(footprint['width'] / 2), units(footprint['depth'] / 2)]
        parts = []
        for module in modules:
            # A material variant (`outpost.kit.roof/slate`) collides as its module.
            key = module['asset'].split('/')[0]
            asset = assets.get(key)
            if asset is None:
                raise SystemExit(f'{name}/{module["id"]}: the kit has no {key}')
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
        lines.append(f'"{name}":{{"half":{json.dumps(half, separators=(",", ":"))},"parts":[')
        # One part per line, so a review diff shows which module changed.
        lines += [json.dumps(p, separators=(',', ':')) + (',' if i + 1 < len(parts) else '')
                  for i, p in enumerate(parts)]
        lines.append(']}' + (',' if t + 1 < len(templates) else ''))
    lines += ['}', '}']
    OUT.write_text('\n'.join(lines) + '\n')
    print(f'Generated {len(templates)} compositions\' collision into {OUT.relative_to(ROOT)}')


if __name__ == '__main__':
    main()
