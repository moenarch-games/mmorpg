"""The workings of Greyhaven (kits/greyhaven-workings.md): traps, things that break, the practice yard's targets, the quarry's rails,
cart, winch and crane, what mages raise, camps, a jetty, a stockade, watchtowers and the crops of a field, for mmorpg.

One run makes every piece as a node of one GLB. They share one baked atlas; ice has a small one of its own, since it is drawn
through, and the standing wheat a painted cut-out. ``arguments`` are the schema version and, to look at some pieces only, ``names``.
The inputs are ``parts`` (``greyhaven_workings_pieces.py``, a function per piece), ``shapes`` (``greyhaven_workings_shapes.py``),
``halls`` (``crypt_halls.py``, whose boxes and lathes the shapes borrow), ``nodes`` (``crypt_undead.py``, for its shader arithmetic),
and CC0 Poly Haven scans: planks, bark, rock and its height, mud.

Blender's axes: Z up; a piece's front looks along -Y (glTF +Z).
"""
import math

import bmesh
import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree

RECIPE = "greyhaven-workings-v1"
ATLAS = 2048
ICE_ATLAS = 512
MATERIAL = "greyhaven-workings"
IMAGES = ("planks", "bark", "rock", "rockHeight", "mud")

# What stands large and still has an atlas of its own beside what a player handles.
LARGE = {
    "spoil-heap", "mill-hoist", "mine-entrance", "derrick", "tent", "tent-worn", "loading-dock", "ramp-cart", "ramp-chute", "ramp-jetty", "palisade-a", "palisade-b", "gate-post",
    "tower-wall", "tower-wall-slit", "tower-band", "tower-deck", "tower-door", "tower-merlon", "windmill-sails", "turret-storey", "turret-roof", "banner", "earth-pillar",
    "earth-pillar-cracked", "earth-collar", "windlass", "dock-a", "dock-b", "seal-stone", "crop-ridge", "headstone-a", "headstone-b", "headstone-c",
}
# What stands on the ground: nobody sees it from below.
LOOSE = ("crate", "heavy-crate", "barrel", "powder-barrel", "fence", "fall-rock", "boulder", "ice-shard", "earth-clod", "cradle", "rock-cradle", "blade", "swing", "cart-wheel",
         "target", "board", "seal", "bomb", "flask", "smoke", "handcart", "mill-hoist", "load-", "gate-beam", "windmill", "wall-torch", "banner", "tower", "turret", "dock", "windlass")
# How finely a piece is painted beside its neighbours: what is seen from far or is very large gets fewer texels a metre.
FINE = {
    "spoil-heap": .55, "mill-hoist": .7, "mine-entrance": .85, "derrick": .62, "tent": .62, "tent-worn": .62, "loading-dock": .55, "ramp-cart": .55, "ramp-chute": .6,
    "palisade-a": .62, "palisade-b": .62, "gate-post": .62, "gate-beam": .7, "tower-wall": .72, "tower-wall-slit": .72, "tower-deck": .5, "tower-door": .6, "tower-merlon": .6,
    "turret-storey": .6, "turret-roof": .6, "banner": .5, "windmill-sails": .5, "earth-pillar": .72, "earth-pillar-cracked": .72, "windlass": .8, "mine-cart": .85, "spike-pit": .8, "dock-a": .7, "dock-b": .7,
    "cut-block-a": .8, "cut-block-b": .8, "cut-block-c": .8, "seal-stone": .7, "headstone-a": .9, "headstone-b": .9, "headstone-c": .9,
    # One unit is the height of the target.
    "target-roundel": 3.0, "target-armour": 1.7, "bomb": 1.6, "flask": 1.8, "smoke-bomb": 1.8, "pressure-plate": 1.2,
}


# ---------------------------------------------------------------- paint

