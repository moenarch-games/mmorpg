"""Resident routes follow the town's street graph and expose stable scene nodes."""
import unittest

import numpy as np

from r077_residents import add_residents, place_residents, street_route
from r077_surface import Surface


class ResidentsTest(unittest.TestCase):
    def setUp(self):
        n = 20
        self.grid = {'cell': 10., 'x': np.arange(n) * 10., 'z': np.arange(n) * 10.,
                     'height': np.zeros((n, n)), 'water': np.zeros((n, n), bool)}
        self.surface = Surface(self.grid, np.ones((n, n), int))
        self.town = {'square': {'x': 50, 'y': 0, 'z': 50},
                     'streets': [[[20, 0, 20], [20, 0, 50], [50, 0, 50]],
                                 [[80, 0, 50], [50, 0, 50]]],
                     'buildings': [{'id': 'forge-01', 'kind': 'forge', 'door': [20, 0, 20]},
                                   {'id': 'hall-07', 'kind': 'hall', 'door': [80, 0, 50]}]}
        self.land = {'sites': [{'kind': 'quarry', 'x': 100, 'z': 50}]}

    def test_graph_and_nodes(self):
        route = street_route(self.town['streets'], [20, 0, 20], [50, 0, 50])
        self.assertEqual(route[1], (20., 0., 50.))
        people = place_residents(self.grid, self.land, self.surface, self.town,
                                 {'mouth': [50, 0, 100]})
        self.assertEqual([p['id'] for p in people], ['resident_forge_01', 'resident_hall_07'])
        self.assertIn('south', people[1]['dialogue'])
        class ModelScene:
            def __init__(self):
                self.models = []
            def model(self, path, name, **options):
                self.models.append((path, name, options))
        scene = ModelScene()
        add_residents(scene, people)
        self.assertEqual([entry[1] for entry in scene.models], [p['id'] for p in people])
        self.assertEqual(scene.models[0][2]['translation'], people[0]['route'][0])
        self.assertIn('outfit.tanner.gltf', scene.models[0][0])
        self.town['buildings'].reverse()
        reordered = place_residents(self.grid, self.land, self.surface, self.town, None)
        self.assertEqual({p['id']: p['name'] for p in people}, {p['id']: p['name'] for p in reordered})

    def test_water_excludes_route(self):
        self.grid['water'][5, 6] = True
        people = place_residents(self.grid, self.land, self.surface, self.town, None)
        self.assertEqual([p['id'] for p in people], ['resident_forge_01'])


if __name__ == '__main__':
    unittest.main()
