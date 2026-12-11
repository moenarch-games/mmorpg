"""JSON-lines host adapter for the existing terrain and dressing stages."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

from r077_candidate import artifact_destination, prepare_candidate, publish_candidate
from r077_groundcover import GrassProfile
from r077_parameters import (
    DEFAULT_CROP_SEED, DEFAULT_HAYSTACKS, DEFAULT_LONGHOUSE_LENGTH, DEFAULT_MEADOW_SIZE, DEFAULT_MOWN_PERCENT, broadleaf_detail_budget,
    conifer_detail_budget, crop_seed, forest_floor_budget, hamlet_size,
    hay_meadow_size, haystack_count,
    kitchen_garden_beds, meadow_budget, old_growth_detail_reach, percentage, quarry_cut_depth, relief_amplitude, settlement_prop_source,
    settlement_tree_budget, shoreline_trim, shrub_budget, water_bed_depth, woodland_density,
)


def _seed(request, key):
    value = request[key]
    if type(value) is not int or value < 0:
        raise ValueError(f"{key} must be a non-negative integer")
    return value


def _include(request, key, default=True):
    value = request.get(key, default)
    if type(value) is not bool:
        raise ValueError(f"{key} must be a boolean")
    return value


def serve(args, requests, responses):
    out = artifact_destination(args.out)
    terrain = None
    for line in requests:
        try:
            request = json.loads(line)
            if not isinstance(request, dict):
                raise ValueError("Expected a JSON object request")
            kind = request.get("kind")
            if kind == "terrain":
                terrain = None
                raw_amplitude = request["reliefAmplitude"]
                if type(raw_amplitude) not in (int, float):
                    raise ValueError("reliefAmplitude must be a number")
                amplitude = relief_amplitude(raw_amplitude)
                raw_depth = request.get("quarryCutDepth", 0)
                if type(raw_depth) not in (int, float):
                    raise ValueError("Quarry cut depth must be a number")
                raw_bed = request.get("waterBedDepth", 0)
                if type(raw_bed) not in (int, float):
                    raise ValueError("Water bed depth must be a number")
                raw_trim = request.get("shorelineTrim", 0)
                if type(raw_trim) not in (int, float):
                    raise ValueError("Shoreline trim must be a number")
                terrain = prepare_candidate(_seed(request, "worksSeed"), amplitude, args.public,
                                            quarry_cut_depth=quarry_cut_depth(raw_depth), water_bed_depth=water_bed_depth(raw_bed),
                                            shoreline_trim=shoreline_trim(raw_trim))
                metrics = terrain.metrics()
            elif kind == "dress":
                if terrain is None:
                    raise ValueError("Prepare terrain before dressing the scene")
                public = Path(request["public"]).resolve()
                budget = meadow_budget(str(request["meadowBudget"]))
                houses = hamlet_size(str(request.get("hamletSize", 0)))
                garden = _include(request, "kitchenGarden", False)
                if garden and not houses:
                    raise ValueError("The kitchen garden needs at least one fitted hamlet house")
                furnished = _include(request, "furnishHouses", False)
                hearth = _include(request, "houseHearth", False)
                if hearth and (not houses or not furnished):
                    raise ValueError("Cooking hearths require furnished houses")
                beds = kitchen_garden_beds(request.get("gardenBeds", 4))
                bed_source = settlement_prop_source(request.get("gardenBedSource", "published"))
                garden_crop_seed = crop_seed(request.get("gardenCropSeed", DEFAULT_CROP_SEED))
                hay_meadow = _include(request, "hayMeadow", False)
                haystacks = haystack_count(request.get("haystacks", DEFAULT_HAYSTACKS))
                haystack_source = settlement_prop_source(request.get("haystackSource", "published"))
                meadow_size = hay_meadow_size(request.get("meadowSize", DEFAULT_MEADOW_SIZE))
                mown_percent = request.get("mownPercent", DEFAULT_MOWN_PERCENT)
                if type(mown_percent) is not int or not 0 <= mown_percent <= 100:
                    raise ValueError("Mown area must be a whole percentage from 0 to 100")
                grown_woodland_cover = request.get("grownWoodlandCover", 0)
                if type(grown_woodland_cover) is not int or not 0 <= grown_woodland_cover <= 100:
                    raise ValueError("Grown woodland cover must be a whole percentage from 0 to 100")
                stand_variation = request.get("standVariation", 0)
                if type(stand_variation) is not int or not 0 <= stand_variation <= 100:
                    raise ValueError("Stand variation must be a whole percentage from 0 to 100")
                alder_cover = request.get("alderCover", 0)
                if type(alder_cover) is not int or not 0 <= alder_cover <= 100:
                    raise ValueError("Alder cover must be a whole percentage from 0 to 100")
                streamside_shrub_share = request.get("streamsideShrubShare", 0)
                if type(streamside_shrub_share) is not int or not 0 <= streamside_shrub_share <= 100:
                    raise ValueError("Streamside shrub share must be a whole percentage from 0 to 100")
                result = publish_candidate(terrain, out, public, args.asset_tooling,
                                           _seed(request, "vegetationSeed"), budget,
                                           hamlet_size=houses, kitchen_garden=garden, garden_beds=beds, garden_bed_source=bed_source,
                                           hay_meadow=hay_meadow, haystacks=haystacks, meadow_size=meadow_size,
                                           mown_percent=mown_percent, haystack_source=haystack_source, garden_crop_seed=garden_crop_seed,
                                           house_form=request.get("houseForm", "mixed"),
                                           house_seed=request.get("houseSeed", 1402),
                                           house_roof=request.get("houseRoof", "family"),
                                           longhouse_length=request.get("longhouseLength", DEFAULT_LONGHOUSE_LENGTH),
                                           house_attachment=request.get("houseAttachment", "none"),
                                           house_entry=request.get("houseEntry", "flush"),
                                           house_floor=request.get("houseFloor", "earth"),
                                           house_foundation=request.get("houseFoundation", "stock"),
                                           furnish_houses=furnished, house_hearth=hearth,
                                           workroom_use=request.get("workroomUse", "empty"),
                                           furniture_seed=request.get("furnitureSeed", 0),
                                           enable_grown_trees=_include(request, "grownTrees", False),
                                           enable_grown_shrubs=_include(request, "grownShrubs", False),
                                           woodland_density=woodland_density(str(request.get("woodlandDensity", 100))),
                                           settlement_tree_budget=settlement_tree_budget(str(request.get("settlementTreeBudget", 0))),
                                           shrub_budget=shrub_budget(str(request.get("shrubBudget", 0))),
                                           streamside_shrub_share=streamside_shrub_share,
                                           fenced_yards=_include(request, "fencedYards"),
                                           include_tower=_include(request, "includeTower"),
                                           include_hut=_include(request, "includeHut"),
                                           conifer_share=percentage(str(request.get("coniferShare", 25))),
                                           conifer_budget=conifer_detail_budget(str(request.get("coniferDetailBudget", 0))),
                                           broadleaf_budget=broadleaf_detail_budget(str(request.get("broadleafDetailBudget", 0))),
                                           grown_woodland_cover=grown_woodland_cover,
                                           stand_variation=stand_variation, alder_cover=alder_cover,
                                           old_growth_detail_reach=old_growth_detail_reach(str(request.get("oldGrowthDetailReach", 0))),
                                           fern_density=percentage(str(request.get("fernDensity", 100))),
                                           forest_floor_budget=forest_floor_budget(str(request.get("forestFloorBudget", 0))),
                                           grass_profile=GrassProfile(density=request.get("grassDensity", 1.0),
                                                                     mix=request.get("grassMix", "habitat"),
                                                                     flowers_enabled=_include(request, "flowersEnabled"),
                                                                     patch_scale=request.get("grassPatchScale", 1.0),
                                                                     woodland_cover=request.get("woodlandGrassCover", 0),
                                                                     hillside_cover=request.get("hillsideGrassCover", 0),
                                                                     ground_ecology=request.get("groundEcology", 0)))
                scene = result["scene"]
                metrics = {**({"kitchenGarden": scene["kitchenGarden"]} if garden else {}),
                           **({"hayMeadow": scene["hayMeadow"]} if hay_meadow else {}),
                           "houseOutputs": result["houseOutputs"], "shrubInstances": scene.get("shrubInstances", 0),
                           **({"grownConifers": len(scene["grownConifers"])} if "grownConifers" in scene else {}),
                           **({"grownRouteBroadleaves": sum("routeDetail" in entry for entry in scene["grownTrees"])}
                              if request.get("broadleafDetailBudget") and "grownTrees" in scene else {}),
                           **({"grownWoodlandByLod": scene["grownWoodlandByLod"]}
                              if grown_woodland_cover and "grownWoodlandByLod" in scene else {}),
                           **({"woodlandStands": scene["woodlandStands"]} if "woodlandStands" in scene else {}),
                           **({"waterBed": scene["waterBed"]} if "waterBed" in scene else {}),
                           **({"riparianAlders": len(scene["riparianAlders"])} if "riparianAlders" in scene else {}),
                           **({"streamsideShrubs": sum(len(patch["positions"]) for patch in scene["streamsideShrubPatches"])}
                              if "streamsideShrubPatches" in scene else {}),
                           **({"oldGrowthDetailBySpecies": scene["oldGrowthDetailBySpecies"]}
                              if "oldGrowthDetailBySpecies" in scene else {}),
                           **({"forestFloorInstances": scene["forestFloorInstances"]} if "forestFloorInstances" in scene else {}),
                           "hamlet": scene.get("hamlet"), "sha256": result["sha256"], "treeInstances": scene["treeInstances"],
                           "understoryInstances": scene["understoryInstances"],
                           "vergePatchesByAsset": scene["vergePatchesByAsset"],
                           "grassSamplesBySpecies": scene["grassSamplesBySpecies"],
                           **({"woodlandSamplesBySpecies": scene["woodlandSamplesBySpecies"]}
                              if "woodlandSamplesBySpecies" in scene else {}),
                           **({"hillsideSamplesBySpecies": scene["hillsideSamplesBySpecies"]}
                              if "hillsideSamplesBySpecies" in scene else {}),
                           "grassFieldTiles": scene["grassFieldTiles"],
                           "flowerPatches": sum(scene["vergePatchesByAsset"].values())}
            else:
                raise ValueError("Unknown r077 workflow stage")
            response = {"ok": True, "metrics": metrics}
        except (argparse.ArgumentTypeError, KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError) as error:
            response = {"ok": False, "error": str(error)}
        print(json.dumps(response, separators=(",", ":"), allow_nan=False), file=responses, flush=True)
    return 0


def run_worker(args):
    # Keep stdout exclusively for replies, even if a nested Bun subprocess prints status.
    sys.stdout.flush()
    descriptor = sys.stdout.fileno()
    with os.fdopen(os.dup(descriptor), "w", encoding="utf-8") as responses:
        os.dup2(sys.stderr.fileno(), descriptor)
        try:
            return serve(args, sys.stdin, responses)
        finally:
            sys.stdout.flush()
            os.dup2(responses.fileno(), descriptor)