def paints(Nodes, images):
    """Each paint's material and what picks its output for a pass."""
    out = {}

    def paint(name, build, crease=.14, dark=(.26, .25, .24)):
        mat = bpy.data.materials.new(name)
        n = Nodes(mat)
        shade = n.add("ShaderNodeAttribute", (), 2, attribute_name="shade")
        colour, rough, metal, height, depth, edge = build(n)
        round_ = n.add("ShaderNodeBevel", {"Radius": edge}, samples=8) if edge else None
        colour = n.mix(1.0, colour, n.add("ShaderNodeCombineColor", (shade, shade, shade)), "MULTIPLY")
        hidden = n.add("ShaderNodeAmbientOcclusion", {"Distance": crease}, 1, samples=16)
        colour = n.mix(1.0, colour, n.mix(n.step(hidden, .05, .95), dark, (1, 1, 1)), "MULTIPLY")
        if round_:
            # Worn arrises are paler: where the rounded normal leaves the flat one.
            flat = n.add("ShaderNodeNewGeometry", (), 3)
            worn = n.step(n.add("ShaderNodeVectorMath", (flat, round_), 1, operation="DOT_PRODUCT"), .996, .93)
            colour = n.mix(n.math("MULTIPLY", worn, .38), colour, n.mix(1.0, colour, (1.9, 1.85, 1.75), "MULTIPLY"))
        lights = {"colour": n.add("ShaderNodeEmission", (colour,)), "surface": n.add("ShaderNodeEmission", (n.add("ShaderNodeCombineColor", (1.0, rough, metal)),))}
        bend = {"Normal": round_} if round_ else {}
        if height is not None:
            bend = {"Normal": n.add("ShaderNodeBump", {"Strength": 1.0, "Distance": depth, "Height": height, **bend})}
        lights["relief"] = n.add("ShaderNodeBsdfDiffuse", bend)
        end = n.tree.nodes.new("ShaderNodeOutputMaterial")
        out[name] = (mat, lambda what: n.tree.links.new(lights[what], end.inputs["Surface"]))

    def scan(n, name, metres, offset=(0, 0, 0)):
        """A scan by the picture coordinates, V along the grain."""
        uv = n.add("ShaderNodeVectorMath", (n.add("ShaderNodeUVMap", uv_map="UVMap"), (1 / metres,) * 3), operation="MULTIPLY")
        uv = n.add("ShaderNodeVectorMath", (uv, offset), operation="ADD")
        return n.add("ShaderNodeTexImage", (uv,), image=images[name])

    def boxed(n, name, metres, data=False):
        """A scan laid on from three sides."""
        if data:
            images[name].colorspace_settings.name = "Non-Color"
        where = n.add("ShaderNodeVectorMath", (n.add("ShaderNodeNewGeometry"), (1 / metres,) * 3), operation="MULTIPLY")
        return n.add("ShaderNodeTexImage", (where,), image=images[name], projection="BOX", projection_blend=.25)

    def grey(n, colour):
        return n.add("ShaderNodeRGBToBW", (colour,))

    def grade(n, colour, saturation, value):
        return n.add("ShaderNodeHueSaturation", {"Saturation": saturation, "Value": value, "Color": colour})

    def fibres(n, scale, stretch=.06):
        """Noise drawn out along the grain."""
        uv = n.add("ShaderNodeVectorMath", (n.add("ShaderNodeUVMap", uv_map="UVMap"), (1, stretch, 1)), operation="MULTIPLY")
        return n.add("ShaderNodeTexNoise", {"Vector": uv, "Scale": scale, "Detail": 5.0})

    def planed(tint, saturation, value, wet=.35, edge=.008):
        """Sawn and weathered wood: the planks' scan, regraded, streaked, dirty towards the ground."""
        def build(n):
            picture = scan(n, "planks", 1.9)
            colour = n.mix(1.0, grade(n, picture, saturation, value), tint, "MULTIPLY")
            streak = fibres(n, 60)
            colour = n.mix(n.math("MULTIPLY", n.step(streak, .52, .72), .55), colour, n.mix(1.0, colour, (.42, .38, .35), "MULTIPLY"))
            stain = n.step(n.noise(2.2, 5, 4.0), .52, .72)
            colour = n.mix(n.math("MULTIPLY", stain, wet), colour, n.mix(1.0, colour, (.45, .44, .42), "MULTIPLY"))
            relief = n.math("ADD", n.math("MULTIPLY", grey(n, picture), .5), n.math("MULTIPLY", streak, .5))
            return colour, n.lerp(stain, .86, .74), 0.0, relief, .010, edge
        return build

    def trunk(tint, value, metres=.9):
        def build(n):
            picture = scan(n, "bark", metres)
            colour = n.mix(1.0, grade(n, picture, .55, value), tint, "MULTIPLY")
            return colour, .95, 0.0, n.math("ADD", grey(n, picture), n.math("MULTIPLY", fibres(n, 40, .2), .3)), .030, None
        return build

    def peeled(n):
        """A trunk without its bark: silver-brown, checked along the grain."""
        streak, broad = fibres(n, 34, .05), fibres(n, 9, .12)
        checks = n.step(n.math("ABSOLUTE", n.math("SUBTRACT", fibres(n, 13, .035), .5)), .020, .0)
        colour = n.mix(broad, (.105, .068, .041), (.255, .180, .118))
        colour = n.mix(n.math("MULTIPLY", n.step(streak, .45, .7), .5), colour, (.085, .056, .036))
        colour = n.mix(n.math("MULTIPLY", checks, .85), colour, (.022, .016, .012))
        return colour, .90, 0.0, n.math("SUBTRACT", streak, checks), .018, None

    def stone(tint, saturation, value, moss=.0, metres=1.5, edge=.014):
        def build(n):
            picture, height = boxed(n, "rock", metres), boxed(n, "rockHeight", metres, True)
            colour = n.mix(1.0, grade(n, picture, saturation, value), tint, "MULTIPLY")
            fine = n.noise(26, 5, 2.0)
            colour = n.mix(n.math("MULTIPLY", n.step(fine, .54, .70), .35), colour, n.mix(1.0, colour, (.55, .54, .52), "MULTIPLY"))
            if moss:
                up = n.add("ShaderNodeSeparateXYZ", (n.add("ShaderNodeNewGeometry", (), 1),), 2)
                green = n.math("MULTIPLY", n.step(n.math("ADD", n.math("MULTIPLY", up, .22), n.noise(4.2, 6, 5.0)), .56, .72), moss)
                colour = n.mix(green, colour, n.mix(fine, (.036, .046, .020), (.085, .095, .040)))
            return colour, .92, 0.0, n.math("ADD", height, n.math("MULTIPLY", fine, .4)), .022, edge
        return build

    def ashlar(round_):
        """Coursed blocks: five courses in two metres, their joints shifted, so that modules tile."""
        def build(n):
            place = n.add("ShaderNodeNewGeometry")
            x, y, z = (n.add("ShaderNodeSeparateXYZ", (place,), k) for k in range(3))
            if round_:
                along = n.math("MULTIPLY", n.math("DIVIDE", n.math("ARCTAN2", y, x), math.tau), 6.0)
            else:
                # Whichever of the ground's two ways the face runs.
                facing = n.add("ShaderNodeSeparateXYZ", (n.add("ShaderNodeNewGeometry", (), 3),), 0)
                sideways = n.math("GREATER_THAN", n.math("ABSOLUTE", facing), .7)
                along = n.add("ShaderNodeMix", {0: sideways, 2: x, 3: y}, 0, data_type="FLOAT")
            brick = n.tree.nodes.new("ShaderNodeTexBrick")
            brick.offset, brick.offset_frequency, brick.squash = .5, 2, 1.0
            for key, value in {"Scale": 1.0, "Mortar Size": .011, "Mortar Smooth": .35, "Bias": 0.0, "Brick Width": 1.0 if round_ else .6667, "Row Height": .3333}.items():
                brick.inputs[key].default_value = value
            warp = n.math("MULTIPLY", n.math("SUBTRACT", n.noise(5, 3, 1.0), .5), .035)
            n.tree.links.new(n.add("ShaderNodeCombineXYZ", (n.math("ADD", along, warp), n.math("ADD", z, warp), 0.0)), brick.inputs["Vector"])
            brick.inputs["Color1"].default_value = (.80, .79, .76, 1)
            brick.inputs["Color2"].default_value = (1.12, 1.08, 1.0, 1)
            brick.inputs["Mortar"].default_value = (.42, .40, .36, 1)
            colour, rough, metal, height, depth, _ = stone((.80, .78, .74), .45, .74, .35)(n)
            joint = brick.outputs["Fac"]
            colour = n.mix(1.0, colour, brick.outputs["Color"], "MULTIPLY")
            streaks = n.add("ShaderNodeTexNoise", {"Vector": n.add("ShaderNodeVectorMath", (place, (5.0, 5.0, .5)), operation="MULTIPLY"), "Scale": 1.0, "Detail": 5.0})
            colour = n.mix(n.math("MULTIPLY", n.step(streaks, .50, .72), .45), colour, n.mix(1.0, colour, (.48, .49, .46), "MULTIPLY"))
            return colour, rough, metal, n.math("SUBTRACT", n.math("MULTIPLY", height, .6), n.math("MULTIPLY", joint, .9)), .030, None
        return build

    def ground(low, high, bed=0.0, metres=1.1):
        def build(n):
            picture, fine = boxed(n, "mud", metres), n.noise(14, 6, 2.0)
            colour = n.mix(n.step(n.math("ADD", n.math("MULTIPLY", grey(n, picture), 3.2), n.math("MULTIPLY", fine, .35)), .25, .75), low, high)
            if bed:
                layer = n.add("ShaderNodeTexNoise", {"Vector": n.add("ShaderNodeVectorMath", (n.add("ShaderNodeNewGeometry"), (.5, .5, 4.2)), operation="MULTIPLY"), "Scale": 1.0, "Detail": 3.0})
                colour = n.mix(n.math("MULTIPLY", n.step(layer, .44, .62), bed), colour, n.mix(1.0, colour, (1.75, 1.45, 1.10), "MULTIPLY"))
            return colour, .96, 0.0, n.math("ADD", grey(n, picture), n.math("MULTIPLY", fine, .5)), .035, None
        return build

    def rubble(n):
        """Broken stone too small to model: cells of every size, each its own grey."""
        place, parts = n.add("ShaderNodeNewGeometry"), []
        colour, height = n.mix(0.0, (.052, .046, .038), (0, 0, 0)), 0.0
        for scale, share in ((3.4, .10), (8.5, .13)):
            edge = n.add("ShaderNodeTexVoronoi", {"Vector": place, "Scale": scale}, 0, feature="DISTANCE_TO_EDGE")
            tone = grey(n, n.add("ShaderNodeTexVoronoi", {"Vector": place, "Scale": scale}, 1))
            stones = n.step(edge, .02, share)
            parts.append((stones, n.mix(tone, (.105, .096, .082), (.32, .30, .262))))
        for stones, tone in reversed(parts):
            colour = n.mix(stones, colour, tone)
            height = n.math("ADD", height, stones)
        return colour, .95, 0.0, height, .050, None

    def cloth(colour, stain, weave=140):
        def build(n):
            low = n.step(n.math("ADD", n.axis(2), n.math("MULTIPLY", n.noise(3.0, 5, 2.0), .5)), .72, .10)
            blots = n.step(n.noise(1.7, 6, 8.0), .48, .72)
            dirt = n.math("MAXIMUM", n.math("MULTIPLY", low, .7), n.math("MULTIPLY", blots, .45))
            thread = n.math("MULTIPLY", n.noise(weave, 2, 6.0), .08)
            folds = n.math("ADD", n.math("MULTIPLY", n.noise(4.5, 3, 1.0), .7), thread)
            shaded = n.mix(n.math("MULTIPLY", n.noise(8, 4, 3.0), .5), colour, n.mix(1.0, n.mix(0.0, colour, colour), (.74, .72, .70), "MULTIPLY"))
            return n.mix(dirt, shaded, stain), .95, 0.0, folds, .045, None
        return build

    def iron(polish, rust, rough=(.52, .88)):
        def build(n):
            spots = n.step(n.math("ADD", n.math("MULTIPLY", n.noise(14, 5, 1.0), .6), n.math("MULTIPLY", n.noise(60, 3, 4.0), .4)), .52 - rust * .10, .66 - rust * .10)
            colour = n.mix(n.noise(9, 4, 7.0), tuple(c * .72 for c in polish), polish)
            hammered = n.math("ADD", n.math("MULTIPLY", n.noise(26, 3, 9.0), .8), n.math("MULTIPLY", spots, .3))
            return n.mix(n.math("MULTIPLY", spots, .85), colour, (.095, .043, .020)), n.lerp(spots, *rough), n.lerp(spots, .80, .08), hammered, .005, .006
        return build

    def plain(colour, other, rough, metal=0.0, scale=30, depth=.004, edge=.006):
        def build(n):
            grain = n.noise(scale, 4, 3.0)
            return n.mix(n.step(grain, .38, .66), colour, other), rough, metal, grain, depth, edge
        return build

    def rope(n):
        """Strands laid round: slanting stripes over the picture coordinates."""
        uv = n.add("ShaderNodeUVMap", uv_map="UVMap")
        u, v = (n.add("ShaderNodeSeparateXYZ", (uv,), k) for k in (0, 1))
        lay = n.math("FRACT", n.math("ADD", n.math("MULTIPLY", u, 26.0), n.math("MULTIPLY", v, 22.0)))
        strand = n.math("SUBTRACT", 1.0, n.math("ABSOLUTE", n.math("SUBTRACT", n.math("MULTIPLY", lay, 2.0), 1.0)))
        full, hair = n.step(strand, 0.0, .8), n.noise(60, 3, 2.0)
        return n.mix(full, (.075, .052, .028), n.mix(hair, (.27, .20, .115), (.40, .31, .19))), .95, 0.0, n.math("ADD", full, n.math("MULTIPLY", hair, .3)), .008, None

    def wicker(n):
        uv = n.add("ShaderNodeUVMap", uv_map="UVMap")
        u, v = (n.add("ShaderNodeSeparateXYZ", (uv,), k) for k in (0, 1))
        rows = n.math("ABSOLUTE", n.math("SINE", n.math("MULTIPLY", v, 150.0)))
        over = n.step(n.math("SINE", n.math("ADD", n.math("MULTIPLY", u, 95.0), n.math("MULTIPLY", n.math("FLOOR", n.math("MULTIPLY", v, 47.7)), math.pi))), -.6, .6)
        height = n.math("MULTIPLY", rows, n.lerp(over, .55, 1.0))
        return n.mix(n.step(height, .10, .75), (.055, .034, .018), n.mix(n.noise(20, 3, 2.0), (.27, .165, .080), (.40, .27, .145))), .85, 0.0, height, .010, None

    def slate(n):
        place = n.add("ShaderNodeNewGeometry")
        x, y, z = (n.add("ShaderNodeSeparateXYZ", (place,), k) for k in range(3))
        turn = n.math("MULTIPLY", n.math("DIVIDE", n.math("ARCTAN2", y, x), math.tau), 26.0)
        course = n.math("FLOOR", n.math("DIVIDE", n.math("SUBTRACT", z, .40), .45))
        side = n.math("FRACT", n.math("ADD", turn, n.math("MULTIPLY", course, .5)))
        joint = n.step(n.math("ABSOLUTE", n.math("SUBTRACT", side, .5)), .46, .49)
        each = n.add("ShaderNodeTexWhiteNoise", {"Vector": n.add("ShaderNodeCombineXYZ", (n.math("FLOOR", n.math("ADD", turn, n.math("MULTIPLY", course, .5))), course, 0.0))}, 0, noise_dimensions="3D")
        colour = n.mix(each, (.060, .070, .084), (.118, .128, .142))
        colour = n.mix(n.math("MULTIPLY", n.step(n.noise(6, 5, 3.0), .52, .7), .4), colour, (.085, .090, .062))
        return n.mix(n.math("MULTIPLY", joint, .8), colour, (.022, .024, .028)), .72, 0.0, n.math("SUBTRACT", n.math("MULTIPLY", n.noise(20, 4, 1.0), .5), joint), .014, None

    def ice(cracked):
        """Clear ice with depths in it: blue-green below, white at the breaks, rimed where it is thin."""
        def build(n):
            place = n.add("ShaderNodeNewGeometry")
            deep, cloud = n.noise(1.7, 5, 2.0), n.noise(5.5, 6, 7.0)
            colour = n.mix(n.step(deep, .32, .70), (.050, .205, .300), (.260, .530, .640))
            colour = n.mix(n.math("MULTIPLY", n.step(cloud, .50, .74), .55), colour, (.66, .84, .90))
            def veins(scale, wide, shift):
                bent = n.add("ShaderNodeVectorMath", (place, n.add("ShaderNodeVectorMath", (n.add("ShaderNodeTexNoise", {"Vector": place, "Scale": 3.0, "Detail": 3.0}, 1), (.35, .35, .35)), operation="MULTIPLY")), operation="ADD")
                bent = n.add("ShaderNodeVectorMath", (bent, (shift, shift, shift)), operation="ADD")
                return n.step(n.add("ShaderNodeTexVoronoi", {"Vector": bent, "Scale": scale}, 0, feature="DISTANCE_TO_EDGE"), wide, 0.0)
            lines = veins(2.1, .020, 0.0)
            if cracked:
                lines = n.math("MAXIMUM", n.math("MAXIMUM", lines, veins(4.4, .050, 3.0)), n.math("MULTIPLY", veins(9.0, .06, 6.0), .7))
            colour = n.mix(n.math("MULTIPLY", lines, .85), colour, (.90, .97, 1.0))
            round_ = n.add("ShaderNodeBevel", {"Radius": .035}, samples=8)
            flat = n.add("ShaderNodeNewGeometry", (), 3)
            rime = n.step(n.add("ShaderNodeVectorMath", (flat, round_), 1, operation="DOT_PRODUCT"), .995, .90)
            colour = n.mix(n.math("MULTIPLY", rime, .75), colour, (.88, .96, 1.0))
            low = n.step(n.math("ADD", n.axis(2), n.math("MULTIPLY", cloud, .5)), .55, .10)
            colour = n.mix(n.math("MULTIPLY", low, .6), colour, (.80, .90, .95))
            rough = n.lerp(n.math("MAXIMUM", lines, n.math("MAXIMUM", rime, low)), .10, .55)
            return colour, rough, 0.0, n.math("ADD", n.math("MULTIPLY", cloud, .6), n.math("MULTIPLY", lines, -.6)), .020, .020
        return build

    paint("wood", planed((1.22, 1.02, .82), .92, 1.35))
    paint("greywood", planed((1.05, .98, .90), .55, 1.55))
    paint("timber", planed((.86, .66, .50), 1.0, .98))
    paint("split", planed((1.75, 1.38, 1.0), 1.0, 1.95, .1))
    paint("red", planed((1.12, .27, .20), .85, 1.15, .45))
    paint("bark", trunk((.92, .84, .74), .62))
    paint("logwood", peeled, .3)
    paint("char", trunk((.35, .33, .33), .20, .5))
    paint("sooty", stone((.42, .41, .41), .3, .40))
    paint("stone", stone((.78, .76, .72), .5, .72, .45))
    paint("rock", stone((.66, .64, .60), .45, .66, .30))
    paint("cutstone", stone((1.0, .97, .90), .45, .98, .12, 1.8, .02))
    paint("cutdark", stone((.42, .40, .36), .4, .55))
    paint("ore", stone((.60, .33, .22), .7, .58))
    paint("ashlar", ashlar(False), .1)
    paint("ashlarround", ashlar(True), .1)
    paint("slate", slate, .1)
    paint("spoil", rubble, .3)
    paint("earth", ground((.058, .038, .024), (.155, .105, .068), .55), .22)
    paint("soil", ground((.048, .031, .021), (.120, .080, .053)))
    paint("turf", ground((.036, .048, .016), (.115, .135, .046), 0.0, .7))
    paint("canvas", cloth((.50, .43, .315), (.21, .165, .11)), .22)
    paint("burlap", cloth((.36, .275, .165), (.16, .115, .070), 90))
    paint("redcloth", cloth((.27, .050, .034), (.10, .040, .028)))
    paint("blue", cloth((.055, .105, .215), (.040, .055, .085)))
    paint("bluecloth", cloth((.045, .110, .235), (.030, .050, .090)))
    paint("cream", cloth((.60, .53, .40), (.36, .29, .19)))
    paint("straw", cloth((.50, .37, .145), (.25, .17, .06), 60))
    paint("rope", rope, .04)
    paint("wicker", wicker, .05)
    paint("iron", iron((.105, .105, .110), 1.0))
    paint("worniron", iron((.36, .355, .35), .1, (.30, .70)))
    paint("steel", iron((.44, .45, .465), .15, (.30, .75)))
    paint("bronze", plain((.42, .275, .105), (.17, .165, .10), .42, .9, 22, .003))
    paint("leather", plain((.105, .058, .032), (.055, .032, .020), .72, 0.0, 34))
    paint("bone", plain((.44, .385, .275), (.24, .195, .125), .75))
    paint("bloody", plain((.095, .018, .012), (.045, .016, .012), .55))
    paint("clay", plain((.35, .155, .080), (.22, .098, .055), .70, 0.0, 9, .004))
    paint("apple", plain((.36, .060, .030), (.30, .19, .045), .42, 0.0, 14, .002, None))
    paint("poison", plain((.090, .260, .050), (.045, .150, .028), .12, 0.0, 9, .001, None))
    paint("ash", plain((.215, .205, .195), (.055, .050, .046), .98, 0.0, 16, .010, None))
    paint("void", lambda n: (n.mix(0.0, (.0065, .0055, .005), (0, 0, 0)), 1.0, 0.0, None, 0, None))
    # The game lets these two shine; the colour is what they are by day.
    paint("ember", lambda n: (n.mix(n.step(n.noise(30, 3, 5.0), .40, .60), (.055, .025, .018), (.90, .24, .040)), .9, 0.0, n.noise(30, 3, 5.0), .006, None))
    paint("glow", lambda n: (n.mix(0.0, (.95, .62, .24), (0, 0, 0)), .6, 0.0, None, 0, None))
    paint("ice", ice(False), .1, (.45, .62, .70))
    paint("crackedice", ice(True), .1, (.45, .62, .70))
    return out


