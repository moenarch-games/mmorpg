"""Locate released and individually rebuilt settlement prop scenes."""

from r077_parameters import settlement_prop_source

COTTAGE_FURNITURE = ("bed", "table", "chair", "chest")
WORKROOM_FURNITURE = ("loom", "spinning-wheel")
WORKROOM_USES = ("empty", "weaving")


def settlement_prop_model(prop, source="published"):
    family = "settlement.props"
    key = f"{family}.{prop}"
    bundle = key if settlement_prop_source(source) == "rebuilt" else family
    return f"scenery/{bundle}/scenes/{key}/default.gltf"
