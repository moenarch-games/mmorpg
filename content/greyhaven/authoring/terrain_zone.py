"""The terrain zones the offline terrain pipeline serves (#2088).

geography_fixture.py, terrain_candidate.py and their stages take `--zone NAME`: the zone's
directory under content/ (default greyhaven). Each zone keeps its own files there:

    content/<zone>/region.json, design.json, terrain.json, areas.json   the geography
    content/<zone>/authoring/generation-protection.json                 its protection policy
    content/<zone>/authoring/terrain-candidates/<name>.json             its candidates' specs
    content/<zone>/terrain-refinements/<name>.bin, .json                its adopted refinements

The Rust side is mmorpg_greyhaven::terrain_zone::TerrainZone, which the fixture exporter
(`export-geography-fixture --zone NAME`) reads the zone's ground, land and refinements through.
A new terrain zone adds its name here and there, and its files.
"""

from __future__ import annotations

import json
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]

# The zones, with what a command means when it names no area or spec.
DEFAULTS = {
    "greyhaven": {"title": "Greyhaven", "area": "Delving Heights", "spec": "delving-heights.json"},
    "isendale": {"title": "Isendale", "area": "Tarnwick", "spec": "isendale-ground-3.json"},
}


class UnknownZone(Exception):
    pass


@dataclass(frozen=True)
class Zone:
    name: str

    @property
    def title(self) -> str:
        return DEFAULTS[self.name]["title"]

    @property
    def content(self) -> Path:
        return REPO / "content" / self.name

    @property
    def authoring(self) -> Path:
        return self.content / "authoring"

    @property
    def policy(self) -> Path:
        return self.authoring / "generation-protection.json"

    @property
    def specs(self) -> Path:
        return self.authoring / "terrain-candidates"

    @property
    def refinements(self) -> Path:
        return self.content / "terrain-refinements"

    @property
    def default_area(self) -> str:
        return DEFAULTS[self.name]["area"]

    @property
    def default_spec(self) -> Path:
        return self.specs / DEFAULTS[self.name]["spec"]

    def rel(self, path: Path) -> str:
        return path.relative_to(REPO).as_posix()

    def load(self, name: str) -> dict:
        return json.loads((self.content / name).read_text())

    def option(self) -> list[str]:
        """The `--zone` option that names this zone on a command line; none for Greyhaven."""
        return [] if self.name == "greyhaven" else ["--zone", self.name]


def zone(name: str) -> Zone:
    if name not in DEFAULTS:
        raise UnknownZone(f"no terrain zone {name!r}; the terrain zones are {', '.join(DEFAULTS)}")
    return Zone(name)