# ---------------------------------------------------------------- what nobody sees

def bare(obj, standing, ground=()):
    """Takes away the faces no eye can reach: what lies inside a joint, against a board, or on the ground. Heaped ground, whose materials are ``ground``, stays whole."""
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bm.faces.ensure_lookup_table()
    tree = BVHTree.FromBMesh(bm)
    around = []
    for i in range(36):
        z = (i + .5) / 36
        turn, wide = i * 2.399963, math.sqrt(1 - z * z)
        around.append(Vector((wide * math.cos(turn), wide * math.sin(turn), z)))

    def seen(face):
        turn = Vector((0, 0, 1)).rotation_difference(face.normal).to_matrix()
        rays = [turn @ way for way in around]
        middle, corners = face.calc_center_median(), [v.co for v in face.verts]
        points = [middle] + [co.lerp(middle, .12) for co in corners]
        # A large face may be covered in the middle and at its corners and still show between.
        for i in range(min(60, int(face.calc_area() / .012))):
            a, b = corners[i % len(corners)], corners[(i + 1) % len(corners)]
            s, t = math.sqrt((i * .618034 + .31) % 1), (i * .754878 + .17) % 1
            points.append(middle.lerp(a.lerp(b, t), s * .97))
        for start in points:
            start = start + face.normal * .0015
            if standing and start.z < .004:
                continue
            for way in rays:
                if standing and way.z < -.02 and start.z / -way.z < 2.5:
                    continue
                if tree.ray_cast(start, way)[0] is None:
                    return True
        return False
    hidden = [face for face in bm.faces if face.material_index not in ground and not seen(face)]
    bmesh.ops.delete(bm, geom=hidden, context="FACES")
    bm.to_mesh(obj.data)
    bm.free()
    return len(hidden)


