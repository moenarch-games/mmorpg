"""Check production tree placements, terrain anchors and route exclusions."""

import unittest
from pathlib import PurePosixPath

import numpy as np
import shapely

from r077_conifers import CONIFER_KIT, SPECIES as CONIFER_SPECIES
from r077_canopy_cover import TreeExtent
from r077_forest_floor import KIT as FLOOR_KIT, PIECES
from r077_riparian import ALDERS
from r077_shrubs import KIT, SPECIES, shrub_habitat

from r077_woodland import GROWN_VARIANTS, _crown_footprints, scatter_woodland, woodland_metadata
from r077_surface import Surface


class TreePlacements:
    def __init__(self):
        self.batches = []

    def model_instances(self, path, name, placements):
        self.batches.append((PurePosixPath(path), name, placements.tolist()))

    def model(self, path, name, *, translation, rotation, scale):
        yaw = 2 * np.arctan2(rotation[1], rotation[3])
        self.batches.append((PurePosixPath(path), name, [[*translation, yaw, *scale]]))


class WoodlandTests(unittest.TestCase):
    def setUp(self):
        axis = np.arange(5., 200., 10.)
        x, z = np.meshgrid(axis, axis)
        height = 300 + 0.02 * x - 0.015 * z
        water = (x <= 20) & (z > 130)
        road = (z > 44) & (z < 54)
        cover = np.where(water, 5, np.where(x < 50, 4, np.where(x > 160, 3, 1)))
        grid = {"x": axis, "z": axis, "cell": 10., "height": height, "slope": np.ones_like(x),
                "water": water, "road": road, "mask": np.ones(x.shape, dtype=bool),
                "rings": [[[0, 0], [200, 0], [200, 200], [0, 200]]]}
        track = [(95, z) for z in range(200)]
        workings = [{"x": 141, "z": 111, "radius": 19}]
        clearing = [(42, 91, 13)]
        surface = Surface(grid, cover)
        self.args = (surface, grid, workings, track)
        self.clearings = clearing

    def scatter(self, *, seed=70, **options):
        scene = TreePlacements()
        counts = scatter_woodland(scene, *self.args, np.random.default_rng(seed), self.clearings, **options)
        return scene.batches, woodland_metadata(counts)

    def test_stand_variation_thins_and_scales_existing_mixed_woodland(self):
        baseline, _ = self.scatter(woodland_density=120)
        half, _ = self.scatter(woodland_density=120, stand_variation=50)
        summary = {}
        full, _ = self.scatter(woodland_density=120, stand_variation=100, stand_summary=summary)
        self.assertEqual(full, self.scatter(woodland_density=120, stand_variation=100)[0])

        def stems(batches):
            return {(path, group, *row[:4]): row[4:] for path, group, rows in batches for row in rows
                    if group.startswith(("Broadleaf /", "Conifer /"))}

        before, partial, after = map(stems, (baseline, half, full))
        self.assertGreater(len(before), len(after))
        self.assertLessEqual(after.keys(), partial.keys())
        self.assertLessEqual(partial.keys(), before.keys())
        self.assertEqual(summary["removedStems"], len(before) - len(after))
        self.assertGreater(summary["treesAtLeastTenPercentSmaller"], 0)
        self.assertTrue(any(after[stem] == before[stem] for stem in after))
        for stem, sizes in after.items():
            np.testing.assert_array_less(sizes, np.asarray(partial[stem]) + 1e-10)
            np.testing.assert_allclose(np.asarray(sizes) / before[stem], sizes[0] / before[stem][0])
        for group in ("Old-growth", "Wet woodland", "Coppice", "Supplemental"):
            self.assertEqual([batch for batch in baseline if batch[1].startswith(group)],
                             [batch for batch in full if batch[1].startswith(group)])

    def test_riparian_alders_replace_a_clear_bank_prefix(self):
        baseline, counts = self.scatter()
        models = {variant: TreeExtent(4.0, 9.0) for variant in ALDERS}
        specimens = []
        full, final = self.scatter(alder_cover=100, alder_models=models, alder_specimens=specimens)
        half = []
        self.scatter(alder_cover=50, alder_models=models, alder_specimens=half)
        self.assertGreater(len(half), 0)
        self.assertLess(len(half), len(specimens))
        self.assertEqual(counts["treeInstances"], final["treeInstances"])
        self.assertEqual(counts["treesByType"]["Wet woodland broadleaf"] - final["treesByType"]["Wet woodland broadleaf"],
                         len(specimens))
        self.assertEqual([batch for batch in baseline if not batch[1].startswith("Wet woodland")],
                         [batch for batch in full if not batch[1].startswith(("Wet woodland", "Riparian alder"))])
        self.assertLessEqual({tuple(item["position"]) for item in half},
                             {tuple(item["position"]) for item in specimens})
        wet = {tuple(row[:4]): row[4] for _, label, rows in baseline if label.startswith("Wet woodland") for row in rows}
        water = shapely.box(0, 130, 20, 200)
        for item in specimens:
            self.assertTrue(item["path"].endswith("/lod1.gltf"))
            self.assertEqual(item["unscaledHeight"], 9.)
            x, _, z = item["position"]
            extent = item["scale"][0] * 4
            self.assertEqual(item["scale"], [wet[(*item["position"], item["yaw"])]] * 3)
            self.assertGreaterEqual(shapely.Point(x, z).distance(water), extent)
            self.assertLessEqual(shapely.Point(x, z).distance(water), 32)
            self.assertGreaterEqual(np.hypot(x - 42, z - 91), 13 + extent)

    def test_streamside_shrubs_fit_actual_alder_banks_then_fill_inland(self):
        radii = {f"{KIT}.{species}-{shape}": 1.2 + 0.2 * kind + 0.15 * shape
                 for kind, species in enumerate(SPECIES) for shape in (1, 2)}
        models = {variant: TreeExtent(4.0, 9.0) for variant in ALDERS}
        water = shapely.box(0, 130, 20, 200)
        meadow = shapely.box(20, 175, 34, 190)
        plot = shapely.box(27, 149, 30, 152)

        def place(budget, share, cover=100):
            patches, specimens = [], []
            batches, metadata = self.scatter(
                shrub_budget=budget, shrub_radii=radii, shrub_specimens=specimens,
                alder_cover=cover, alder_models=models, meadow_reservation=meadow,
                settlement_features={"plot": (plot, None)},
                streamside_shrub_share=share, streamside_shrub_patches=patches,
            )
            self.assertEqual(metadata["shrubInstances"], budget)
            alders = {(row[0], row[2]) for _, name, rows in batches
                      if name.startswith("Riparian alder") for row in rows}
            shrubs = {tuple(row[:3]): (path, tuple(row)) for path, name, rows in batches
                      if name.startswith("Shrub margin") for row in rows}
            self.assertEqual(len(shrubs), budget)
            accepted = {}
            for patch in patches:
                root = tuple(patch["alder"])
                self.assertIn(root, alders)
                positions = np.asarray(patch["positions"])[:, [0, 2]]
                self.assertLessEqual(np.linalg.norm(positions[:, None] - positions, axis=2).max(), 10.4)
                for position in patch["positions"]:
                    x, _, z = position
                    self.assertLessEqual(np.hypot(x - root[0], z - root[1]), 12)
                    self.assertLessEqual(shapely.Point(x, z).distance(water), 16)
                    self.assertNotIn(tuple(position), accepted)
                    self.assertIn(tuple(position), shrubs)
                    accepted[tuple(position)] = root
            crowns = []
            for (x, _, z), (path, row) in shrubs.items():
                point = shapely.Point(x, z)
                radius = row[4] * radii[path.parent.name]
                self.assertGreaterEqual(point.distance(water), radius)
                self.assertGreater(point.distance(meadow), radius)
                if share:
                    self.assertGreater(point.distance(plot), radius)
                self.assertGreaterEqual(abs(x - 95), 3.2 + radius)
                self.assertGreaterEqual(np.hypot(x - 141, z - 111), 19 + radius)
                for other, other_radius in crowns:
                    self.assertGreaterEqual(point.distance(other), radius + other_radius + 0.8)
                crowns.append((point, radius))
            return shrubs, accepted

        small, small_banks = place(4, 100)
        large, large_banks = place(48, 100)
        self.assertEqual(len(small_banks), 4)
        self.assertLess(4, len(large_banks))
        self.assertLess(len(large_banks), 48)
        self.assertLessEqual(small.items(), large.items())
        self.assertLessEqual(small_banks.items(), large_banks.items())
        mixed_small, mixed_banks = place(4, 50)
        mixed_large, mixed_large_banks = place(8, 50)
        self.assertEqual((len(mixed_banks), len(mixed_large_banks)), (2, 4))
        self.assertLessEqual(mixed_small.items(), mixed_large.items())
        self.assertLessEqual(mixed_banks.items(), mixed_large_banks.items())
        self.assertEqual(place(12, 0)[1], {})
        self.assertEqual(place(12, 100, cover=0)[1], {})

    def test_leafy_old_growth_changes_only_safe_model_levels(self):
        baseline, before = self.scatter()
        radii = {"ancient-oak": 15., "ancient-beech": 13.5}

        def grown(reach):
            counts = {}
            batches, metadata = self.scatter(old_growth_detail_reach=reach, leafy_crown_radii=radii,
                                             old_growth_detail=counts)
            self.assertEqual(metadata, before)
            return batches, counts

        def stems(batches):
            return {(path.parent.name, tuple(row)): path.stem
                    for path, group, rows in batches if group.startswith("Old-growth ") for row in rows}

        updated, counts = grown(55)
        narrow, _ = grown(40)
        original, final = stems(baseline), stems(updated)
        self.assertEqual(original.keys(), final.keys())
        self.assertEqual({value for value in original.values()}, {"lod2"})
        self.assertEqual([batch for batch in baseline if not batch[1].startswith("Old-growth ")],
                         [batch for batch in updated if not batch[1].startswith("Old-growth ")])
        leafy = {key for key, level in final.items() if level == "lod1"}
        self.assertTrue(leafy)
        self.assertLess(len(leafy), len(final))
        self.assertLessEqual({key for key, level in stems(narrow).items() if level == "lod1"}, leafy)
        self.assertEqual(sum(counts.values()), len(leafy))
        for model, (x, _, z, _, size, _, _) in leafy:
            radius = size * radii[model.split(".")[-1]]
            self.assertGreaterEqual(abs(x - 95), radius + 3.2)
            self.assertLessEqual(abs(x - 95), 55)
            self.assertGreaterEqual(np.hypot(x - 141, z - 111), 19 + radius)

    def test_published_floor_replaces_ferns_without_reseeding_canopy(self):
        surface, grid, workings, _ = self.args
        x, _ = np.meshgrid(grid["x"], grid["z"])
        grid["rain"] = np.where(x < 100, 1.0, 0.3)
        grid["slope"][11:14, 8:11] = 38
        meadow = shapely.box(102, 158, 116, 179)
        house = (89, 39, 3)
        path = ((71, 54), (95, 53), (119, 41))
        dimensions = {
            "fern": (1.2, 0.40, 0.65), "fern-large": (1.62, 0.84, 0.99),
            "bracken": (2.67, 1.30, 1.28), "bluebells": (1.10, 0.43, 0.56),
            "wood-anemone": (0.90, 0.18, 0.61), "mushrooms": (0.28, 0.10, 0.12),
            "leaf-litter": (1.60, 0.019, 1.03),
        }
        bounds = {piece: {"min": [-width, 0.01 if piece == "leaf-litter" else -0.02, -depth],
                          "max": [width, height, depth]}
                  for piece, (width, height, depth) in dimensions.items()}
        options = dict(conifer_share=45, meadow_reservation=meadow, extra_clearings=[house], extra_paths=[path])
        legacy, legacy_meta = self.scatter(**options)
        self.assertGreater(legacy_meta["understoryInstances"], 0)

        def grow(budget):
            placements = []
            batches, actual = self.scatter(**options, forest_floor_bounds=bounds,
                                           forest_floor_budget=budget, forest_floor_specimens=placements)
            return batches, actual, placements

        upgraded, meta, placements = grow(140)
        self.assertEqual(len(placements), 140)
        self.assertEqual(grow(140), (upgraded, meta, placements))
        self.assertEqual(grow(30)[2], placements[:30])
        self.assertEqual(meta["treeInstances"], legacy_meta["treeInstances"])
        self.assertEqual(meta["understoryInstances"], 0)
        self.assertEqual(meta["forestFloorInstances"], len(placements))
        self.assertEqual(set(meta["forestFloorByType"]), set(PIECES))
        self.assertEqual([item for item in legacy if not item[1].startswith("Understory ")],
                         [item for item in upgraded if not item[1].startswith("Forest floor ")])
        asset_batches = {(str(path), name) for path, name, _ in upgraded if path.parts[1] == FLOOR_KIT}
        self.assertEqual(asset_batches, {(entry["path"], entry["node"]) for entry in placements
                                         if entry["piece"] == "leaf-litter"} |
                         {(entry["path"], entry["node"].rsplit(" / ", 1)[0]) for entry in placements
                          if entry["piece"] != "leaf-litter"})

        excluded = grid["road"] | grid["water"] | (grid["slope"] > 24)
        squares = [shapely.box(ix * 10, iz * 10, (ix + 1) * 10, (iz + 1) * 10)
                   for iz, ix in zip(*np.where(excluded))]
        blocked = shapely.union_all(squares)
        stems = {(row[0], row[2]): "conifer" if name.startswith("Conifer /") else "broadleaf"
                 for _, name, rows in upgraded if not name.startswith("Forest floor ") for row in rows}
        pockets = {}
        for entry in placements:
            px, py, pz = entry["position"]
            point = shapely.Point(px, pz)
            radius, size = entry["footprintRadius"], entry["scale"][0]
            self.assertGreater(point.distance(blocked), radius)
            self.assertGreater(point.distance(meadow), radius)
            self.assertGreaterEqual(point.distance(shapely.LineString(path)), radius + 1.5)
            self.assertGreaterEqual(abs(px - 95), radius + 3.2)
            for cx, cz, protection in [house, *self.clearings, *(
                    (work["x"], work["z"], work["radius"]) for work in workings)]:
                self.assertGreaterEqual(np.hypot(px - cx, pz - cz), protection + radius)
            stem = min(stems, key=lambda xz: np.hypot(px - xz[0], pz - xz[1]))
            self.assertEqual(entry["habitat"], stems[stem])
            piece = entry["piece"]
            if piece == "mushrooms":
                self.assertLessEqual(entry["stemDistance"], 1.75)
            if piece in ("bluebells", "wood-anemone", "leaf-litter"):
                self.assertEqual(stems[stem], "broadleaf")
            if piece == "fern-large":
                row, col, _, _ = surface.cell_position(px, pz)
                self.assertTrue(surface.cover[row, col] == 4 or grid["rain"][row, col] == 1.)
            if piece == "leaf-litter":
                self.assertLessEqual(entry["supportError"], 0.012)
                self.assertNotEqual(entry["rotation"][0], 0.)
                self.assertAlmostEqual(py, surface.height_at(px, pz) - 0.004)
            else:
                self.assertLessEqual(entry["supportError"], min(0.30, bounds[piece]["max"][1] * size * 0.36))
                self.assertAlmostEqual(py, surface.height_at(px, pz) - 0.02 * size)
            pockets.setdefault(entry["patch"], []).append(entry)
        self.assertGreater(sum(len(pocket) >= 3 for pocket in pockets.values()), 10)
        self.assertTrue(all(len({entry["piece"] for entry in pocket}) == 1 for pocket in pockets.values()))
        self.assertLess(np.median([entry["routeDistance"] for entry in placements]), 24)

    def test_pines_upgrade_only_original_conifers_with_stable_clearances(self):
        surface, grid, workings, _ = self.args
        x, z = np.meshgrid(grid["x"], grid["z"])
        grid["rain"] = np.where(z >= 130, 110., 50.)
        grid["slope"] = np.where(z <= 105, 19., 3.)
        specimens = {species: [{"model": f"{CONIFER_KIT}.{species}-{i}", "crownRadius": 5.2}
                               for i in range(1, 4)] for species in CONIFER_SPECIES}
        options = {"conifer_specimens": specimens, "conifer_share": 100}

        def stems(batches):
            return {tuple(row[:3]): (path, name, row) for path, name, rows in batches
                    for row in rows if not name.startswith("Understory")}

        baseline, baseline_counts = self.scatter(**options)
        small, grown = [], []
        self.scatter(**options, conifer_budget=3, grown_conifers=small)
        upgraded, counts = self.scatter(**options, conifer_budget=12, grown_conifers=grown)
        self.assertEqual(len(small), 3)
        self.assertEqual(len(grown), 12)
        self.assertTrue(all(tree in grown for tree in small))
        self.assertEqual({tree["species"] for tree in grown}, set(CONIFER_SPECIES))
        self.assertEqual(self.scatter(**options, conifer_budget=12), (upgraded, counts))
        self.assertEqual(baseline_counts["treeInstances"], counts["treeInstances"])
        self.assertEqual(baseline_counts["understoryByType"], counts["understoryByType"])

        original, placed = stems(baseline), stems(upgraded)
        self.assertEqual(original.keys(), placed.keys())
        changes = {pos for pos, entry in original.items() if entry != placed[pos]}
        self.assertEqual(changes, {tuple(tree["position"]) for tree in grown})
        for tree in grown:
            pos = tuple(tree["position"])
            path, label, row = placed[pos]
            old_path, _, old = original[pos]
            self.assertEqual(old_path.parent.name, "greyhaven.nature.tree.conifer")
            self.assertEqual(str(path), tree["path"])
            self.assertEqual(row[:5], old[:5])
            self.assertEqual(row[4:], [old[4]] * 3)
            self.assertTrue(label.startswith("Grown conifer "))
            px, py, pz = pos
            self.assertEqual(py, surface.height_at(px, pz))
            self.assertGreaterEqual(abs(px - 95), tree["crownRadius"] + 3.19)
            self.assertLessEqual(tree["routeDistance"], 22)
            for site in workings:
                self.assertGreaterEqual(np.hypot(px - site["x"], pz - site["z"]),
                                        tree["crownRadius"] + site["radius"])
        first = grown[0]
        px, _, pz = first["position"]
        field = shapely.Point(px, pz).buffer(1)
        after = []
        self.scatter(**options, conifer_budget=12, grown_conifers=after, meadow_reservation=field)
        self.assertNotIn(first, after)
        self.assertEqual(after, [tree for tree in grown if field.distance(shapely.Point(
            tree["position"][0], tree["position"][2])) > tree["crownRadius"]])

    def test_local_field_clearing_does_not_replace_shrubs_on_other_hills(self):
        def instances(batches):
            return {(str(path), *row) for path, _, rows in batches for row in rows}
        baseline, _ = self.scatter(shrub_budget=90)
        shrubs = [row for path, name, rows in baseline if name.startswith("Shrub margin") for row in rows]
        x, _, z, *_ = shrubs[len(shrubs) // 2]
        field = shapely.box(x - 6, z - 8, x + 6, z + 8)
        meadow, _ = self.scatter(shrub_budget=90, meadow_reservation=field)
        before, after = instances(baseline), instances(meadow)
        self.assertLess(len(after), len(before))
        self.assertFalse(after - before)
        self.assertTrue(all(field.distance(shapely.Point(row[1], row[3])) < 20 for row in before - after))

    def test_existing_tree_lods_are_grounded_and_respect_clearings(self):
        surface, grid, workings, track = self.args
        clearing = self.clearings
        water, road = grid["water"], grid["road"]
        first, replay = TreePlacements(), TreePlacements()
        for scene in (first, replay):
            counts = scatter_woodland(scene, surface, grid, workings, track, np.random.default_rng(70), clearing)
            self.assertEqual(sum(counts.values()), sum(len(batch) for _, _, batch in scene.batches))
        self.assertEqual(first.batches, replay.batches)
        metadata = woodland_metadata(counts)
        self.assertEqual(metadata['treeInstances'], sum(metadata['treesByType'].values()))
        self.assertEqual(metadata['understoryInstances'], sum(metadata['understoryByType'].values()))
        self.assertTrue(all(not name.startswith('Understory ') for name in metadata['treesByType']))
        self.assertTrue(all(name.startswith('Understory ') for name in metadata['understoryByType']))
        self.assertGreater(metadata['understoryInstances'], 0)
        self.assertEqual({path.stem for path, _, _ in first.batches if "greyhaven.nature" in path.parts},
                         {"lod1", "cards"})
        self.assertTrue({'greyhaven.nature.tree.broadleaf', 'greyhaven.nature.tree.conifer'}.issubset(
            {path.parent.name for path, _, _ in first.batches}))
        canopy_only = TreePlacements()
        scatter_woodland(canopy_only, surface, grid, workings, track, np.random.default_rng(70), clearing, understory=False)
        self.assertEqual([b for b in first.batches if not b[1].startswith('Understory')], canopy_only.batches)
        self.assertIn("Coppice broadleaf", counts)
        self.assertIn("Wet woodland broadleaf", counts)
        for path, _, batch in first.batches:
            x, y, z, _, size, _, _ = np.asarray(batch).T
            np.testing.assert_allclose(y, surface.height_at(x, z))
            r, c, _, _ = surface.cell_position(x, z)
            self.assertFalse(water[r, c].any() or road[r, c].any())
            is_fern = 'fern-' in path.parent.name
            is_old = 'ancient-' in path.parent.name
            footprint = 1 if is_fern else (12.5 * size if is_old else 4.7 * size)
            route = 6 if is_fern else 3.19 + footprint
            self.assertTrue(np.all(np.abs(x - 95) >= route))
            self.assertTrue(np.all(np.hypot(x - 141, z - 111) >= 19 + footprint))
            self.assertTrue(np.all(np.hypot(x - 42, z - 91) >= 13 + footprint))
            if path.stem == "lod1" and not is_fern:
                self.assertTrue(np.all(np.abs(x - 95) <= 22))

    def test_grown_variants_replace_existing_trees_and_report_inspection_stand(self):
        baseline, _ = self.scatter()
        scene, grown = TreePlacements(), []
        counts = scatter_woodland(scene, *self.args, np.random.default_rng(70), self.clearings,
                                  grown_trees=grown)
        stand = [item for item in grown if item["inspectionStand"]]
        self.assertEqual({item["model"] for item in stand},
                         {f"greyhaven-trees.kit.{name}" for name in
                          ("oak", "oak-2", "oak-3", "beech", "beech-2", "beech-3")})
        self.assertEqual(len(grown), sum(count for name, count in counts.items() if name.startswith("Grown ")))
        emitted = {(str(path), tuple(row[:3])) for path, _, rows in scene.batches for row in rows}
        self.assertTrue(all((item["path"], tuple(item["position"])) in emitted for item in grown))
        def transforms(batches):
            return {tuple(row[:3]): (name, row) for _, name, rows in batches
                    if not name.startswith("Understory ") for row in rows}
        original, replaced = transforms(baseline), transforms(scene.batches)
        self.assertEqual(original.keys(), replaced.keys())
        for position, (name, row) in replaced.items():
            old_name, old = original[position]
            if name.startswith("Grown "):
                self.assertEqual(row[:5], old[:5])  # position, yaw and horizontal scale
                self.assertEqual(row[4:], [old[4]] * 3)
            else:
                self.assertEqual((name, row), (old_name, old))
        for item in grown:
            _, row = replaced[tuple(item["position"])]
            self.assertEqual(item["yaw"], row[3])
            self.assertEqual(item["scale"], row[4:])
        replay, replay_receipt = TreePlacements(), []
        scatter_woodland(replay, *self.args, np.random.default_rng(70), self.clearings,
                         grown_trees=replay_receipt)
        self.assertEqual(grown, replay_receipt)
        self.assertEqual(scene.batches, replay.batches)
        self.assertEqual([batch for batch in baseline if batch[1].startswith("Understory ")],
                         [batch for batch in scene.batches if batch[1].startswith("Understory ")])


    def test_occupied_margin_promotes_clear_broadleaf_cards_without_reseeding_other_trees(self):
        hamlet = shapely.box(63, 107, 73, 117)
        meadow = shapely.box(115, 67, 125, 77)
        features = {"hamlet": (hamlet, shapely.Point(68, 112)),
                    "hayMeadow": (meadow, shapely.Point(120, 72))}
        specimens = {variant: {"crownRadius": 11.5 if variant.startswith("oak") else 6.0}
                     for variant in GROWN_VARIANTS}
        legacy, _ = self.scatter(meadow_reservation=meadow)
        baseline = {tuple(row[:3]): (path, name, row) for path, name, rows in legacy
                    for row in rows if not name.startswith("Understory")}
        before, after = [], []
        self.scatter(grown_trees=before, grown_specimens=specimens, settlement_tree_budget=3,
                     settlement_features={"hamlet": features["hamlet"]})
        scene, counts = self.scatter(grown_trees=after, grown_specimens=specimens, settlement_tree_budget=3,
                                     settlement_features=features, meadow_reservation=meadow)
        self.assertEqual(self.scatter(grown_trees=[], grown_specimens=specimens, settlement_tree_budget=3,
                                      settlement_features=features, meadow_reservation=meadow), (scene, counts))
        hamlet_before = [tree for tree in before if "hamlet" in tree.get("settlementFeatures", ())]
        hamlet_after = [tree for tree in after if "hamlet" in tree.get("settlementFeatures", ())]
        self.assertEqual(len(hamlet_before), 3)
        self.assertEqual(hamlet_before, hamlet_after)
        stand_after = [tree for tree in after if tree["inspectionStand"]]
        self.assertEqual(stand_after, [tree for tree in before if tree["inspectionStand"]
                                       and meadow.distance(shapely.Point(tree["position"][0], tree["position"][2]))
                                       > 11.5 * tree["scale"][0]])
        meadow_trees = [tree for tree in after if "hayMeadow" in tree.get("settlementFeatures", ())]
        self.assertEqual(len(meadow_trees), 3)
        self.assertEqual(len({tuple(tree["position"]) for tree in after}), len(after))

        rendered = {tuple(row[:3]): (path, name, row) for path, name, rows in scene
                    for row in rows if not name.startswith("Understory")}
        disabled = []
        off_scene, _ = self.scatter(grown_trees=disabled, grown_specimens=specimens,
                                    settlement_features=features, meadow_reservation=meadow)
        before_rendered = {tuple(row[:3]): (path, name, row) for path, name, rows in off_scene
                           for row in rows if not name.startswith("Understory")}
        self.assertEqual(before_rendered.keys(), rendered.keys())
        for position, old in before_rendered.items():
            point = shapely.Point(position[0], position[2])
            if min(hamlet.distance(point), meadow.distance(point)) > 30:
                self.assertEqual(rendered[position], old)
        promoted_cards = 0
        for tree in [*hamlet_after, *meadow_trees]:
            position = tuple(tree["position"])
            old_path, name, row = baseline[position]
            self.assertTrue(name.startswith("Broadleaf /"))
            self.assertEqual(tree["yaw"], row[3])
            self.assertEqual(tree["scale"], [row[4]] * 3)
            self.assertEqual(rendered[position][2][3:], [tree["yaw"], *tree["scale"]])
            self.assertFalse(tree["inspectionStand"])
            self.assertTrue(tree["path"].endswith("/lod1.gltf"))
            variant = tree["model"].split(".")[-1]
            point = shapely.Point(position[0], position[2])
            self.assertGreater(min(hamlet.distance(point), meadow.distance(point)),
                               specimens[variant]["crownRadius"] * row[4])
            if old_path.stem == "cards" and min(hamlet.distance(point), meadow.distance(point)) < 11.5 * row[4]:
                self.assertEqual(tree["species"], "beech")
                promoted_cards += 1
        self.assertGreater(promoted_cards, 0)
        self.assertFalse(any("settlementFeatures" in tree for tree in disabled))
        conifer_only = []
        self.scatter(grown_trees=conifer_only, grown_specimens=specimens, conifer_share=100,
                     settlement_tree_budget=3, settlement_features=features, meadow_reservation=meadow)
        self.assertEqual(conifer_only, [])

    def test_settlement_budget_keeps_original_stand_and_sampled_forest_across_seeds(self):
        for seed in (70, 71, 72):
            with self.subTest(seed=seed):
                unrestricted = []
                self.scatter(seed=seed, grown_trees=unrestricted)
                x, _, z = next(tree["position"] for tree in unrestricted if tree["inspectionStand"])
                occupied = shapely.Point(x, z).buffer(4)
                options = {"extra_clearings": [(x, z, 4)], "settlement_features": {
                    "hamlet": (occupied, shapely.Point(x, z))}}
                baseline, promoted = [], []
                self.scatter(seed=seed, grown_trees=baseline, **options)
                self.scatter(seed=seed, grown_trees=promoted, settlement_tree_budget=8, **options)
                self.assertNotEqual(baseline, unrestricted)
                self.assertEqual(baseline, [tree for tree in promoted if "settlementFeatures" not in tree])
                self.assertFalse({tuple(tree["position"]) for tree in baseline} &
                                 {tuple(tree["position"]) for tree in promoted if "settlementFeatures" in tree})
                self.assertGreater(len(promoted), len(baseline))

    def test_crown_footprint_uses_yaw_to_fit_anisotropic_bounds(self):
        stems = np.array([[0, 0, 0, 0, 1, 1, 1], [0, 0, 0, np.pi / 2, 1, 1, 1]])
        crowns = _crown_footprints(stems, ([-2, -1], [6, 1]))
        self.assertEqual(shapely.intersects(crowns, shapely.box(3, -2, 4, 2)).tolist(), [True, False])
        self.assertEqual(shapely.intersects(crowns, shapely.box(.2, -.5, .5, .5)).tolist(), [True, True])

    def test_canopy_density_is_an_exact_nested_subset(self):
        full, baseline = self.scatter()
        self.assertEqual(self.scatter(woodland_density=100, shrub_budget=0), (full, baseline))
        def canopy(batches):
            return {(path, name, tuple(row)) for path, name, rows in batches if not name.startswith("Understory ")
                    for row in rows}
        previous = set()
        for density in (0, 25, 50, 75, 100):
            batches, metadata = self.scatter(woodland_density=density)
            trees = canopy(batches)
            self.assertLessEqual(previous, trees)
            self.assertEqual(metadata["treeInstances"], baseline["treeInstances"] * density // 100)
            self.assertEqual(metadata["understoryByType"], baseline["understoryByType"])
            self.assertEqual([batch for batch in batches if batch[1].startswith("Understory ")],
                             [batch for batch in full if batch[1].startswith("Understory ")])
            previous = trees
        self.assertEqual(previous, canopy(full))

    def test_shrub_budget_dresses_dry_canopy_margins_and_scales_without_reordering(self):
        surface, grid, _, _ = self.args
        baseline, _ = self.scatter(woodland_density=55)
        few, few_counts = self.scatter(woodland_density=55, shrub_budget=15)
        many, many_counts = self.scatter(woodland_density=55, shrub_budget=90)
        self.assertEqual(self.scatter(woodland_density=55, shrub_budget=90), (many, many_counts))
        self.assertEqual([batch for batch in many if not batch[1].startswith("Shrub margin ")], baseline)
        self.assertEqual(few_counts["shrubInstances"], 15)
        self.assertEqual(sum(many_counts["shrubsByType"].values()), many_counts["shrubInstances"])
        self.assertEqual(many_counts["shrubInstances"], 90)
        self.assertEqual(set(many_counts["shrubsByType"]), {f"greyhaven.nature.bush.{i}" for i in range(1, 4)})
        smaller = {path: {tuple(row) for row in rows} for path, name, rows in few if name.startswith("Shrub margin ")}
        tree_positions = np.array([row for _, name, rows in baseline if not name.startswith("Understory ")
                                   for row in rows])[:, [0, 2]]
        for path, name, rows in many:
            if not name.startswith("Shrub margin "):
                continue
            self.assertEqual(path.stem, "lod1")
            self.assertLessEqual(smaller[path], {tuple(row) for row in rows})
            x, y, z, _, size, _, _ = np.asarray(rows).T
            np.testing.assert_allclose(y + 0.06 * size, surface.height_at(x, z))
            r, c, _, _ = surface.cell_position(x, z)
            self.assertTrue(np.isin(surface.cover[r, c], [1, 3]).all())
            self.assertFalse(grid["road"][r, c].any() or grid["water"][r, c].any())
            radius = size * {"1": 1.0, "2": 1.2, "3": 0.8}[path.parent.name[-1]]
            self.assertTrue(np.all(np.abs(x - 95) >= 3.19 + radius))
            self.assertTrue(np.all(np.hypot(x - 141, z - 111) >= 19 + radius))
            self.assertTrue(np.all(np.hypot(x - 42, z - 91) >= 13 + radius))
            distances = np.min(np.hypot(x[:, None] - tree_positions[:, 0], z[:, None] - tree_positions[:, 1]), axis=1)
            self.assertTrue(np.all((distances >= radius + 0.9) & (distances <= 7.5)))
        self.assertEqual(self.scatter(woodland_density=0, shrub_budget=15)[1]["shrubInstances"], 15)

    def test_published_shrubs_keep_nested_transforms_and_separate_specimens(self):
        def place(budget):
            radii = {f"{KIT}.{kind}-{shape}": 1.15 for kind in SPECIES for shape in (1, 2)}
            specimens = []
            batches, metadata = self.scatter(shrub_budget=budget, shrub_radii=radii, shrub_specimens=specimens)
            shrubs = {(path, name, tuple(row)) for path, name, batch in batches
                      if name.startswith("Shrub margin ") for row in batch}
            self.assertEqual(len(shrubs), metadata["shrubInstances"])
            return shrubs, specimens, [batch for batch in batches if not batch[1].startswith("Shrub margin ")]

        first, _, _ = place(3)
        few, few_samples, canopy = place(5)
        many, many_samples, many_canopy = place(100)
        self.assertEqual((many, many_samples, many_canopy), place(100))
        self.assertLessEqual(few, many)
        for few_sample, many_sample in zip(few_samples, many_samples):
            self.assertEqual({k: v for k, v in few_sample.items() if k != "patchPositions"},
                             {k: v for k, v in many_sample.items() if k != "patchPositions"})
            self.assertEqual(few_sample["patchPositions"], many_sample["patchPositions"][:len(few_sample["patchPositions"])])
        self.assertEqual(canopy, self.scatter()[0])
        self.assertEqual(many_canopy, canopy)
        self.assertEqual(len(many), 100)

        # At minimum budget, a complete pocket yields three neighbours. Most
        # of the full scatter must have at least two neighbours within its span.
        first_centers = np.array([row for _, _, row in first])[:, [0, 2]]
        self.assertLessEqual(np.linalg.norm(first_centers[:, None] - first_centers, axis=2).max(), 10.4)
        transforms = np.array([row for _, _, row in many])
        centers = transforms[:, [0, 2]]
        distances = np.linalg.norm(centers[:, None] - centers, axis=2)
        np.fill_diagonal(distances, np.inf)
        self.assertGreaterEqual(((distances <= 10.4).sum(axis=1) >= 2).sum(), 95)
        crown_radii = 1.15 * transforms[:, 4]
        self.assertTrue((distances >= crown_radii[:, None] + crown_radii + 0.8).all())
        self.assertEqual({item["species"] for item in many_samples}, set(SPECIES))
        placed = {tuple(row[:3]) for _, _, row in many}
        for item in many_samples:
            self.assertIn(item["position"], item["patchPositions"])
            self.assertLessEqual({tuple(position) for position in item["patchPositions"]}, placed)
            by_node = [(path, row) for path, name, row in many if name == item["node"]]
            self.assertEqual(len(by_node), 1)
            path, row = by_node[0]
            self.assertEqual(str(path), item["path"])
            np.testing.assert_allclose(row, [*item["position"], item["yaw"], *item["scale"]])
            self.assertAlmostEqual(item["crownRadius"], 1.15 * item["scale"][0])

    def test_shrub_habitat_responds_to_moisture_slope_and_local_stems(self):
        surface, grid, _, _ = self.args
        grid["slope"][2, 8] = 23
        x, z = np.repeat([25., 85., 125., 185.], 500), np.full(2000, 25.)
        stems = shapely.STRtree(shapely.points([[126., 25.], [119., 25.], [125., 22.]]))
        keys, labels = shrub_habitat(surface, grid, stems, shapely.points(x, z), x, z, np.random.default_rng(70))
        for i, (label, dominant) in enumerate([("Damp understory", "elder"), ("Rocky margin", "juniper"),
                                                ("Shaded understory", "holly"), ("Woodland edge", "hawthorn")]):
            group = slice(i * 500, (i + 1) * 500)
            self.assertEqual(set(labels[group]), {label})
            self.assertGreater(sum(f".{dominant}-" in key for key in keys[group]), 125)

    def test_rejects_out_of_range_ecology_controls(self):
        for options in ({"woodland_density": -1}, {"woodland_density": 151}, {"woodland_density": True},
                        {"shrub_budget": -1}, {"shrub_budget": 401}, {"shrub_budget": 1.5}):
            with self.assertRaises(ValueError):
                self.scatter(**options)

    def test_hamlet_only_removes_intersecting_canopy_and_ferns(self):
        baseline, _ = self.scatter(woodland_density=80)
        clipped, _ = self.scatter(woodland_density=80, extra_clearings=[(129, 110, 14)],
                                  extra_paths=[[(130, 0), (130, 200)]])
        expected = []
        removed = 0
        for path, name, rows in baseline:
            retained = []
            for row in rows:
                x, _, z, _, size, _, _ = row
                radius = 1 if name.startswith("Understory ") else size * (12.5 if name.startswith("Old-growth ") else 4.7)
                if np.hypot(x - 129, z - 110) >= 14 + radius and abs(x - 130) >= 1.5 + radius:
                    retained.append(row)
                else:
                    removed += 1
            if retained:
                expected.append((path, name, retained))
        self.assertGreater(removed, 0)
        self.assertEqual(clipped, expected)

    def test_supplemental_ranks_fill_dry_openings_without_moving_existing_trees(self):
        surface, grid, _, _ = self.args
        baseline, counts = self.scatter()
        previous = set()
        for density in (110, 125, 150):
            batches, metadata = self.scatter(woodland_density=density)
            self.assertEqual([batch for batch in batches if not batch[1].startswith("Supplemental ")], baseline)
            additional = {(path, name, tuple(row)) for path, name, rows in batches
                          if name.startswith("Supplemental ") for row in rows}
            self.assertLessEqual(previous, additional)
            previous = additional
            self.assertGreater(metadata["treeInstances"], counts["treeInstances"])
            self.assertLessEqual(len(additional), counts["treeInstances"] * (density - 100) // 100)
            x, y, z, _, size, _, _ = np.asarray([row for _, _, row in additional]).T
            np.testing.assert_allclose(y, surface.height_at(x, z))
            r, c, _, _ = surface.cell_position(x, z)
            self.assertTrue(np.isin(surface.cover[r, c], [1, 3]).all())
            self.assertFalse(grid["road"][r, c].any() or grid["water"][r, c].any())
            self.assertTrue(np.all(np.abs(x - 95) >= 3.19 + size * 4.7))

    def test_shrub_margins_include_surviving_supplemental_tree_stems(self):
        batches, metadata = self.scatter(woodland_density=150, shrub_budget=90,
                                         extra_clearings=[(129, 110, 14)],
                                         extra_paths=[[(130, 0), (130, 200)]])
        self.assertEqual(metadata["shrubInstances"], 90)
        supplemental = np.asarray([row for _, name, rows in batches if name.startswith("Supplemental ")
                                   for row in rows])[:, [0, 2]]
        self.assertGreater(len(supplemental), 0)
        for path, name, rows in batches:
            if not name.startswith("Shrub margin "):
                continue
            x, _, z, _, size, _, _ = np.asarray(rows).T
            radius = size * {"1": 1.0, "2": 1.2, "3": 0.8}[path.parent.name[-1]]
            distances = np.min(np.hypot(x[:, None] - supplemental[:, 0], z[:, None] - supplemental[:, 1]), axis=1)
            self.assertTrue(np.all(distances >= radius + 0.9))

    def test_mix_swaps_only_eligible_published_models_at_settled_transforms(self):
        opts = {"woodland_density": 125, "shrub_budget": 45}
        baseline, _ = self.scatter(**opts)
        eligible = {"Broadleaf", "Conifer", "Supplemental Broadleaf", "Supplemental Conifer"}

        def mixed(batches):
            return {tuple(row): path.parent.name.rsplit(".", 1)[-1]
                    for path, name, rows in batches if name.split(" / ")[0] in eligible for row in rows}

        original = mixed(baseline)
        previous = set()
        for share in (0, 25, 70, 100):
            batches, metadata = self.scatter(conifer_share=share, **opts)
            self.assertEqual(self.scatter(conifer_share=share, **opts), (batches, metadata))
            self.assertEqual([batch for batch in batches if batch[1].split(" / ")[0] not in eligible],
                             [batch for batch in baseline if batch[1].split(" / ")[0] not in eligible])
            selected = mixed(batches)
            self.assertEqual(selected.keys(), original.keys())
            conifers = {position for position, family in selected.items() if family == "conifer"}
            self.assertLessEqual(previous, conifers)
            if share in (0, 100):
                self.assertEqual(set(selected.values()), {"broadleaf" if share == 0 else "conifer"})
            previous = conifers

    def test_fern_density_selects_a_nested_subset_without_changing_other_layers(self):
        opts = {"woodland_density": 125, "shrub_budget": 20, "conifer_share": 70}
        baseline, expected_counts = self.scatter(**opts)
        previous = set()
        for density in (0, 40, 100):
            batches, metadata = self.scatter(fern_density=density, **opts)
            self.assertEqual([batch for batch in batches if not batch[1].startswith("Understory ")],
                             [batch for batch in baseline if not batch[1].startswith("Understory ")])
            ferns = {(path, tuple(row)) for path, name, rows in batches if name.startswith("Understory ") for row in rows}
            self.assertEqual(len(ferns), expected_counts["understoryInstances"] * density // 100)
            self.assertEqual(len(ferns), metadata["understoryInstances"])
            self.assertLessEqual(previous, ferns)
            previous = ferns