# ---------------------------------------------------------------- bake

def bake(objects, looks, name, size, half=2):
    """Unwraps the objects onto one atlas and bakes colour, relief and surface; the finished material's name is the atlas's."""
    scene = bpy.context.scene
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objects:
        obj.select_set(True)
        obj.data.uv_layers.active = obj.data.uv_layers.new(name="atlas")
    bpy.context.view_layer.objects.active = objects[0]
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=math.radians(60), island_margin=0)
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.average_islands_scale()
    bpy.ops.object.mode_set(mode="OBJECT")
    for obj in objects:
        layer = obj.data.uv_layers["atlas"].data
        uv = np.empty(len(layer) * 2)
        layer.foreach_get("uv", uv)
        layer.foreach_set("uv", uv * FINE.get(obj.name, 1.0))
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.pack_islands(margin=1.6 / size, margin_method="FRACTION", rotate=True, shape_method="CONCAVE")
    bpy.ops.object.mode_set(mode="OBJECT")
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 24
    scene.cycles.use_denoising = False
    images = {}
    for what, edge in (("colour", size), ("relief", size // half), ("surface", size // 4)):
        image = images[what] = bpy.data.images.new(f"{name}.{what}", edge, edge, alpha=False, is_data=what != "colour")
        for mat, show in looks.values():
            show(what)
            node = mat.node_tree.nodes.new("ShaderNodeTexImage")
            node.image = image
            mat.node_tree.nodes.active = node
        bpy.ops.object.bake(type="NORMAL" if what == "relief" else "EMIT", use_clear=True, margin=3)
        image.file_format = "PNG"
        image.pack()
    final = bpy.data.materials.new(name)
    final.use_nodes = True
    final.use_backface_culling = True
    tree = final.node_tree
    shader = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")

    def show(what):
        node = tree.nodes.new("ShaderNodeTexImage")
        node.image = images[what]
        return node.outputs[0]
    tree.links.new(show("colour"), shader.inputs["Base Color"])
    bend = tree.nodes.new("ShaderNodeNormalMap")
    tree.links.new(show("relief"), bend.inputs["Color"])
    tree.links.new(bend.outputs[0], shader.inputs["Normal"])
    split = tree.nodes.new("ShaderNodeSeparateColor")
    tree.links.new(show("surface"), split.inputs[0])
    tree.links.new(split.outputs[1], shader.inputs["Roughness"])
    tree.links.new(split.outputs[2], shader.inputs["Metallic"])
    # What shines keeps a material of its own, over the same atlas.
    lit = final.copy()
    lit.name = f"{name}.ember"
    shining = {looks[paint][0] for paint in ("ember", "glow")}
    for obj in objects:
        shines = [slot.material in shining for slot in obj.material_slots]
        index = [int(shines[f.material_index]) for f in obj.data.polygons]
        obj.data.materials.clear()
        obj.data.materials.append(final)
        if any(index):
            obj.data.materials.append(lit)
        obj.data.polygons.foreach_set("material_index", index)
        obj.data.attributes.remove(obj.data.attributes["shade"])
        obj.data.uv_layers.remove(obj.data.uv_layers["UVMap"])


# ---------------------------------------------------------------- standing wheat

def wheat_picture(edge=512):
    """A strip of ripe wheat a metre wide and 0.9 m high: straws that lean, drooping leaves, bearded ears."""
    r = np.random.RandomState(7)
    colour = np.zeros((edge, edge, 3))
    colour[:] = (.42, .30, .11)
    alpha = np.zeros((edge, edge))
    ys, xs = np.mgrid[0:edge, 0:edge] / edge

    def stroke(points, wide, tone, taper=1.0):
        """A line through ``points`` (0..1, up), wrapping at the sides so that the strip repeats."""
        nonlocal colour, alpha
        for k, (a, b) in enumerate(zip(points, points[1:])):
            for wrap in (-1, 0, 1):
                ax, ay, bx, by = a[0] + wrap, a[1], b[0] + wrap, b[1]
                if max(ax, bx) < -.05 or min(ax, bx) > 1.05:
                    continue
                dx, dy = bx - ax, by - ay
                t = np.clip(((xs - ax) * dx + (ys - ay) * dy) / (dx * dx + dy * dy + 1e-9), 0, 1)
                far = np.hypot(xs - ax - dx * t, ys - ay - dy * t)
                w = wide * (1 - (1 - taper) * (k + t) / (len(points) - 1))
                cover = np.clip((w - far) * edge + .5, 0, 1)
                light = np.clip(1.12 - .5 * far / np.maximum(w, 1e-6), .5, 1.15)[..., None]
                colour = colour * (1 - cover[..., None]) + np.array(tone) * light * cover[..., None]
                alpha = np.maximum(alpha, cover)

    for i in range(58):
        x, top = (i + r.uniform(-.4, .4)) / 58, r.uniform(.70, .90)
        lean = r.uniform(-.05, .05)
        deep = .55 + .45 * (i % 3) / 2
        green = r.uniform(0, .35)
        straw = np.array((.50, .36, .125)) * (1 - green) + np.array((.30, .31, .09)) * green
        points = [(x + lean * t * t, top * t) for t in np.linspace(0, 1, 6)]
        stroke(points, .0036, straw * deep, .75)
        if i % 2 == 0:
            y, side = r.uniform(.12, .45), r.choice((-1, 1))
            base = x + lean * (y / top) ** 2
            stroke([(base, y), (base + side * .035, y + .10), (base + side * .085, y + .11), (base + side * .12, y + .03)], .0062, straw * deep * .85, .15)
        ear = [(x + lean + side * .010 * k * k, top + .022 * k) for k, side in ((k, np.sign(lean) or 1) for k in range(6))]
        stroke(ear, .0095, np.array((.62, .43, .15)) * deep, .55)
        for k in range(1, 6):
            ex, ey = ear[k]
            for side in (-1, 1):
                stroke([(ex, ey - .01), (ex + side * .016, ey + .045)], .0012, np.array((.70, .53, .24)) * deep, .3)
    rgba = np.concatenate([np.clip(colour, 0, 1) ** (1 / 2.2), alpha[..., None]], -1).astype(np.float32)
    image = bpy.data.images.new(f"{MATERIAL}.wheat", edge, edge, alpha=True)
    image.pixels.foreach_set(rgba.ravel())
    image.file_format = "PNG"
    image.pack()
    return image


def wheat(ridge):
    """2.09 m of standing wheat on its ``ridge``, which goes into it: cards along and across the row, their normals up as the field's.
    The coarser levels are made here, since cards are fewer rather than simplified."""
    image = wheat_picture()
    mat = bpy.data.materials.new(f"{MATERIAL}.wheat")
    mat.use_nodes = True
    shader = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    node = mat.node_tree.nodes.new("ShaderNodeTexImage")
    node.image = image
    mat.node_tree.links.new(node.outputs[0], shader.inputs["Base Color"])
    mat.node_tree.links.new(node.outputs[1], shader.inputs["Alpha"])
    shader.inputs["Roughness"].default_value = .9
    r = np.random.RandomState(3)
    made, long = [], 1.045
    for name, cards in (
        ("crop-wheat", [(0, z, 0, long, .80 + .06 * k, .03 * (k - 1)) for k, z in enumerate((-.17, -.02, .14))] + [(x, 0, 58 + 60 * (k % 2), .36, .86, 0) for k, x in enumerate((-.82, -.42, 0, .40, .80))]),
        ("crop-wheat.lod1", [(0, 0, 0, long, .88, 0), (-.5, 0, 62, .36, .86, 0), (.5, 0, 118, .36, .86, 0)]),
        ("crop-wheat.lod2", [(0, 0, 0, long, .88, 0)]),
    ):
        verts, faces, uvs = [], [], []
        for x, z, turn, half, high, bend in cards:
            c, s, u0 = math.cos(math.radians(turn)), math.sin(math.radians(turn)), r.uniform(0, 1)
            first = len(verts)
            for row, (t, out) in enumerate(((0, 0), (.5, .3), (1, 1))):
                for side in (-1, 1):
                    verts.append((x + side * half * c - bend * out * s, -(z + side * half * s) - bend * out * c, .06 + high * t))
                    uvs.append((u0 + side * half / 1.0, t * .995))
            for row in range(2):
                a = first + row * 2
                faces.append((a, a + 1, a + 3, a + 2))
        mesh = bpy.data.meshes.new(name)
        mesh.from_pydata(verts, [], faces)
        layer = mesh.uv_layers.new(name="atlas")
        for loop in mesh.loops:
            layer.data[loop.index].uv = uvs[loop.vertex_index]
        mesh.materials.append(mat)
        mesh.normals_split_custom_set([(0, -.35, .94)] * len(mesh.loops))
        obj = bpy.data.objects.new(name, mesh)
        bpy.context.scene.collection.objects.link(obj)
        soil = ridge.copy()
        soil.data = ridge.data.copy()
        bpy.context.scene.collection.objects.link(soil)
        bpy.ops.object.select_all(action="DESELECT")
        bpy.context.view_layer.objects.active = soil
        soil.select_set(True)
        if len(made):
            fewer = soil.modifiers.new("fewer", "DECIMATE")
            fewer.ratio = (.4, .14)[len(made) - 1]
            bpy.ops.object.modifier_apply(modifier="fewer")
        obj.select_set(True)
        bpy.context.view_layer.objects.active = obj
        bpy.ops.object.join()
        obj.data.validate()
        made.append(obj)
    bpy.data.objects.remove(ridge)
    return made


# ---------------------------------------------------------------- all of it

def build(images, functions, Nodes, names=None, size=ATLAS):
    looks, objects, extras = paints(Nodes, images), [], {}
    chosen = [name for name in functions if not names or name in names]
    for index, name in enumerate(chosen):
        piece = functions[name]()
        extras[name], used = piece.extras, piece.paints
        obj = piece.finish()
        for paint in used:
            obj.data.materials.append(looks[paint][0])
        bare(obj, not name.startswith(LOOSE), {k for k, paint in enumerate(used) if paint in ("spoil", "earth", "turf", "soil")})
        obj.data.set_sharp_from_angle(angle=math.radians(44))
        # Apart while they are painted: a piece shades only itself. A turret's courses run about its own axis, so it stays at a multiple.
        obj.location = (0, 0, 0) if name.startswith("turret") else ((index % 9 + 1) * 24, (index // 9) * 24, 0)
        objects.append(obj)
    turrets = [obj for obj in objects if obj.name.startswith("turret")]
    # Two things about one axis would shade each other: each is painted with the others hidden far above.
    for k, obj in enumerate(turrets):
        obj.location = (0, 0, k * 60)
    clear = [obj for obj in objects if obj.name.startswith("ice-")]
    large = [obj for obj in objects if obj.name in LARGE]
    small = [obj for obj in objects if obj not in clear and obj not in large]
    for group, name, edge in ((small, MATERIAL, size), (large, f"{MATERIAL}.large", size), (clear, f"{MATERIAL}.ice", ICE_ATLAS)):
        if group:
            bake(group, looks, name, edge)
    for obj in objects:
        obj.location = (0, 0, 0)
        unit = extras[obj.name].get("unit")
        if unit:
            # A board fills the cube of one once it is painted at its own size.
            co = np.empty(len(obj.data.vertices) * 3)
            obj.data.vertices.foreach_get("co", co)
            obj.data.vertices.foreach_set("co", (co.reshape(-1, 3) / (unit[0], unit[2], unit[1])).ravel())
            obj.data.update()
    ridge = next((obj for obj in objects if obj.name == "crop-ridge"), None)
    if ridge:
        objects.remove(ridge)
        for obj in wheat(ridge):
            objects.append(obj)
            extras[obj.name] = {}
    return objects, extras


def generate(output_path, arguments, inputs):
    if set(arguments) - {"names"} != {"schemaVersion"} or arguments["schemaVersion"] != 1:
        raise ValueError("greyhaven_workings takes schemaVersion 1 and names")
    if set(inputs) != {"parts", "shapes", "halls", "nodes", *IMAGES}:
        raise ValueError(f"greyhaven_workings takes the inputs parts, shapes, halls, nodes, {', '.join(IMAGES)}")
    shapes, Nodes = inputs.load_source("shapes"), inputs.load_source("nodes")["Nodes"]
    functions = inputs.load_source("parts")["pieces"](shapes["shapes"](inputs.load_source("halls")["Piece"]), shapes["place"])
    bpy.ops.wm.read_factory_settings(use_empty=True)
    objects, extras = build({name: bpy.data.images.load(inputs[name]) for name in IMAGES}, functions, Nodes, arguments.get("names"))
    bpy.ops.object.select_all(action="DESELECT")
    pieces = {}
    for obj in objects:
        obj.select_set(True)
        obj.data.calc_loop_triangles()
        P = np.array([v.co for v in obj.data.vertices])[:, (0, 2, 1)] * (1, 1, -1)
        pieces[obj.name] = {"triangles": len(obj.data.loop_triangles), "bounds": {"min": P.min(0).round(4).tolist(), "max": P.max(0).round(4).tolist()}, **extras[obj.name]}
    bpy.ops.export_scene.gltf(
        filepath=output_path, export_format="GLB", use_selection=True, export_yup=True, export_texcoords=True, export_normals=True, export_tangents=True,
        export_vertex_color="NONE", export_image_format="AUTO", export_animations=False, export_cameras=False, export_lights=False, export_extras=False)
    return {"recipe": RECIPE, "unit": "meter", "axes": "right-handed-y-up", "pieces": pieces, "triangleCount": sum(p["triangles"] for p in pieces.values())}
