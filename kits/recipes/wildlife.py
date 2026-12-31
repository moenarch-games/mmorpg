"""Greyhaven wildlife: a stag, a doe, a fox, a rabbit, a crow, a duck, a heron and a songbird for Greyhaven's woods,
meadows and river, and the hostile Timber Wolf, Grain Rat, giant cave spider and marsh lurker with combat clips, and a
marsh adder with its own clip set. The boar, the bear (#961), the badger, the lynx and the highland ram (#1298) are built by
``wildlife_beasts.py``.

The stag, doe, fox and wolf come from CC0 Quaternius *Ultimate Animated Animals* (``Stag.glb``, ``Deer.glb``,
``Fox.glb``, ``Wolf.glb``) and the rat from CC0 Quaternius *Easy Enemy* (``Rat.glb``), each the declared ``source``
input; the recipe keeps their skinned mesh, armature and the clips in ``SOURCE_CLIPS`` (``Eating`` ships as ``Eat``).
The stag's antlers are parented to its head bone in the source, so they are bound to that bone as a second skinned
mesh. No CC0 Quaternius rabbit or bird exists, so those five are original: low-poly rigid parts on a small
armature, every vertex weighted fully to one bone, with scripted ``Idle``, ``Walk`` and ``Eat`` loops, and a ``Fly``
wingbeat loop on the four birds.

The wolf and rat also fight (#715): a looping in-place ``Run`` and the one-shot ``Attack_A``, ``Attack_B``,
``Hit``, ``Death`` and ``Alert``. They reuse their
authored source clips where one fits (``Gallop``, ``Death``, ``Rat_Run``, ``Rat_Death``) and otherwise are ``LAYERED``:
a source clip, re-timed by a piecewise-linear warp, with a scripted additive pose baked on every frame (a bite's shake,
a leap, a swipe, a snarl). ``CONTACT_FRAMES`` names the frame each attack lands.

The giant cave spider and marsh lurker (#722) are hostile only, with the full combat set scripted on their rigs. The
spider's eight legs and the lurker's four are placed each frame by a two-bone solve (``spider_feet``, ``lurker_feet``) so
their feet stay planted while the body rears, lunges or leaps.

The spider, marsh lurker and river crayfish wear simple meshes with their detail in baked maps and the doe a painted coat
(#968, docs/kit-standard.md#creatures-and-characters), made by the declared Python input ``sculpts``
(``wildlife_sculpts.py``) with the shared skinned bake (``bake``) and the monsters recipe's sculpting tools
(``monsters``): one material each. The spider's shape is its ``source``'s, the CC0 Quaternius *Easy Enemy* spider. Where
they are thrown over or die (``FALLS``) each frame is measured and the body lifted out of the ground or let down onto it.

The bog toad, cave bat and marsh adder (below) wear bodies of the same kind (#1299), made by the input ``bodies``
(``wildlife_bodies.py``) round the rigs this recipe builds.

The marsh adder (#778) is hostile and original too, with its own clip set: one smooth tube on a fourteen-bone spine posed from joint positions (``adder_assemble``), resting coiled, slithering along a fixed
path, rearing to warn and striking. ``root_motion`` names how far a consumer moves the root under the travelling clips.

The giant river crayfish and bog toad (#783) are original too and carry the combat set: the crayfish's eight
walking legs are placed by the spider's solve (``solve_feet``) and its two differentiated claws open by their outer finger,
and the toad's legs are solved to its hands and ankles while its throat pouch, the one scaled bone, pumps and swells before
it spits.

The giant cave bat (#784) is original and hostile with its own clip set: it hangs at its roost (``Perch``), launches,
hovers, flies, dives in three chained clips (``Dive_Windup``, ``Dive_Contact``, ``Dive_Recover``) and lands back. Its
leather membranes are weighted between the wing bones, with helper bones (``BAT_MEMBRANE``) posed every frame inside the
widest one so it folds with the wing. Its origin is its centre, not the ground, and ``bat_flight`` measures where it
hangs and lies for the consumer.

The farm-animals recipe (``farm_animals.py``) is a declared Python input named ``farm``; this recipe reuses its rig
builder, clip keying and measuring helpers and its conventions (docs/greyhaven-farm-animals.md): a root node
``greyhaven.wild.<animal>`` scales the animal to its Greyhaven height in metres (measured at the first Idle frame), turns
its head to glTF +Z and puts the centre of its footprint on the ground at the origin. Every clip loops in place. There is
no randomness.

``prepare(animal, source_path)`` also runs in a live Blender session after ``use_farm(module dict of farm_animals.py)``
and, for the ``BAKED`` animals, ``use_sculpts(module dicts of wildlife_sculpts.py, monsters.py, skinned_bake.py and, for
the ``BODIED``, wildlife_bodies.py)`` (``source_path`` is ``None`` for the authored animals but the spider).
"""
import bisect
import math

import bpy
from mathutils import Matrix, Quaternion, Vector

FPS = 24
SHARED = ("Rig", "key_pose", "wave", "slot_for", "bounds", "principled_from_diffuse")
UAA_CLIPS = {"Idle": "Idle", "Walk": "Walk", "Eat": "Eating"}
# Shipped clip -> source clip (the source's action name after its "<armature>|" prefix), kept as authored.
SOURCE_CLIPS = {
    "stag": {**UAA_CLIPS, "Run": "Gallop"}, "doe": UAA_CLIPS, "fox": UAA_CLIPS,
    "wolf": {**UAA_CLIPS, "Run": "Gallop", "Death": "Death"},
    "rat": {"Idle": "Rat_Idle", "Walk": "Rat_Walk", "Run": "Rat_Run", "Death": "Rat_Death"},
}
# height: metres at the top of the idle pose, antlers and ears included. turn: degrees about Blender +Z to face glTF +Z.
ANIMALS = {
    "stag": {"format": "glb", "turn": 0.0, "height": 2.0},
    "doe": {"format": "glb", "turn": 0.0, "height": 1.45},
    "fox": {"format": "glb", "turn": 0.0, "height": 0.5},
    "wolf": {"format": "glb", "turn": 0.0, "height": 0.9},
    "rat": {"format": "glb", "turn": 0.0, "height": 0.3},
    "rabbit": {"format": "authored", "turn": -90.0, "height": 0.3},
    "crow": {"format": "authored", "turn": -90.0, "height": 0.3},
    "duck": {"format": "authored", "turn": -90.0, "height": 0.36},
    "heron": {"format": "authored", "turn": -90.0, "height": 0.95},
    "songbird": {"format": "authored", "turn": -90.0, "height": 0.17},
    "spider": {"format": "authored", "turn": -90.0, "height": 0.45},
    "marsh-lurker": {"format": "authored", "turn": -90.0, "height": 0.3},
    # Authored at life size (scale 1); it rests coiled and moves by Slither_Loop.
    "marsh-adder": {"format": "authored", "turn": -90.0, "height": None, "rest": "Idle_Coil_Loop", "move": "Slither_Loop"},
    "river-crayfish": {"format": "authored", "turn": -90.0, "height": 0.32},
    "bog-toad": {"format": "authored", "turn": -90.0, "height": 0.35},
    # Authored at life size (scale 1) with its origin at its centre, not on the ground: it flies (#784).
    "cave-bat": {"format": "authored", "turn": -90.0, "height": None, "rest": "Idle", "move": "Fly", "origin": "body"},
}
BIRDS = ("crow", "duck", "heron", "songbird")
HOSTILE = ("wolf", "rat", "spider", "marsh-lurker", "marsh-adder", "river-crayfish", "bog-toad", "cave-bat")
# The hit reactions mmorpg's zone plays (#945, mmorpg #1627): a flinch from a blow on the beast's left or right, a stagger
# from a critical blow and a knockback that throws it down and lets it scramble back up. The names are mmorpg's; the glTF
# export orders clips by name ignoring case, so these sit between Hit and Idle, and consumers look clips up by name.
REACTIONS = ("hit_flinch_left", "hit_flinch_right", "hit_stagger", "hit_knockback")
# Frames (24 fps) of each beast's flinch, stagger and knockback: the rat and spider are quick.
REACTION_FRAMES = {"wolf": (14, 22, 30), "rat": (12, 20, 26), "spider": (12, 20, 28),
                   "marsh-lurker": (14, 22, 30)}
# One-shot clips; every other clip loops.
ONE_SHOT = ("Attack_A", "Attack_B", "Hit", "Death", "Alert", "Strike", "Strike_Recover",
            "Launch", "Land", "Dive_Windup", "Dive_Contact", "Dive_Recover", *REACTIONS)


def reaction_frames(animal):
    """``animal``'s reaction clips -> frames, for ``CLIP_FRAMES`` and ``LAYERED``."""
    flinch, stagger, knockback = REACTION_FRAMES[animal]
    return {"hit_flinch_left": flinch, "hit_flinch_right": flinch, "hit_stagger": stagger, "hit_knockback": knockback}


# The animals whose surface is baked: wildlife_sculpts.py models or paints the first four (#968; the spider's starts from a CC0
# mesh) and wildlife_bodies.py the other three (#1299).
SCULPTED = ("marsh-lurker", "spider", "river-crayfish")
BODIED = ("bog-toad", "cave-bat", "marsh-adder")
BAKED = (*SCULPTED, "doe", *BODIED)
SOURCED = ("spider", *(name for name, spec in ANIMALS.items() if spec["format"] != "authored"))


def use_farm(farm):
    """Bind the farm-animals recipe's shared helpers (its module dict) into this module."""
    globals().update({name: farm[name] for name in SHARED})


paint_doe = None  # until ``use_sculpts``


def use_sculpts(sculpts, monsters, bake, bodies=None):
    """Bind the baked bodies (the module dicts of wildlife_sculpts.py and, for ``BODIED``, wildlife_bodies.py) and hand them the
    shared skinned bake and the monsters recipe's sculpting tools."""
    monsters["use_tools"](bake)
    sculpts["use_tools"]({**monsters, **bake})
    globals().update({name: sculpts[name] for name in ("sculpt", "paint_doe")})
    if bodies:
        bodies["use_tools"]({**monsters, **bake, **sculpts})
        globals()["body"] = bodies["body"]


def validate(p, inputs):
    if type(p) is not dict or set(p) != {"schemaVersion", "animal"} or p["schemaVersion"] != 1 or p["animal"] not in ANIMALS:
        raise ValueError(f"wildlife takes schemaVersion 1 and an animal of {sorted(ANIMALS)}")
    animal = p["animal"]
    baking = {"sculpts", "monsters", "bake"} | ({"bodies"} if animal in BODIED else set())
    expected = {"farm"} | ({"source"} if animal in SOURCED else set()) | (baking if animal in BAKED else set())
    # the doe also runs without her coat, in her source's flat colours, for scripts/build-wildlife-coat.ts
    if set(inputs) != expected and not (animal == "doe" and set(inputs) == expected - baking):
        raise ValueError(f"wildlife animal {p['animal']} takes exactly the inputs {sorted(expected)}")


# ---------------------------------------------------------------- sourced animals

def load_source(animal, source_path):
    before_objects, before_actions = set(bpy.data.objects), set(bpy.data.actions)
    bpy.ops.import_scene.gltf(filepath=source_path)
    loaded = [obj for obj in bpy.data.objects if obj not in before_objects]
    armature = next(obj for obj in loaded if obj.type == "ARMATURE")
    # Bind meshes parented to a single bone (the stag's antlers) as skinned meshes weighted fully to that bone.
    for obj in [o for o in loaded if o.type == "MESH" and o.parent == armature and o.parent_type == "BONE"]:
        world = obj.matrix_world.copy()
        bone = obj.parent_bone
        obj.parent_type = "OBJECT"
        obj.matrix_world = world
        group = obj.vertex_groups.new(name=bone)
        group.add([v.index for v in obj.data.vertices], 1.0, "REPLACE")
        obj.modifiers.new("Armature", "ARMATURE").object = armature
    bpy.context.view_layer.update()
    meshes = sorted((obj for obj in loaded if obj.type == "MESH" and obj.find_armature() == armature), key=lambda o: o.name)
    if not meshes:
        raise ValueError(f"{animal}: no mesh is skinned to {armature.name}")
    keep = set(meshes) | {armature}
    parent = armature.parent
    while parent:
        keep.add(parent)
        parent = parent.parent
    for obj in loaded:
        if obj not in keep:
            bpy.data.objects.remove(obj)
    sources = {a.name.split("|")[-1]: a for a in bpy.data.actions if a not in before_actions}
    actions = {name: sources[source] for name, source in SOURCE_CLIPS[animal].items()}
    if animal in LAYERED:
        actions.update(layer_clips(animal, armature, sources))
    for action in [a for a in sources.values() if a not in actions.values()]:
        bpy.data.actions.remove(action)
    for material in {slot.material for mesh in meshes for slot in mesh.material_slots if slot.material}:
        principled_from_diffuse(material)
    return armature, meshes, actions


# ---------------------------------------------------------------- layered source clips (#715)

# Source rigs (Quaternius glTF imports) in armature space: up is -Y and the head faces -Z. Rotations name an axis:
# "P" pitches (positive tips a forward-pointing bone nose-down, a hanging leg backward), "W" yaws, "R" rolls. "loc"
# moves a bone by (forward, up, lateral) in rig heights (the spread of the rest bone heads along up).
SOURCE_AXES = {"P": (1, 0, 0), "W": (0, -1, 0), "R": (0, 0, -1)}
FORWARD, UP, LATERAL = Vector((0, 0, -1)), Vector((0, -1, 0)), Vector((1, 0, 0))
# Shipped clip -> (source clip, warp: ((frame, source frame), ...) piecewise linear from 0 to the clip's last frame). A warp
# key may name its own source clip, (frame, source frame, source clip); between keys of two clips the base pose blends
# from one to the other (#782).
LAYERED = {
    "wolf": {
        "Attack_A": ("Attack", ((0, 0), (10, 10), (15, 20), (21, 32))),
        "Attack_B": ("Attack", ((0, 0), (9, 5), (14, 9), (17, 20), (25, 32))),
        "Hit": ("Idle_HitReact_Left", ((0, 0), (8, 16))),
        "Alert": ("Idle", ((0, 0), (20, 20))),
        # Hit reactions (#945): the source's flinches, the snap to the peak sharpened (its "_Right" recoils to the wolf's right,
        # so it answers a blow from the left); the stagger over the idle; the knockback is the source's death up to where the
        # wolf lies on its side, held, then blended back into the idle stance as it scrambles up. Keyed after the older clips
        # (layer_clips), which therefore stay as they were.
        "hit_flinch_left": ("Idle_HitReact_Right", ((0, 0), (2, 4), (14, 16))),
        "hit_flinch_right": ("Idle_HitReact_Left", ((0, 0), (2, 4), (14, 16))),
        "hit_stagger": ("Idle", ((0, 0), (22, 22))),
        "hit_knockback": ("Death", ((0, 0, "Death"), (9, 13, "Death"), (13, 15, "Death"), (23, 0, "Idle"), (30, 0, "Idle"))),
    },
    "stag": {
        "Attack_A": ("Idle", ((0, 0, "Idle"), (7, 7, "Idle"), (8, 0, "Gallop"), (14, 10, "Gallop"), (15, 0, "Idle"), (32, 17, "Idle"))),
        "Attack_B": ("Idle", ((0, 0), (26, 26))),
        "Hit": ("Idle_HitReact_Left", ((0, 0), (12, 11))),
        "Alert": ("Idle", ((0, 0), (24, 24))),
        "Death": ("Death", ((0, 0), (26, 26))),
    },
    "rat": {
        "Eat": ("Rat_Idle", ((0, 0), (48, 57))),
        "Attack_A": ("Rat_Attack", ((0, 0), (10, 10), (18, 16))),
        "Attack_B": ("Rat_Idle", ((0, 0), (24, 24))),
        "Hit": ("Rat_Idle", ((0, 0), (8, 8))),
        "Alert": ("Rat_Idle", ((0, 0), (20, 20))),
        # Hit reactions (#945), keyed after the older clips like the wolf's.
        "hit_flinch_left": ("Rat_Idle", ((0, 0), (12, 12))),
        "hit_flinch_right": ("Rat_Idle", ((0, 0), (12, 12))),
        "hit_stagger": ("Rat_Idle", ((0, 0), (20, 20))),
        "hit_knockback": ("Rat_Death", ((0, 0, "Rat_Death"), (7, 15, "Rat_Death"), (11, 17, "Rat_Death"), (20, 0, "Rat_Idle"), (26, 0, "Rat_Idle"))),
    },
}
# The frame each attack lands (the bite closes, the swipe or the tusks connect), for the zone's creature melee.
CONTACT_FRAMES = {
    "wolf": {"Attack_A": 9, "Attack_B": 14},
    "rat": {"Attack_A": 10, "Attack_B": 12},
    "stag": {"Attack_A": 15, "Attack_B": 13},
    "spider": {"Attack_A": 9, "Attack_B": 14},
    "marsh-lurker": {"Attack_A": 8, "Attack_B": 14},
    "marsh-adder": {"Strike": 5},
    "river-crayfish": {"Attack_A": 18, "Attack_B": 12},
    "bog-toad": {"Attack_A": 13, "Attack_B": 14},
    "cave-bat": {"Dive_Contact": 8},
}


def curve(x, *keys):
    """Smoothstep through ``keys`` ((x, value), ...); constant outside them."""
    if x <= keys[0][0]:
        return keys[0][1]
    for (x0, v0), (x1, v1) in zip(keys, keys[1:]):
        if x <= x1:
            s = (x - x0) / (x1 - x0)
            return v0 + (v1 - v0) * s * s * (3 - 2 * s)
    return keys[-1][1]


def warped(warp, frame):
    for (t0, s0), (t1, s1) in zip(warp, warp[1:]):
        if frame <= t1:
            return s0 + (s1 - s0) * (frame - t0) / (t1 - t0)
    return warp[-1][1]


# ---------------------------------------------------------------- hit reactions (#945)

# Every beast's reactions are keyed on one canonical timeline (frames at 24 fps), stretched to its own REACTION_FRAMES:
# the flinch snaps to its peak in two frames and settles by 14; the stagger is thrown back at 2, stumbles and sways, finds
# its feet by 17 and settles by 22; the knockback is thrown at 2, down on its side from 7 to 14, scrambling up from 14 and
# standing by 21, shakes itself off and settles by 30. Each one ends on the beast's rest (idle) stance.
REACTION_CANON = {"hit_flinch_left": 14, "hit_flinch_right": 14, "hit_stagger": 22, "hit_knockback": 30}


def reaction_time(animal, clip, frame_or_u, unit=False):
    """The canonical reaction frame of ``frame_or_u`` (a frame of ``animal``'s clip, or with ``unit`` its 0..1 phase)."""
    u = frame_or_u if unit else frame_or_u / reaction_frames(animal)[clip]
    return u * REACTION_CANON[clip]


def flinch_side(clip):
    """Which way a flinch recoils, away from the blow: +1 to the beast's left (struck on its right), -1 to its right."""
    return -1 if clip == "hit_flinch_left" else 1


def flinch_curves(c):
    """A flinch's body ``jolt`` (snaps to its peak at 2, a small rebound past rest, settles by 14) and the head's ``whip``,
    which trails the body by a frame."""
    jolt = curve(c, (0, 0), (2, 1), (4, 0.7), (9, -0.15), (12, 0.03), (14, 0))
    whip = curve(c, (0, 0), (1, 0.25), (3, 1), (6, 0.3), (10, -0.12), (14, 0))
    return jolt, whip


def stepping(c, moves):
    """A foot's (offset, lift) stepping through ``moves`` ((start, end, offset reached, lift height), ...) in order."""
    at = 0.0
    for start, end, to, lift in moves:
        if c >= end:
            at = to
            continue
        if c > start:
            s = (c - start) / (end - start)
            return at + (to - at) * s * s * (3 - 2 * s), lift * math.sin(math.pi * s)
        break
    return at, 0.0


def wolf_reaction(clip, t):
    """The wolf's hit reactions over its source clips (LAYERED), in the source rig's axes: "R" positive tips its back to its
    right, "W" positive turns its head to its left, the lateral move is to its left."""
    c = reaction_time("wolf", clip, t)
    ears = lambda v: {"Ear1.L": [("P", v)], "Ear1.R": [("P", v)]}
    if clip in ("hit_flinch_left", "hit_flinch_right"):
        # The source flinch, given the whole body: the trunk is knocked sideways off its planted feet and leans away, the
        # ears pin back and the tail tucks.
        s = flinch_side(clip)
        jolt, whip = flinch_curves(c)
        return {"Body": [("loc", (-0.04 * jolt, -0.03 * jolt, s * 0.1 * jolt)), ("R", -s * 14 * jolt), ("W", s * 10 * jolt)],
                "Neck1": [("W", s * 14 * whip)], "Head": [("W", s * 16 * whip), ("P", -12 * whip)],
                "Tail1": [("P", -25 * jolt), ("W", -s * 20 * whip)], **ears(curve(c, (0, 0), (2, -50), (9, -30), (14, 0)))}
    if clip == "hit_stagger":
        # A critical blow to the face: the head snaps up and back, the wolf rears off its forefeet and is driven back a step,
        # lands heavily, sways with its head shaking as if dazed, and steps back up to where it stood.
        impact = curve(c, (0, 0), (2, 1), (6, 0.85), (12, 0.25), (17, 0))
        rear = curve(c, (0, 0), (2, 1), (5, 0.75), (8, 0))
        slam = curve(c, (7, 0), (8.5, 1), (12, 0))
        sway = math.sin(2 * math.pi * (c - 3) / 8) * curve(c, (2, 0), (5, 1), (14, 0.5), (19, 0))
        daze = math.sin(2 * math.pi * (c - 4) / 6) * curve(c, (4, 0), (7, 1), (14, 1), (19, 0))
        back = curve(c, (0, 0), (3, -0.1), (12, -0.1), (18, 0))
        pose = {"Body": [("loc", (back, 0.05 * rear - 0.035 * slam, 0.03 * sway)), ("P", -16 * rear + 7 * slam), ("R", 9 * sway)],
                "Neck1": [("P", -16 * impact)], "Head": [("P", -16 * impact + 10 * slam), ("W", 14 * daze), ("R", 12 * daze)],
                "Tail1": [("P", -30 * impact)], **ears(-55 * impact)}
        for foot, moves in (("IKFrontLeg.L", ((1, 7, -0.1, 0.16), (13, 17, 0, 0.05))), ("IKFrontLeg.R", ((1.5, 7.5, -0.1, 0.14), (14, 18, 0, 0.05))),
                            ("IKBackLeg.L", ((2, 6, -0.1, 0.06), (12, 16, 0, 0.05))), ("IKBackLeg.R", ((3, 7, -0.1, 0.05), (13.5, 17.5, 0, 0.05)))):
            at, lift = stepping(c, moves)
            pose[foot] = [("loc", (at, lift, 0))]
        return pose
    # Knockback: the source's death throws the wolf onto its side and its get-up blends back to the idle; on top, the blow
    # snaps the head back, the head comes up first as the forelegs push, and once up it shakes itself off nose to tail.
    hit = curve(c, (0, 0), (1.5, 1), (4, 0))
    push = curve(c, (13, 0), (16, 1), (20, 1), (23, 0))
    shake = math.sin(2 * math.pi * (c - 23) / 2.5) * curve(c, (23, 0), (24, 1), (27, 1), (30, 0))
    return {"Body": [("R", 7 * shake), ("loc", (0, 0.04 * push, 0))], "Torso": [("R", -6 * shake)], "Neck1": [("P", -14 * push), ("R", -8 * shake)],
            "Head": [("P", -24 * hit - 10 * push), ("R", 16 * shake)], "Tail1": [("W", 22 * shake)],
            **ears(-50 * hit + 25 * shake)}


def rat_reaction(clip, t):
    """The rat's hit reactions over its idle and death (LAYERED), in the source rig's axes like the wolf's."""
    c = reaction_time("rat", clip, t)
    if clip in ("hit_flinch_left", "hit_flinch_right"):
        # A startled jump away from the blow (#953): the trunk is flung sideways and up off its feet and rolls away, the
        # feet skid after it, the struck side's forefoot comes up, the head whips away and the tail lashes.
        s = flinch_side(clip)
        jolt, whip = flinch_curves(c)
        hop = curve(c, (0, 0), (1.5, 1), (4, 0.25), (8, 0))
        pose = {"Body": [("loc", (-0.1 * jolt, 0.12 * hop, s * 0.34 * jolt)), ("R", -s * 30 * jolt), ("W", s * 20 * jolt), ("P", -8 * hop)],
                "Shoulders": [("R", -s * 10 * whip)], "Neck": [("W", s * 22 * whip), ("P", -8 * whip)],
                "Head": [("W", s * 32 * whip), ("P", -24 * whip)],
                "Tail1": [("W", -s * 40 * whip), ("P", 22 * jolt)], "Tail2": [("W", -s * 22 * whip)]}
        struck = ".R" if s > 0 else ".L"
        for foot in ("FrontFoot.L", "FrontFoot.R", "BackFoot.L", "BackFoot.R"):
            lift = 0.3 * max(0.0, jolt) if foot == "FrontFoot" + struck else 0.06 * hop
            pose[foot] = [("loc", (-0.05 * jolt, lift, s * 0.2 * jolt))]
        return pose
    if clip == "hit_stagger":
        # Bowled up onto its haunches, forepaws flung up, it drops back down, sways and shakes its head.
        rear = curve(c, (0, 0), (2, 1), (6, 0.8), (10, 0))
        sway = math.sin(2 * math.pi * (c - 3) / 7) * curve(c, (2, 0), (5, 1), (14, 0.4), (19, 0))
        daze = math.sin(2 * math.pi * (c - 6) / 5) * curve(c, (6, 0), (9, 1), (15, 1), (20, 0))
        slam = curve(c, (9, 0), (10.5, 1), (14, 0))
        back = curve(c, (0, 0), (3, -0.12), (12, -0.12), (19, 0))
        pose = {"root": [("loc", (back, 0, 0))], "Body": [("P", -30 * rear + 8 * slam), ("R", 10 * sway), ("loc", (0, 0.04 * rear - 0.03 * slam, 0))],
                "Head": [("P", 22 * rear - 10 * slam), ("W", 16 * daze)], "Tail1": [("P", 60 * rear), ("W", 20 * sway)], "Tail2": [("P", 15 * rear)]}
        for foot in ("FrontFoot.L", "FrontFoot.R"):
            pose[foot] = [("loc", (-0.05 * rear, 0.3 * rear + 0.04 * max(0.0, -sway), 0))]
        return pose
    # Knockback: the source's death flips the rat onto its side, held, then blended back to the idle as it rights itself.
    hit = curve(c, (0, 0), (1.5, 1), (4, 0))
    push = curve(c, (13, 0), (16, 1), (20, 1), (23, 0))
    shake = math.sin(2 * math.pi * (c - 22) / 2.5) * curve(c, (22, 0), (23, 1), (27, 1), (30, 0))
    return {"Body": [("R", 9 * shake), ("loc", (0, 0.04 * push, 0))], "Head": [("P", -20 * hit - 12 * push), ("R", 18 * shake)],
            "Tail1": [("W", 28 * shake)]}


def wolf_layer(clip, t):
    feet = ("IKFrontLeg.L", "IKFrontLeg.R", "IKBackLeg.L", "IKBackLeg.R")
    if clip in REACTIONS:
        return wolf_reaction(clip, t)
    if clip == "Attack_A":
        # The source lunges and bites low; the jaws close at 9 and the head shakes the prey from side to side.
        shake = curve(t, (9, 0), (10, 1), (14, 1), (16, 0)) * math.sin(math.pi * (t - 9) / 1.6)
        ears = curve(t, (0, 0), (4, -35), (16, -35), (21, 0))
        return {"Head": [("R", 24 * shake), ("W", 12 * shake)], "Neck3": [("R", 10 * shake)], "Neck1": [("P", curve(t, (0, 0), (5, -10), (8, 0)))],
                "Ear1.L": [("P", ears)], "Ear1.R": [("P", ears)]}
    if clip == "Attack_B":
        # A deeper crouch, a leap that lifts the whole body and feet, forelegs reaching, the bite on landing at 14.
        air = curve(t, (0, 0), (9, 0), (11.5, 1), (14, 0), (25, 0))
        crouch = curve(t, (0, 0), (8, 1), (10, 0))
        ears = curve(t, (0, 0), (5, -40), (18, -40), (25, 0))
        pose = {"Body": [("loc", (0, 0.32 * air - 0.05 * crouch, 0)), ("P", curve(t, (0, 0), (8, 6), (11, -8), (13, 8), (16, 0)))],
                "Ear1.L": [("P", ears)], "Ear1.R": [("P", ears)]}
        for foot in feet:
            front = "Front" in foot
            pose[foot] = [("loc", (0.22 * air if front else -0.12 * air, 0.32 * air + (0.12 if front else 0.05) * air, 0))]
        return pose
    if clip == "Hit":
        return {"Head": [("P", curve(t, (0, 0), (2, -12), (8, 0)))], "Ear1.L": [("P", curve(t, (0, 0), (2, -30), (8, 0)))],
                "Ear1.R": [("P", curve(t, (0, 0), (2, -30), (8, 0)))]}
    # Alert: lowers the head, flattens the ears, bares the muzzle and gives two snapping snarls.
    snarl = curve(t, (0, 0), (5, 1), (16, 1), (20, 0))
    snap = curve(t, (6, 0), (7, 1), (9, 0), (11, 0), (12, 1), (14, 0))
    return {"Torso": [("P", 6 * snarl)], "Neck1": [("P", 14 * snarl + 6 * snap)], "Head": [("P", -16 * snarl - 6 * snap)],
            "Ear1.L": [("P", -45 * snarl)], "Ear1.R": [("P", -45 * snarl)], "Tail1": [("P", 15 * snarl)],
            "Body": [("loc", (0.03 * snap, 0, 0))]}


def rat_layer(clip, t):
    if clip in REACTIONS:
        return rat_reaction(clip, t)
    if clip == "Eat":
        chew = wave(t / 48, 8)
        return {"Body": [("P", 8)], "Neck": [("P", 30)], "Head": [("P", 22 + 5 * chew)]}
    if clip == "Attack_A":
        return {}
    if clip == "Attack_B":
        # Rears onto its haunches, then rakes down with the right forepaw at 12 and the left after it.
        rear = curve(t, (0, 0), (6, 1), (16, 1), (24, 0))
        right = curve(t, (0, 0), (6, -1), (9, -1), (12, 1), (15, 0))
        left = curve(t, (0, 0), (9, 0), (12, -1), (15, 1), (18, 0))
        return {"Body": [("P", -32 * rear)], "Head": [("P", 18 * rear)], "Tail1": [("P", 40 * rear)], "root": [("loc", (0, 0.03 * rear, 0))],
                "FrontFoot.R": [("loc", (0.25 * right, 0.25 * rear + 0.15 * max(0.0, -right) - 0.1 * max(0.0, right), 0))],
                "FrontFoot.L": [("loc", (0.25 * left, 0.25 * rear + 0.15 * max(0.0, -left) - 0.1 * max(0.0, left), 0))]}
    if clip == "Hit":
        jolt = curve(t, (0, 0), (2, 1), (8, 0))
        return {"Body": [("P", -10 * jolt), ("R", 8 * jolt)], "Head": [("P", -15 * jolt)], "root": [("loc", (-0.06 * jolt, 0, 0))]}
    # Alert: up on the haunches, head high and thrust forward in two hisses.
    up = curve(t, (0, 0), (5, 1), (16, 1), (20, 0))
    hiss = curve(t, (6, 0), (8, 1), (10, 0.3), (12, 1), (15, 0))
    return {"Body": [("P", -18 * up)], "Neck": [("P", 10 * up)], "Head": [("P", -10 * up + 8 * hiss)],
            "Tail1": [("P", 22 * up), ("W", 12 * hiss)], "root": [("loc", (0.03 * hiss, 0.02 * up, 0))]}


def stag_stance(s):
    """The stag's alert combat stance (#804), which its attacks, Alert and Hit recover into: weight a little back and down,
    the neck raised and the antlers presented forward at the threat, the tail flagged."""
    return {"Body": [("loc", (-0.012 * s, -0.012 * s, 0))], "Neck1": [("P", -8 * s)], "Head": [("P", 14 * s)], "Tail1": [("P", -25 * s)]}


def stag_rear(pitch):
    """Body pitch (degrees, nose up positive) about the hind hips instead of the body bone's head, as (rotation, move)."""
    a = math.radians(pitch)
    f, u = STAG_HIP
    return ("P", -pitch), ("loc", (f - (f * math.cos(a) - u * math.sin(a)), u - (f * math.sin(a) + u * math.cos(a)), 0))


def stag_merge(*poses):
    merged = {}
    for pose in poses:
        for bone, ops in pose.items():
            merged.setdefault(bone, []).extend(ops)
    return merged


def stag_layer(clip, t):
    """The stag's fights (#782, reworked in #804). Its hooves are the source rig's root-level IK bones, so the body and
    feet move freely and ``STAG_LEGS`` re-solves each leg onto its hoof every frame: planted hooves stay planted while the
    body drives."""
    if clip == "Attack_A":
        # Lowered-antler charge. Wind-up (0-7): the weight rocks back and down onto the haunches, the antlers drop at the
        # threat and the right forefoot paws twice. Charge (8-15): a lowered-head gallop the consumer moves the root
        # through. Strike: the hind legs drive out behind, the body lunges forward and down and the antlers ram in at the
        # contact (15/32) on braced forefeet. Follow-through: a hard upward hook as the body rides up over the planted
        # hooves. Recovery: the hooves step back under the body, a head shake, and the alert stance.
        sink = curve(t, (0, 0), (5, 1), (7, 1), (8.5, 0))
        low = curve(t, (0, 0), (4, 1), (15, 1), (17, 0.2), (21, 0))
        thrust = curve(t, (12, 0), (15, 1), (17, 0.8), (21, 0))
        hook = curve(t, (15, 0), (17, 1), (20, 0.25), (24, 0))
        scrape = curve(t, (1, 0), (2.5, 1), (4, 0), (4.5, 0), (6, 1), (7.5, 0))
        drive = curve(t, (12, 0), (15, 1), (22, 1), (26, 0))
        brace = curve(t, (12, 0), (15, 1), (21, 1), (25, 0))
        hind_lift = curve(t, (22, 0), (24, 1), (26, 0))
        fore_lift = curve(t, (21, 0), (23, 1), (25, 0))
        shake = math.sin(2 * math.pi * (t - 22) / 4) * curve(t, (21, 0), (23, 1), (26, 1), (28, 0))
        stance = curve(t, (21, 0), (28, 1))
        pose = {"Body": [("loc", (-0.075 * sink + 0.06 * thrust + 0.02 * hook, -0.055 * sink - 0.025 * thrust + 0.02 * hook, 0)),
                         ("P", -7 * sink + 7 * thrust - 5 * hook)],
                "Torso": [("P", 4 * thrust)],
                "Neck1": [("P", 34 * low + 6 * thrust - 16 * hook)], "Neck3": [("P", 10 * low)],
                "Head": [("P", 60 * low + 8 * thrust - 30 * hook), ("R", 14 * shake), ("W", 8 * shake)],
                "Tail1": [("P", curve(t, (0, 0), (3, -40), (24, -40), (28, 0)))],
                "IKFrontLeg.R": [("loc", (0.06 * scrape, 0.04 * scrape, 0))]}
        for foot in ("IKBackLeg.L", "IKBackLeg.R"):
            pose[foot] = [("loc", (-0.035 * drive, 0.04 * hind_lift, 0))]
        for foot in ("IKFrontLeg.L", "IKFrontLeg.R"):
            pose.setdefault(foot, []).append(("loc", (0.07 * brace, 0.04 * fore_lift, 0)))
        return stag_merge(pose, stag_stance(stance))
    if clip == "Attack_B":
        # Rearing antler swipe. Gather (0-4): the weight sinks onto the haunches and the head cocks right with the antlers
        # tipped. Rear (4-9): the forehand rises about the hips, forelegs tucked. Strike (9-13): the stag drops and twists
        # left, raking the antlers down and across the front, the contact (13/26) as the forefeet land. Follow-through to
        # 17, then the forefeet step back under it and it settles into the alert stance.
        gather = curve(t, (0, 0), (4, 1), (7, 0))
        rear = curve(t, (2, 0), (8, 1), (10, 0.85), (13, 0))
        sweep = curve(t, (0, 0), (4, -0.7), (9, -1), (13, 0.75), (16, 1.05), (20, 0.3), (24, 0))
        tuck = curve(t, (3, 0), (7, 1), (11, 0.4), (13, 0))
        land = curve(t, (10, 0), (13, 1), (19, 1), (23, 0))
        step = curve(t, (19, 0), (21, 1), (23, 0))
        stance = curve(t, (17, 0), (24, 1))
        pitch, move = stag_rear(40 * rear)
        reach = curve(t, (9, 0), (13, 1), (15, 1.15), (19, 0.4), (23, 0))
        pose = {"Body": [move, ("loc", (-0.04 * gather + 0.04 * reach, -0.03 * gather - 0.025 * reach, 0.03 * sweep)), pitch,
                         ("W", 8 * sweep), ("R", -5 * sweep)],
                "Torso": [("W", 6 * sweep)], "Torso3": [("W", 6 * sweep)],
                "Neck1": [("W", 22 * sweep), ("P", -6 * rear + 22 * reach)], "Neck3": [("W", 14 * sweep)],
                "Head": [("W", 14 * sweep), ("R", 14 * sweep), ("P", 14 * rear + 42 * reach)],
                "Tail1": [("P", curve(t, (0, 0), (3, -35), (20, -35), (24, 0)))]}
        # The forefeet ride up with the chest about the hips, tucked back and up, then land braced ahead and to the left.
        a = math.radians(40 * rear)
        f, u = STAG_FORE_HOOF[0] - STAG_HIP[0], STAG_FORE_HOOF[1] - STAG_HIP[1]
        ride = (f * math.cos(a) - u * math.sin(a) - f, f * math.sin(a) + u * math.cos(a) - u)
        for foot in ("IKFrontLeg.L", "IKFrontLeg.R"):
            pose[foot] = [("loc", (ride[0] - 0.2 * tuck + 0.07 * land, ride[1] + 0.03 * tuck + 0.05 * step, 0.03 * land))]
        return stag_merge(pose, stag_stance(stance))
    if clip == "Death":
        # The source collapse onto its side, with the head turned as it lands so the antlers lie along the ground
        # instead of spearing into it, and the body and hooves raised out of the ground the source sinks them into.
        fall = curve(t, (7, 0), (15, 1))
        # The neck gives a little as the head lands so the antler tips touch down rather than dig in (#804).
        land = curve(t, (11, 0), (15, 1), (19, 0.6), (24, 0))
        pose = {"Body": [("loc", (0, 0.064 * curve(t, (5, 0), (12, 1)), 0))], "Neck1": [("R", 9 * land)], "Neck3": [("R", STAG_DEATH_ROLL * 0.4 * fall)],
                "Head": [("R", STAG_DEATH_ROLL * fall)]}
        for foot in ("IKFrontLeg.L", "IKFrontLeg.R", "IKBackLeg.L", "IKBackLeg.R"):
            pose[foot] = [("loc", (0, 0.045 * curve(t, (0, 0), (12, 1)), 0))]
        return pose
    if clip == "Hit":
        # Struck: the whole body jolts back and away with the head and antlers snapping up and aside, the right hind hoof
        # steps back to catch the weight, and it squares up into the alert stance.
        jolt = curve(t, (0, 0), (1.5, 1), (5, 0.3), (9, 0))
        catch = curve(t, (1, 0), (4, 1), (12, 1))
        lift = curve(t, (1, 0), (2.5, 1), (4, 0))
        stance = curve(t, (5, 0), (11, 1))
        return stag_merge({"Body": [("loc", (-0.045 * jolt - 0.015 * catch, 0.01 * jolt, 0.02 * jolt)), ("R", 6 * jolt), ("W", -5 * jolt)],
                           "Neck1": [("P", -12 * jolt)], "Head": [("P", -18 * jolt), ("R", -14 * jolt)], "Tail1": [("P", -35 * jolt)],
                           "IKBackLeg.R": [("loc", (-0.04 * catch, 0.04 * lift, 0))]}, stag_stance(stance))
    # Alert: the head snaps up high in alarm and the tail flags, the right forefoot stamps hard twice, the weight shifting
    # onto it each time, then a snorting head toss and the alert stance, antlers presented.
    up = curve(t, (0, 0), (2.5, 1), (15, 1), (19, 0))
    stamps = curve(t, (4, 0), (6, 1), (7, 0), (10, 0), (12, 1), (13, 0))
    slam = curve(t, (6, 0), (7, 1), (9, 0), (12, 0), (13, 1), (15, 0))
    toss = curve(t, (15, 0), (16.5, 1), (18.5, -0.4), (20, 0))
    stance = curve(t, (17, 0), (22, 1))
    return stag_merge({"Body": [("loc", (0.012 * slam, 0.015 * up - 0.012 * slam, -0.015 * slam)), ("R", 3 * slam)],
                       "Neck1": [("P", -22 * up + 6 * slam)], "Head": [("P", -12 * up + 8 * slam + 16 * toss), ("R", 8 * toss)],
                       "Tail1": [("P", -45 * up)],
                       "IKFrontLeg.R": [("loc", (0.03 * stamps, 0.1 * stamps, 0))]}, stag_stance(stance))


STAG_DEATH_ROLL = 30.0
# The stag's hind hips and fore hooves at rest, (forward, up) from the body bone in rig heights (#804): the rear pivots about the hips.
STAG_HIP = (-0.27, 0.52)
STAG_FORE_HOOF = (0.293, -0.113)
# The stag's legs (#782): the two bones solved onto each IK hoof, upper and lower. The hind legs keep their thigh.
STAG_LEGS = (("FrontUpperLeg.L", "FrontLowerLeg.L", "IKFrontLeg.L"), ("FrontUpperLeg.R", "FrontLowerLeg.R", "IKFrontLeg.R"),
             ("BackUpperLeg.L", "BackLowerLeg.L", "IKBackLeg.L"), ("BackUpperLeg.R", "BackLowerLeg.R", "IKBackLeg.R"))
LAYERS = {"wolf": (wolf_layer, ()), "rat": (rat_layer, ()), "stag": (stag_layer, STAG_LEGS)}
# Beasts whose hit reactions sample their sources over the idle stance the older clips leave (`older` in layer_clips), so a
# bone a source leaves unkeyed reads that stance rather than the last sample of another clip (#953): the rat's idle keys
# neither its hips, shoulders and head nor its feet, so its knockback kept its death pose in them and ended crouched.
IDLE_STANCE_REACTIONS = ("rat",)


def sample_pose(armature, frame, reset=None):
    """The pose at ``frame`` of the slotted clip. With ``reset`` (a pose), bones the clip leaves unkeyed read that pose
    instead of whatever was sampled or keyed before (#804: the stag's Idle leaves its IK hooves unkeyed)."""
    if reset:
        for pb in armature.pose.bones:
            pb.location, pb.rotation_quaternion, pb.scale = reset[pb.name]
    whole = math.floor(frame)
    bpy.context.scene.frame_set(whole, subframe=frame - whole)
    return {pb.name: (pb.location.copy(), pb.rotation_quaternion.copy(), pb.scale.copy()) for pb in armature.pose.bones}


def blend_pose(a, b, s):
    return {name: (a[name][0].lerp(b[name][0], s), a[name][1].slerp(b[name][1], s), a[name][2].lerp(b[name][2], s)) for name in a}


def layered_bases(armature, sources, source, warp, reset=None):
    """The source pose under each frame of a layered clip: one clip re-timed, or several blended key to key."""
    count = warp[-1][0]
    if len(warp[0]) == 2:
        slot_for(armature, sources[source])
        return [sample_pose(armature, warped(warp, t), reset) for t in range(count + 1)]

    def at(clip, frame):
        slot_for(armature, sources[clip])
        return sample_pose(armature, frame, reset)

    bases = []
    for t in range(count + 1):
        (t0, f0, c0), (t1, f1, c1) = next(pair for pair in zip(warp, warp[1:]) if t <= pair[1][0])
        s = (t - t0) / (t1 - t0)
        if c0 == c1:
            bases.append(at(c0, f0 + (f1 - f0) * s))
        else:
            bases.append(blend_pose(at(c0, f0), at(c1, f1), s * s * (3 - 2 * s)))
    return bases


def solve_legs(armature, legs):
    """Turn each leg's upper and lower bone so the lower one ends on its hoof bone, keeping the knee's side (#782)."""
    rest = armature.data.bones
    for upper, lower, foot in legs:
        u, l, f = (armature.pose.bones[name] for name in (upper, lower, foot))
        a = (rest[lower].head_local - rest[upper].head_local).length
        b = (rest[foot].head_local - rest[lower].head_local).length
        hip, knee, target = u.head.copy(), l.head.copy(), f.head.copy()
        reach = target - hip
        d = min(max(reach.length, abs(a - b) + 1e-6), a + b - 1e-6)
        normal = (knee - hip).cross(reach)
        if normal.length < 1e-9:
            continue
        along = reach.normalized()
        side = normal.normalized().cross(along)
        if side.dot(knee - hip) < 0:
            side = -side
        x = (a * a - b * b + d * d) / (2 * d)
        bent = hip + along * x + side * math.sqrt(max(a * a - x * x, 0.0))
        turn = (knee - hip).rotation_difference(bent - hip).to_matrix().to_4x4()
        u.matrix = Matrix.Translation(hip) @ turn @ Matrix.Translation(-hip) @ u.matrix
        bpy.context.view_layer.update()
        knee = l.head.copy()
        end = l.matrix @ (rest[lower].matrix_local.inverted() @ rest[foot].head_local)
        turn = (end - knee).rotation_difference(target - knee).to_matrix().to_4x4()
        l.matrix = Matrix.Translation(knee) @ turn @ Matrix.Translation(-knee) @ l.matrix
        bpy.context.view_layer.update()


def key_layered(armature, frame, base, pose, unit, legs=()):
    """Key ``base`` (a sampled source pose) with ``pose`` added: rotations about rig axes at rest, moves in rig heights.
    With ``legs``, each leg is solved onto its hoof before keying."""
    if legs:
        action = armature.animation_data.action
        armature.animation_data.action = None
    for pb in armature.pose.bones:
        location, rotation, scale = base[pb.name]
        rest = pb.bone.matrix_local.to_quaternion()
        q, offset = Quaternion(), Vector()
        for axis, value in pose.get(pb.name, ()):
            if axis == "loc":
                offset += (FORWARD * value[0] + UP * value[1] + LATERAL * value[2]) * unit
            else:
                q = Quaternion(Vector(SOURCE_AXES[axis]), math.radians(value)) @ q
        pb.rotation_quaternion = rest.inverted() @ q @ rest @ rotation
        pb.location = location + rest.inverted() @ offset
        pb.scale = scale
        if not legs:
            for path in ("location", "rotation_quaternion", "scale"):
                pb.keyframe_insert(path, frame=frame)
    if legs:
        bpy.context.view_layer.update()
        solve_legs(armature, legs)
        slot_for(armature, action)
        for pb in armature.pose.bones:
            for path in ("location", "rotation_quaternion", "scale"):
                pb.keyframe_insert(path, frame=frame)


def layer_clips(animal, armature, sources):
    heads = [-bone.head_local.y for bone in armature.data.bones]
    unit = max(heads) - min(heads)
    layer, legs = LAYERS[animal]
    before = {pb.name: (pb.location.copy(), pb.rotation_quaternion.copy(), pb.scale.copy()) for pb in armature.pose.bones}
    # The stag samples its sources over the rest pose, so a bone its source leaves unkeyed rests there (#804).
    rest = {pb.name: (Vector(), Quaternion(), Vector((1, 1, 1))) for pb in armature.pose.bones}
    actions = {}
    for clip, (source, warp) in LAYERED[animal].items():
        reset = rest if legs else older if clip in REACTIONS and animal in IDLE_STANCE_REACTIONS else None
        bases = layered_bases(armature, sources, source, warp, reset)
        action = bpy.data.actions.new(clip)
        slot_for(armature, action)
        for t, base in enumerate(bases):
            key_layered(armature, t, base, layer(clip, t), unit, legs)
        actions[clip] = action
        if clip not in REACTIONS:
            older = {pb.name: (pb.location.copy(), pb.rotation_quaternion.copy(), pb.scale.copy()) for pb in armature.pose.bones}
    if not legs and any(clip in REACTIONS for clip in LAYERED[animal]):
        # The hit reactions (#945) are keyed last; leave the bones as the older clips left them, since bones the idle does not
        # key keep that pose into the measured idle and the exported rest nodes.
        for pb in armature.pose.bones:
            pb.location, pb.rotation_quaternion, pb.scale = older[pb.name]
    if legs:
        # Bones a source clip leaves unkeyed would otherwise keep the last layered pose when the idle is measured.
        for pb in armature.pose.bones:
            pb.location, pb.rotation_quaternion, pb.scale = before[pb.name]
    return actions


# ---------------------------------------------------------------- authored quadrupeds (Blender axes: +X forward, +Z up)

RABBIT_PALETTE = {"fur": (0.52, 0.42, 0.32), "pale": (0.9, 0.87, 0.82), "pink": (0.8, 0.58, 0.56), "dark": (0.06, 0.05, 0.05)}


def build_rabbit(collection):
    bones = [("Body", (-0.12, 0, 0.13), (0.1, 0, 0.15), None), ("Head", (0.1, 0, 0.17), (0.2, 0, 0.19), "Body"),
             ("EarL", (0.12, 0.025, 0.24), (0.08, 0.04, 0.36), "Head"), ("EarR", (0.12, -0.025, 0.24), (0.08, -0.04, 0.36), "Head"),
             ("HindL", (-0.07, 0.06, 0.1), (-0.03, 0.06, 0.0), "Body"), ("HindR", (-0.07, -0.06, 0.1), (-0.03, -0.06, 0.0), "Body"),
             ("ForeL", (0.07, 0.04, 0.1), (0.09, 0.04, 0.0), "Body"), ("ForeR", (0.07, -0.04, 0.1), (0.09, -0.04, 0.0), "Body")]
    r = Rig("Rabbit", RABBIT_PALETTE, bones)
    r.ellipsoid("Body", "fur", (-0.02, 0, 0.13), (0.13, 0.075, 0.085), rotation=(0, 0.25, 0), segments=10, rings=6)
    r.ellipsoid("Body", "pale", (0.03, 0, 0.1), (0.07, 0.05, 0.05), segments=7, rings=4)
    r.ellipsoid("Body", "pale", (-0.15, 0, 0.13), (0.03, 0.03, 0.03), segments=6, rings=4)
    r.ellipsoid("Head", "fur", (0.14, 0, 0.2), (0.065, 0.048, 0.052), rotation=(0, 0.2, 0), segments=8, rings=5)
    r.ellipsoid("Head", "pink", (0.2, 0, 0.19), (0.012, 0.012, 0.01), segments=5, rings=3)
    for s, ear in ((1, "EarL"), (-1, "EarR")):
        r.ellipsoid(ear, "fur", (0.1, s * 0.033, 0.3), (0.022, 0.012, 0.065), rotation=(s * -0.15, -0.3, 0), segments=6, rings=4)
        r.ellipsoid(ear, "pink", (0.105, s * 0.036, 0.3), (0.014, 0.006, 0.05), rotation=(s * -0.15, -0.3, 0), segments=5, rings=3)
        r.ellipsoid("Head", "dark", (0.17, s * 0.038, 0.215), (0.011, 0.007, 0.011), segments=5, rings=3)
    for s, hind, fore in ((1, "HindL", "ForeL"), (-1, "HindR", "ForeR")):
        r.ellipsoid(hind, "fur", (-0.07, s * 0.06, 0.08), (0.06, 0.03, 0.055), rotation=(0, 0.3, 0), segments=7, rings=4)
        r.ellipsoid(hind, "fur", (-0.03, s * 0.06, 0.014), (0.065, 0.02, 0.014), segments=6, rings=3)
        r.tube(fore, "fur", (0.07, s * 0.04, 0.1), (0.09, s * 0.04, 0.01), 0.016, 0.012, 5)
        r.ellipsoid(fore, "pale", (0.1, s * 0.04, 0.008), (0.02, 0.014, 0.008), segments=5, rings=3)
    return r.finish(collection)


# ---------------------------------------------------------------- authored hostile creatures (#722)

# Per leg pair, front to back: degrees from forward, attachment x, horizontal reach to the foot, knee height. The first and
# last pairs are the longest and reach fore and aft, so the spider stays longer than it is wide.
SPIDER_LEGS = ((25, 0.13, 0.7, 0.42), (55, 0.07, 0.42, 0.36), (115, 0.01, 0.42, 0.36), (152, -0.05, 0.66, 0.4))
SPIDER_HEAD = Vector((-0.08, 0, 0.22))  # the Body bone's head, its pivot


def spider_rest():
    """Leg name (L1..L4, R1..R4) -> (unit direction, attachment, knee, foot) at rest."""
    legs = {}
    for i, (angle, x, reach, knee) in enumerate(SPIDER_LEGS, 1):
        a = math.radians(angle)
        for side, s in (("L", 1), ("R", -1)):
            d = Vector((math.cos(a), s * math.sin(a), 0))
            attach = Vector((x, s * 0.07, 0.2))
            legs[f"{side}{i}"] = (d, attach, attach + d * reach * 0.4 + Vector((0, 0, knee - 0.2)), Vector((x, s * 0.07, 0)) + d * reach)
    return legs


SPIDER_REST = spider_rest()


def baked(name, bones, collection, dress, animal, *arguments):
    """The rig ``bones`` wearing ``animal``'s baked body, which ``dress`` (``sculpt``, #968, or ``body``, #1299) builds round
    the joints in ``arguments``."""
    armature, obj = Rig(name, {}, bones).finish(collection)
    return armature, dress(animal, obj, *arguments)


def build_spider(collection, source_path):
    bones = [("Body", tuple(SPIDER_HEAD), (0.18, 0, 0.22), None), ("Abdomen", (-0.08, 0, 0.24), (-0.46, 0, 0.3), "Body"),
             ("FangL", (0.17, 0.035, 0.17), (0.19, 0.035, 0.07), "Body"), ("FangR", (0.17, -0.035, 0.17), (0.19, -0.035, 0.07), "Body")]
    for leg, (_, attach, knee, foot) in SPIDER_REST.items():
        bones += [(f"Leg{leg}", tuple(attach), tuple(knee), "Body"), (f"Shin{leg}", tuple(knee), tuple(foot), f"Leg{leg}")]
    return baked("Spider", bones, collection, sculpt, "spider", SPIDER_REST, source_path)


# Per sprawled leg: shoulder or hip x, elbow or knee x, foot x, side.
LURKER_LEGS = (("FL", 0.18, 0.2, 0.24, 1), ("FR", 0.18, 0.2, 0.24, -1), ("HL", -0.17, -0.2, -0.24, 1), ("HR", -0.17, -0.2, -0.24, -1))
LURKER_PIVOT = Vector((-0.22, 0, 0.2))  # the Body bone's head


def lurker_rest():
    """Leg name -> (outward direction, attachment, elbow or knee, foot) at rest, as ``solve_feet`` takes them."""
    return {leg: (Vector((0, s, 0)), Vector((x0, s * 0.12, 0.17)), Vector((x1, s * 0.3, 0.15)), Vector((x2, s * 0.32, 0)))
            for leg, x0, x1, x2, s in LURKER_LEGS}


LURKER_REST = lurker_rest()


def build_lurker(collection):
    bones = [("Body", (-0.22, 0, 0.2), (0.22, 0, 0.2), None), ("Head", (0.28, 0, 0.21), (0.62, 0, 0.19), "Body"),
             ("Jaw", (0.34, 0, 0.16), (0.6, 0, 0.13), "Head"), ("Tail1", (-0.24, 0, 0.2), (-0.46, 0, 0.18), "Body"),
             ("Tail2", (-0.46, 0, 0.18), (-0.66, 0, 0.15), "Tail1"), ("Tail3", (-0.66, 0, 0.15), (-0.86, 0, 0.12), "Tail2")]
    for leg, (_, attach, knee, foot) in LURKER_REST.items():
        bones += [(f"Leg{leg}", tuple(attach), tuple(knee), "Body"), (f"Shin{leg}", tuple(knee), tuple(foot), f"Leg{leg}")]
    return baked("MarshLurker", bones, collection, sculpt, "marsh-lurker", LURKER_REST)


# ---------------------------------------------------------------- authored birds

BIRD_SPECS = {
    # body: centre z, radii, pitch (rad; positive lifts the breast). Distances in metres before the height normalisation.
    "crow": {
        "palette": {"body": (0.09, 0.09, 0.11), "back": (0.06, 0.06, 0.08), "head": (0.09, 0.09, 0.11), "beak": (0.12, 0.12, 0.13), "leg": (0.1, 0.1, 0.11), "eye": (0.02, 0.02, 0.02)},
        "body": (0.15, (0.12, 0.065, 0.07), -0.35), "hip": 0.12, "neck": ((0.08, 0.19), (0.11, 0.24), 0.04), "head": ((0.12, 0.25), 0.045),
        "beak": (0.065, 0.017, 0.15), "tail": ((-0.1, 0.13), (-0.24, 0.1), 0.045), "wing": (0.06, 0.05, 0.19, 0.28, 0.08), "feet": 0.03,
    },
    "songbird": {
        "palette": {"body": (0.5, 0.4, 0.3), "back": (0.4, 0.3, 0.2), "head": (0.42, 0.31, 0.21), "beak": (0.2, 0.17, 0.13), "leg": (0.35, 0.28, 0.22), "eye": (0.02, 0.02, 0.02), "chest": (0.88, 0.45, 0.2)},
        "body": (0.075, (0.055, 0.04, 0.045), -0.25), "hip": 0.06, "neck": ((0.035, 0.095), (0.045, 0.115), 0.028), "head": ((0.05, 0.12), 0.03),
        "beak": (0.022, 0.007, 0.1), "tail": ((-0.04, 0.07), (-0.11, 0.07), 0.025), "wing": (0.025, 0.033, 0.088, 0.11, 0.04), "feet": 0.012,
    },
    "duck": {
        "palette": {"body": (0.62, 0.6, 0.56), "back": (0.4, 0.33, 0.25), "head": (0.12, 0.33, 0.18), "beak": (0.85, 0.72, 0.2), "leg": (0.9, 0.5, 0.15), "eye": (0.02, 0.02, 0.02),
                    "chest": (0.4, 0.2, 0.12), "ring": (0.92, 0.92, 0.9)},
        "body": (0.15, (0.17, 0.09, 0.095), -0.05), "hip": 0.1, "neck": ((0.11, 0.2), (0.14, 0.29), 0.04), "head": ((0.15, 0.3), 0.05),
        "beak": (0.06, 0.02, 0.15), "tail": ((-0.14, 0.17), (-0.21, 0.19), 0.05), "wing": (0.06, 0.07, 0.2, 0.27, 0.085), "feet": 0.04,
    },
    "heron": {
        "palette": {"body": (0.66, 0.67, 0.69), "back": (0.46, 0.48, 0.51), "head": (0.9, 0.9, 0.88), "beak": (0.85, 0.7, 0.3), "leg": (0.55, 0.47, 0.32), "eye": (0.9, 0.8, 0.2),
                    "crest": (0.08, 0.08, 0.1)},
        "body": (0.6, (0.21, 0.08, 0.095), -0.3), "hip": 0.57, "neck": ((0.13, 0.64), (0.18, 0.86), 0.03), "head": ((0.2, 0.88), 0.034),
        "beak": (0.15, 0.014, 0.08), "tail": ((-0.17, 0.56), (-0.29, 0.51), 0.05), "wing": (0.1, 0.05, 0.665, 0.42, 0.12), "feet": 0.07,
    },
}


def build_bird(animal, collection):
    spec = BIRD_SPECS[animal]
    bz, (rx, ry, rz), pitch = spec["body"]
    (n0x, n0z), (n1x, n1z), nr = spec["neck"]
    (hx, hz), hr = spec["head"]
    bl, br, droop = spec["beak"]
    (t0x, t0z), (t1x, t1z), tw = spec["tail"]
    wx, wy, wz, wl, wc = spec["wing"]
    hip, feet = spec["hip"], spec["feet"]
    legy = ry * 0.45
    bones = [("Body", (-rx, 0, bz), (rx, 0, bz), None), ("Neck", (n0x, 0, n0z), (n1x, 0, n1z), "Body"),
             ("Head", (n1x, 0, n1z), (hx + hr, 0, hz), "Neck"), ("Tail", (t0x, 0, t0z), (t1x, 0, t1z), "Body"),
             ("WingL", (wx, wy, wz), (wx - wl, wy, wz), "Body"), ("WingR", (wx, -wy, wz), (wx - wl, -wy, wz), "Body"),
             ("LegL", (0.0, legy, hip), (0.0, legy, 0.0), "Body"), ("LegR", (0.0, -legy, hip), (0.0, -legy, 0.0), "Body")]
    r = Rig(animal.capitalize(), spec["palette"], bones)
    p = spec["palette"]
    r.ellipsoid("Body", "body", (0, 0, bz), (rx, ry, rz), rotation=(0, pitch, 0), segments=10, rings=6)
    if "chest" in p:
        r.ellipsoid("Body", "chest", (rx * 0.55, 0, bz + rz * 0.15), (rx * 0.45, ry * 0.85, rz * 0.8), segments=8, rings=5)
    r.tube("Neck", "body" if animal == "heron" else "head", (n0x, 0, n0z), (n1x, 0, n1z), nr * 1.15, nr, 6)
    if "ring" in p:
        r.tube("Neck", "ring", (n0x + (n1x - n0x) * 0.3, 0, n0z + (n1z - n0z) * 0.3), (n0x + (n1x - n0x) * 0.42, 0, n0z + (n1z - n0z) * 0.42), nr * 1.12, nr * 1.08, 6)
    r.ellipsoid("Head", "head", (hx, 0, hz), (hr * 1.15, hr * 0.85, hr), segments=8, rings=5)
    if "crest" in p:
        r.tube("Head", "crest", (hx - hr * 0.2, 0, hz + hr * 0.6), (hx - hr * 3.2, 0, hz + hr * 0.1), 0.008, 0.002, 4)
    tip = Vector((hx + hr + bl * math.cos(droop), 0, hz - hr * 0.15 - bl * math.sin(droop)))
    if animal == "duck":
        r.ellipsoid("Head", "beak", ((hx + hr * 0.8 + tip.x) / 2, 0, hz - hr * 0.3), (bl / 2 + hr * 0.1, br * 1.4, br * 0.55), rotation=(0, droop, 0), segments=6, rings=3)
    else:
        r.tube("Head", "beak", (hx + hr * 0.8, 0, hz - hr * 0.15), tuple(tip), br, br * 0.15, 5)
    for s in (1, -1):
        r.ellipsoid("Head", "eye", (hx + hr * 0.55, s * hr * 0.6, hz + hr * 0.2), (hr * 0.17, hr * 0.12, hr * 0.17), segments=5, rings=3)
    # A flat fan from the rump to the tip (an ellipsoid's +X end dips by sin of a positive Y turn, hence the minus).
    r.ellipsoid("Tail", "back", ((t0x + t1x) / 2, 0, (t0z + t1z) / 2), (abs(t1x - t0x) / 2 + 0.01, tw, tw * 0.3),
                rotation=(0, -math.atan2(t0z - t1z, t0x - t1x), 0), segments=6, rings=3)
    for s, wing in ((1, "WingL"), (-1, "WingR")):
        # Folded wings lie along the back at the body's pitch, rolled down over the flank; Fly unrolls them flat and
        # sweeps them out. ``along`` places a point that far behind the shoulder on the pitched line.
        along = lambda d: wz + d * math.sin(pitch)
        r.ellipsoid(wing, "back", (wx - wl * 0.42, s * wy, along(wl * 0.42)), (wl * 0.48, wc / 2, wc * 0.12), rotation=(-s * 0.6, pitch, 0), segments=8, rings=4)
        r.ellipsoid(wing, "back", (wx - wl * 0.82, s * wy * 0.9, along(wl * 0.82) - wc * 0.05), (wl * 0.25, wc * 0.3, wc * 0.08), rotation=(-s * 0.6, pitch, 0), segments=6, rings=3)
    for s, leg in ((1, "LegL"), (-1, "LegR")):
        y = s * legy
        r.tube(leg, "leg", (0.0, y, hip), (0.0, y, 0.005), max(feet * 0.14, 0.004), max(feet * 0.1, 0.003), 5)
        if animal == "duck":
            r.ellipsoid(leg, "leg", (feet * 0.6, y, 0.006), (feet * 0.7, feet * 0.55, 0.006), segments=6, rings=3)
        else:
            for a in (-0.45, 0.0, 0.45):
                r.tube(leg, "leg", (0.0, y, 0.006), (feet * math.cos(a), y + feet * math.sin(a), 0.004), max(feet * 0.1, 0.003), max(feet * 0.06, 0.002), 4)
            r.tube(leg, "leg", (0.0, y, 0.006), (-feet * 0.6, y, 0.004), max(feet * 0.1, 0.003), max(feet * 0.06, 0.002), 4)
    return r.finish(collection)


# ---------------------------------------------------------------- authored clips

X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)


def rabbit_pose(clip, u):
    if clip == "Idle":
        twitch = 1.0 if (u % 0.25) < 0.06 else 0.0
        return {"Body": [("loc", (0, 0, 0.002 * wave(u, 2)))], "Head": [(Z, 18 * wave(u, 1, 0.1)), (Y, 4 * twitch)],
                "EarL": [(X, 8 * wave(u, 3)), (Y, -6 * twitch)], "EarR": [(X, -8 * wave(u, 3, 0.2)), (Y, -6 * twitch)]}
    if clip == "Walk":
        # One hop: push off with the hind feet, land on the fore paws.
        lift = max(0.0, wave(u, 1)) ** 1.5
        return {"Body": [("loc", (0, 0, 0.05 * lift)), (Y, -10 * wave(u, 1, 0.1))], "Head": [(Y, 8 * wave(u, 1, 0.15))],
                "HindL": [(Y, 45 * lift)], "HindR": [(Y, 45 * lift)], "ForeL": [(Y, -35 * lift)], "ForeR": [(Y, -35 * lift)],
                "EarL": [(Y, -12 * lift)], "EarR": [(Y, -12 * lift)]}
    chew = wave(u, 8)
    return {"Body": [(Y, 12)], "Head": [(Y, 35 + 3 * chew)], "ForeL": [(Y, -12)], "ForeR": [(Y, -12)],
            "EarL": [(Y, -10), (X, 6 * wave(u, 2))], "EarR": [(Y, -10), (X, -6 * wave(u, 2, 0.3))]}


def spider_feet(pose, feet):
    """Plant each foot at its rest spot plus ``feet[leg]`` (metres) by a two-bone solve through the posed body, knees up."""
    return solve_feet(pose, feet, SPIDER_REST, SPIDER_HEAD)


def solve_feet(pose, feet, rest, pivot, names=("Leg", "Shin"), flat=None, lean=0.3):
    """Plant each leg of ``rest`` (leg -> (unit direction, attachment, knee, foot)) at its rest foot plus ``feet[leg]`` by a
    two-bone solve through the posed Body (pivoting on ``pivot``), each knee bent up and out along its direction, ``lean``
    weighing out against up. ``flat`` names a third bone (the toad's hind foot) turned back so it lies as at rest."""
    q, offset = Quaternion(), Vector()
    for axis, value in pose.get("Body", ()):
        if axis == "loc":
            offset += Vector(value)
        else:
            q = Quaternion(Vector(axis), math.radians(value)) @ q
    for leg, (d, attach, knee, foot) in rest.items():
        hip = q @ (attach - pivot) + pivot + offset
        l1, l2 = (knee - attach).length, (foot - knee).length
        reach = foot + Vector(feet.get(leg, (0, 0, 0))) - hip
        dist = min(reach.length, (l1 + l2) * 0.999)
        along = reach.normalized()
        a = (l1 * l1 - l2 * l2 + dist * dist) / (2 * dist)
        pole = Vector((0, 0, 1)) + d * lean
        pole = (pole - along * pole.dot(along)).normalized()
        bend = hip + along * a + pole * math.sqrt(max(0.0, l1 * l1 - a * a))
        q1 = (knee - attach).rotation_difference(q.inverted() @ (bend - hip))
        q2 = (foot - knee).rotation_difference((q @ q1).inverted() @ (hip + along * dist - bend))
        for bone, rotation in ((f"{names[0]}{leg}", q1), (f"{names[1]}{leg}", q2), *(((f"{flat}{leg}", (q @ q1 @ q2).inverted()),) if flat else ())):
            axis, angle = rotation.to_axis_angle()
            pose[bone] = [(tuple(axis), math.degrees(angle))]
    return pose


def even_step(phase, stride, lift, duty=0.55):
    """A foot's (forward, up) offset at ``phase`` of its cycle: down for ``duty`` of it, carried back at one even speed from
    ``stride`` ahead to ``stride`` behind so it never slides on ground moving past, then swung forward in the air."""
    p = phase % 1.0
    if p < duty:
        return stride * (1 - 2 * p / duty), 0.0
    q = (p - duty) / (1 - duty)
    return stride * (2 * smoothstep(0.0, 1.0, q) - 1), lift * math.sin(math.pi * q)


def spider_gait(u, stride, lift):
    """Alternating tetrapod: L1, R2, L3 and R4 step together, then the other four."""
    feet = {}
    for leg in SPIDER_REST:
        x, z = even_step(u + (0.5 if (leg[0] == "L") == (int(leg[1]) % 2 == 1) else 0.0), stride, lift)
        feet[leg] = (x, 0, z)
    return feet


def fangs(spread, strike):
    """Fangs out to the sides by ``spread`` degrees and swung forward under the head by ``strike``."""
    return {"FangL": [(X, spread), (Y, -strike)], "FangR": [(X, -spread), (Y, -strike)]}


def spider_pose(clip, u):
    if clip in REACTIONS:
        return spider_reaction(clip, u)
    t = u * CLIP_FRAMES["spider"][clip]
    if clip == "Idle":
        tap = max(0.0, wave(u, 3)) ** 3
        pose = {"Body": [("loc", (0, 0, 0.006 * wave(u, 2))), (Z, 4 * wave(u, 1))], "Abdomen": [(Y, 4 * wave(u, 1, 0.3))], **fangs(6 * max(0.0, wave(u, 4)), 0)}
        return spider_feet(pose, {"L1": (0, 0, 0.05 * tap), "R1": (0, 0, 0.05 * max(0.0, wave(u, 3, 0.5)) ** 3)})
    if clip in ("Walk", "Run"):
        run = clip == "Run"
        pose = {"Body": [("loc", (0, 0, (-0.03 if run else 0) + 0.008 * wave(u, 2))), (X, 2 * wave(u, 1))], "Abdomen": [(Y, 5 * wave(u, 2, 0.2))]}
        return spider_feet(pose, spider_gait(u, 0.11 if run else 0.07, 0.08 if run else 0.06))
    if clip == "Eat":
        # Hunched over a kill: the forelegs hold it under the head, the fangs work in turn, the abdomen pulses.
        pose = {"Body": [("loc", (0, 0, -0.03)), (Y, 6)], "Abdomen": [(Y, 10 + 4 * wave(u, 2))],
                "FangL": [(Y, -18 * max(0.0, wave(u, 4)))], "FangR": [(Y, -18 * max(0.0, wave(u, 4, 0.5)))]}
        hold = {f"{side}1": (Vector((0.36, s * 0.07, 0.05)) - SPIDER_REST[f"{side}1"][3]).to_tuple() for side, s in (("L", 1), ("R", -1))}
        return spider_feet(pose, hold)
    if clip == "Attack_A":
        # Fang strike: rears with the forelegs high and the fangs spread, then drops and lunges, forelegs hooking down and
        # in, fangs driving under the head (lands at 9/18).
        k = lambda *keys: curve(t, (0, 0), *keys, (18, 0))
        pose = {"Body": [("loc", (k((6, -0.05), (9, 0.14), (11, 0.12)), 0, k((6, 0.06), (9, -0.04)))), (Y, k((6, -36), (9, 12), (11, 9)))],
                "Abdomen": [(Y, k((6, 16), (9, -8)))], **fangs(k((5, 32), (8, 32), (9, -4), (12, 0)), k((5, -22), (8, -10), (9, 38), (12, 28)))}
        feet = {}
        for side, s in (("L", 1), ("R", -1)):
            feet[f"{side}1"] = (k((6, -0.3), (9, 0.16), (11, 0.14)), s * k((6, 0.1), (9, -0.1), (11, -0.08)), k((6, 0.55), (8, 0.4), (9, 0.0)))
            feet[f"{side}2"] = (k((6, -0.08), (9, 0.08)), 0, k((6, 0.2), (9, 0.0)))
        return spider_feet(pose, feet)
    if clip == "Attack_B":
        # Leap: a deep crouch, a jump forward with the forelegs reaching, a landing that stabs down with the forelegs and
        # fangs (lands at 14/24), then a skitter back to the start.
        k = lambda *keys: curve(t, (0, 0), *keys, (24, 0))
        x = k((7, -0.04), (12, 0.3), (14, 0.32), (17, 0.3))
        z = k((5, -0.05), (8, -0.05), (11, 0.24), (14, -0.012), (16, 0))
        pose = {"Body": [("loc", (x, 0, z)), (Y, k((8, 1), (10, -14), (13, 6), (16, 0)))], "Abdomen": [(Y, k((8, -6), (11, 18), (14, -6), (17, 0)))],
                **fangs(k((9, 30), (13, 30), (14, -4), (17, 0)), k((9, -20), (13, -10), (14, 36), (18, 0)))}
        follow, air = curve(t, (8, 0), (10, 1)), max(0.0, z) * 0.85
        feet = {}
        for leg in SPIDER_REST:
            step = 0.045 * max(0.0, math.sin(2 * math.pi * ((t - 15) / 4 + (0.25 if leg in ("L1", "R2", "L3", "R4") else 0.75)))) if 15 <= t <= 23 else 0
            feet[leg] = (x * follow, 0, air + step)
            if leg[1] == "1":
                feet[leg] = (x * follow + k((9, 0), (11, 0.16), (14, 0.04), (17, 0)), 0, air + step + k((9, 0), (11, 0.14), (13, 0.06), (14, 0)))
        return spider_feet(pose, feet)
    if clip == "Hit":
        jolt = curve(t, (0, 0), (2, 1), (8, 0))
        pose = {"Body": [("loc", (-0.05 * jolt, 0, 0.02 * jolt)), (Y, -10 * jolt), (X, 6 * jolt)], "Abdomen": [(Y, 14 * jolt)], **fangs(24 * jolt, 0)}
        return spider_feet(pose, {f"{side}1": (-0.03 * jolt, 0, 0.12 * jolt) for side in "LR"})
    if clip == "Death":
        # Twitches, curls every leg in tight under itself, rolls onto its back and lies still, the curled legs up.
        raise_, curl = curve(t, (2, 0), (7, 1)), curve(t, (5, 0), (12, 1))
        flip = curve(t, (9, 0), (20, 1))
        settle = curve(t, (20, 0), (23, 1), (26, 0))
        twitch = math.sin(2 * math.pi * t / 3) * curve(t, (0, 0), (2, 1), (8, 0))
        roll = math.radians(180 * flip)
        pose = {"Body": [("loc", (0, 0, 0.1 * curl * (1 - flip) + 0.06 * math.sin(roll) - 0.05 * flip + 0.015 * settle)), (Y, 8 * twitch), (X, 180 * flip)],
                "Abdomen": [(Y, -12 * curl)], **fangs(10 * twitch + 15 * curl, 20 * curl)}
        for leg, (d, *_rest) in SPIDER_REST.items():
            lift = Vector(d).cross(Vector((0, 0, 1))).to_tuple()  # positive about this axis raises the leg
            pose[f"Leg{leg}"] = [(lift, 20 * abs(twitch) + 40 * raise_ - 125 * flip)]
            pose[f"Shin{leg}"] = [(lift, -45 * curl + 8 * settle)]
        return pose
    # Alert: rears into a threat display, forelegs raised high and spread, fangs flared, abdomen up, swaying.
    up = curve(t, (0, 0), (5, 1), (16, 1), (20, 0))
    sway = wave(t / 20, 2) * up
    pose = {"Body": [("loc", (0, 0, 0.03 * up)), (Y, -22 * up), (Z, 6 * sway)], "Abdomen": [(Y, 14 * up)], **fangs(30 * up, -10 * up)}
    feet = {}
    for side, s in (("L", 1), ("R", -1)):
        feet[f"{side}1"] = (-0.12 * up, s * 0.12 * up, (0.42 + 0.05 * sway * s) * up)
        feet[f"{side}2"] = (0, s * 0.04 * up, (0.14 + 0.04 * wave(t / 20, 3, 0.25 * s)) * up)
    return spider_feet(pose, feet)


def lurker_feet(pose, feet=None):
    """Plant the lurker's sprawled feet at their rest spots plus ``feet[leg]`` through the posed body (#968)."""
    return solve_feet(pose, feet or {}, LURKER_REST, LURKER_PIVOT)


def lurker_gait(u, stride, lift):
    """A sprawling diagonal gait, each foot furthest back when the body bends towards its side. A foot has no ankle, so it
    rises a little as its shin leans and the webbing rolls over the ground rather than into it."""
    return {leg: (x, 0, z + 0.17 * abs(x)) for leg, phase in (("FL", 0.25), ("HR", 0.25), ("FR", 0.75), ("HL", 0.75))
            for x, z in [even_step(u + phase, stride, lift)]}


def lurker_turned(yaw, lifts):
    """Feet that follow the body as it swings ``yaw[leg]`` degrees round its hips, ``lifts[leg]`` metres off the ground."""
    feet = {}
    for leg, (_, _, _, foot) in LURKER_REST.items():
        arm = Vector((foot.x - LURKER_PIVOT.x, foot.y, 0))
        feet[leg] = Quaternion(Z, math.radians(yaw[leg])) @ arm - arm + Vector((0, 0, lifts[leg]))
    return feet


def lurker_spine(pose, u, bend, cycles=1):
    """A travelling side-to-side wave from the head down the tail."""
    pose.setdefault("Body", []).append((Z, bend * wave(u, cycles)))
    pose.setdefault("Head", []).append((Z, -1.2 * bend * wave(u, cycles)))
    for i, bone in enumerate(("Tail1", "Tail2", "Tail3"), 1):
        pose.setdefault(bone, []).append((Z, -bend * (1 + 0.3 * i) * wave(u, cycles, 0.1 * i)))
    return pose


def lurker_pose(clip, u):
    if clip in REACTIONS:
        return lurker_reaction(clip, u)
    t = u * CLIP_FRAMES["marsh-lurker"][clip]
    if clip == "Idle":
        look = curve(u, (0.3, 0), (0.4, 1), (0.6, 1), (0.7, 0))
        pose = {"Body": [("loc", (0, 0, 0.004 * wave(u, 2)))], "Head": [(Z, 14 * look), (Y, -3 * look)], "Jaw": [(Y, 3 * max(0.0, wave(u, 6)))]}
        return lurker_feet(lurker_spine(pose, u, 3))
    if clip in ("Walk", "Run"):
        run = clip == "Run"
        pose = {"Body": [("loc", (0, 0, 0.006 * abs(wave(u, 2)))), (X, 3 * wave(u, 1, 0.25))], "Head": [(Y, -4 if run else 0)]}
        return lurker_feet(lurker_spine(pose, u, 12 if run else 8), lurker_gait(u, 0.07 if run else 0.06, 0.05 if run else 0.035))
    if clip == "Eat":
        # Snapping up small prey from the mud: the head dips, the jaw gulps.
        gulp = max(0.0, wave(u, 3)) ** 2
        pose = {"Body": [(Y, 1)], "Head": [(Y, 2 + 5 * gulp), (Z, 6 * wave(u, 1))], "Jaw": [(Y, 17 * gulp)]}
        return lurker_feet(lurker_spine(pose, u, 2))
    if clip == "Attack_A":
        # Snapping bite: it sinks back on its hind legs, head drawn up and jaw gaping, then the hind legs drive the whole
        # body forward off a leap of the forefeet and the jaw slams shut (lands at 8/18), and it worries what it caught.
        k = lambda *keys: curve(t, (0, 0), *keys, (18, 0))
        shake = math.sin(2 * math.pi * (t - 8) / 3) * curve(t, (8, 0), (9, 1), (11, 1), (12.5, 0))
        pose = {"Body": [("loc", (k((5, -0.07), (8, 0.17), (11, 0.14)), 0, k((5, -0.012), (6.5, 0.03), (8, -0.01)))), (Y, k((5, -8), (8, 2), (11, 1))), (Z, 5 * shake)],
                "Head": [(Y, k((5, -24), (8, 5), (11, 3))), (Z, 14 * shake), (X, 16 * shake)], "Jaw": [(Y, k((3, 30), (6, 46), (7.2, 40), (8, 0)))],
                "Tail1": [(Z, k((5, 14), (8, -8)) - 10 * shake), (Y, k((5, 10), (8, 3)))], "Tail2": [(Z, k((5, 12), (9, -10)) - 14 * shake)]}
        fore = curve(t, (5, 0), (8, 0.15), (12.5, 0.15), (16, 0))
        leap = 0.05 * curve(t, (5, 0), (6.5, 1), (8, 0))
        back = [0.03 * curve(t, (12 + s, 0), (13.5 + s, 1), (15 + s, 0)) for s in (0, 1.5)]
        hind = [(curve(t, (7, 0), (9.5, 0.08), (12 + s, 0.08), (15 + s, 0)), 0.025 * curve(t, (7 + s, 0), (8 + s, 1), (9 + s, 0)) + back[i]) for i, s in enumerate((0, 0.5))]
        return lurker_feet(pose, {"FL": (fore, 0, leap + back[0]), "FR": (fore, 0, leap + back[1]), "HL": (hind[0][0], 0, hind[0][1]), "HR": (hind[1][0], 0, hind[1][1])})
    if clip == "Attack_B":
        # Tail lash: coils with the tail cocked right, then stamps round so the whole body throws the tail, lifted clear of
        # its own hind leg, across to the front-left (lands at 14/26), and unwinds on its feet.
        k = lambda *keys: curve(t, (0, 0), *keys, (26, 0))
        turn = lambda lag: curve(t - lag, (0, 0), (7, 16), (10, -8), (13, -38), (17, -34), (24, 0))
        pose = {"Body": [(X, k((8, -5), (13, 7), (17, 4))), (Z, k((8, 18), (11, -12), (14, -40), (17, -35))), ("loc", (0, 0, k((8, -0.01), (12, 0.03), (14, 0.01))))],
                "Head": [(Z, k((8, -16), (14, 36), (17, 30))), (Y, k((14, -8)))], "Jaw": [(Y, k((10, 0), (13, 24), (17, 0)))]}
        for i, bone in enumerate(("Tail1", "Tail2", "Tail3")):
            pose[bone] = [(Y, k((8, 10 + 4 * i), (12, (36, 4, -4)[i]), (15, (32, 4, -4)[i]), (19, 12))),
                          (Z, k((8, 22), (11 + i * 0.7, 10), (12.5 + i * 0.7, -52 - 9 * i), (17 + i, -34), (21, -8)))]
        yaw, lifts = {}, {}
        for leg, lag in (("FL", 0.0), ("HR", 0.5), ("FR", 1.0), ("HL", 1.0)):
            yaw[leg] = turn(lag)
            lifts[leg] = 0.03 * curve(t - lag, (2, 0), (4, 1), (6, 0)) + 0.045 * curve(t - lag, (8, 0), (10.5, 1), (13, 0)) + 0.03 * curve(t - lag, (18, 0), (21, 1), (24, 0))
        return lurker_feet(pose, lurker_turned(yaw, lifts))
    if clip == "Hit":
        jolt = curve(t, (0, 0), (2, 1), (8, 0))
        return lurker_feet({"Body": [("loc", (-0.05 * jolt, 0, 0.025 * jolt)), (X, -6 * jolt)], "Head": [(Y, -16 * jolt), (Z, -14 * jolt)],
                            "Jaw": [(Y, 14 * jolt)], "Tail1": [(Z, 20 * jolt)], "Tail2": [(Z, 18 * jolt)]})
    if clip == "Death":
        # Thrashes, then rolls belly-up and goes limp, jaw slack and tail curled.
        thrash = math.sin(2 * math.pi * t / 4) * curve(t, (0, 0), (2, 1), (8, 1), (11, 0))
        flip = curve(t, (8, 0), (20, 1))
        settle = curve(t, (20, 0), (23, 1), (26, 0))
        roll = math.radians(175 * flip)
        pose = {"Body": [("loc", (0, 0, 0.12 * math.sin(roll) - 0.095 * flip + 0.012 * settle)), (Z, 14 * thrash), (X, -175 * flip)],
                "Head": [(Z, -18 * thrash), (Y, -10 * flip)], "Jaw": [(Y, curve(t, (0, 0), (4, 30), (10, 18), (20, 22)))]}
        for i, bone in enumerate(("Tail1", "Tail2", "Tail3"), 1):
            pose[bone] = [(Z, -20 * thrash * i * 0.6 + 14 * flip * i)]
        for leg in ("FL", "FR", "HL", "HR"):
            s = 1 if leg[1] == "L" else -1
            # the legs fold back along the flanks as it rolls over them
            pose[f"Leg{leg}"] = [(X, s * (22 * flip - 15 * settle * 0.3)), (Z, s * (10 * thrash + 60 * math.sin(roll)))]
            pose[f"Shin{leg}"] = [(X, -s * 30 * flip)]
        return pose
    # Alert: rises on its forelegs, head up, jaw gaping in a trembling hiss, tail raised and lashing.
    up = curve(t, (0, 0), (5, 1), (16, 1), (20, 0))
    tremble = math.sin(2 * math.pi * t / 2) * up
    pose = {"Body": [(Y, -12 * up), ("loc", (0, 0, 0.03 * up))], "Head": [(Y, -14 * up)], "Jaw": [(Y, 34 * up + 3 * tremble)],
            "Tail1": [(Y, 14 * up)], "Tail2": [(Y, 10 * up), (Z, 22 * wave(t / 20, 2) * up)], "Tail3": [(Z, 26 * wave(t / 20, 2, 0.15) * up)]}
    return lurker_feet(pose)


# ---------------------------------------------------------------- authored hit reactions (#945)

def spider_reaction(clip, u):
    """The spider's flinches and stagger with its feet planted by the solve; its knockback flips it over with its legs flailing."""
    c = reaction_time("spider", clip, u, unit=True)
    if clip in ("hit_flinch_left", "hit_flinch_right"):
        # Knocked aside: the body lurches off its planted feet and tips away, the abdomen swings the other way, the legs on
        # the struck side snap up off the ground and the fangs flare.
        s = flinch_side(clip)
        jolt, whip = flinch_curves(c)
        pose = {"Body": [("loc", (-0.03 * jolt, s * 0.09 * jolt, 0.04 * jolt)), (Z, s * 14 * jolt), (X, -s * 19 * jolt)],
                "Abdomen": [(Z, -s * 26 * whip), (Y, -14 * jolt)], **fangs(30 * max(0.0, whip), -8 * jolt)}
        feet = {}
        for leg in SPIDER_REST:
            if (leg[0] == "L") == (s < 0):  # the struck side
                feet[leg] = (0, s * 0.04 * max(0.0, jolt), 0.12 * max(0.0, jolt) * (1.4 if leg[1] in "12" else 1))
        return spider_feet(pose, feet)
    if clip == "hit_stagger":
        # Rocked back onto its hind legs, forelegs flung high, it skitters back two steps, sways, and skitters forward again.
        impact = curve(c, (0, 0), (2, 1), (6, 0.8), (11, 0.2), (16, 0))
        sway = math.sin(2 * math.pi * (c - 3) / 7) * curve(c, (2, 0), (5, 1), (14, 0.4), (19, 0))
        back = curve(c, (0, 0), (4, -0.1), (12, -0.1), (18, 0))
        pose = {"Body": [("loc", (back, 0.02 * sway, 0.05 * impact)), (Y, -28 * impact), (X, -10 * sway)],
                "Abdomen": [(Y, 22 * impact), (Z, -14 * sway)], **fangs(34 * impact, -14 * impact)}
        feet = {}
        for leg in SPIDER_REST:  # the alternating tetrapods: L1, R2, L3 and R4 in two short steps, the others in one
            at, lift = stepping(c, ((1, 4, -0.05, 0.06), (4, 7, -0.1, 0.05), (12, 15, -0.03, 0.05), (16, 19, 0, 0.04))
                                if leg in ("L1", "R2", "L3", "R4") else ((2.5, 5.5, -0.1, 0.06), (14, 17.5, 0, 0.05)))
            feet[leg] = (at, 0, lift)
        for side, sgn in (("L", 1), ("R", -1)):
            fore = feet[f"{side}1"]
            feet[f"{side}1"] = (fore[0] - 0.22 * impact, sgn * 0.08 * impact, fore[2] + 0.45 * impact)
        return spider_feet(pose, feet)
    # Knockback: flipped clean over onto its back, every leg curling up and flailing, it lies kicking, then rolls back the
    # way it came and lands on its feet with a crouch and a shiver.
    hit = curve(c, (0, 0), (2, 1), (5, 0))
    flip = curve(c, (1, 0), (7, 1), (14, 1), (20, 0))
    raise_, curl = curve(c, (0, 0), (3, 1), (17, 1), (20, 0)), curve(c, (2, 0), (6, 1), (15, 1), (19, 0))
    if c >= 20:
        crouch = curve(c, (20, 0), (21.5, 1), (25, 0))
        shiver = math.sin(2 * math.pi * c / 2) * curve(c, (21, 0), (23, 1), (27, 0))
        pose = {"Body": [("loc", (0, 0, -0.05 * crouch)), (X, 4 * shiver), (Y, 5 * crouch)], "Abdomen": [(Y, -10 * crouch + 5 * shiver)],
                **fangs(12 * crouch, 0)}
        return spider_feet(pose, {})
    roll = math.radians(176 * flip)
    flail = curve(c, (5, 0), (8, 1), (14, 1), (17, 0))
    pose = {"Body": [("loc", (-0.06 * hit, 0, 0.1 * raise_ * (1 - flip) + 0.08 * hit + 0.14 * math.sin(roll) - 0.05 * flip)), (Y, -18 * hit), (X, 176 * flip)],
            "Abdomen": [(Y, -14 * curl + 10 * flail * math.sin(2 * math.pi * c / 3))], **fangs(30 * flail * max(0.0, math.sin(2 * math.pi * c / 2.5)) + 12 * curl, 10 * curl)}
    for i, (leg, (d, *_rest)) in enumerate(SPIDER_REST.items()):
        lift = Vector(d).cross(Vector((0, 0, 1))).to_tuple()
        kick = math.sin(2 * math.pi * (c / 2.5 + i * 0.37))
        pose[f"Leg{leg}"] = [(lift, 40 * raise_ - 115 * flip + 22 * kick * flail)]
        pose[f"Shin{leg}"] = [(lift, -40 * curl + 25 * kick * flail)]
    return pose


def lurker_reaction(clip, u):
    """The marsh lurker's flinches and stagger, its sprawl bracing, and its knockback, flipped belly-up and back."""
    c = reaction_time("marsh-lurker", clip, u, unit=True)
    if clip in ("hit_flinch_left", "hit_flinch_right"):
        # Its whole length bends away from the blow like a struck whip: the body shoved aside and rolled, the head and tail
        # swinging away, the jaw snapping open, the legs on the struck side lifting.
        s = flinch_side(clip)
        jolt, whip = flinch_curves(c)
        pose = {"Body": [("loc", (-0.03 * jolt, s * 0.09 * jolt, 0.03 * jolt)), (Z, -s * 14 * jolt), (X, -s * 22 * jolt)],
                "Head": [(Z, s * 40 * whip), (Y, -18 * whip)], "Jaw": [(Y, 40 * max(0.0, whip))]}
        for i, bone in enumerate(("Tail1", "Tail2", "Tail3")):
            pose[bone] = [(Z, s * (18 + 8 * i) * curve(c, (0, 0), (2 + i, 1), (5 + i, 0.3), (10 + i * 0.5, -0.15), (14, 0)))]
        struck, lift = "L" if s < 0 else "R", max(0.0, jolt)
        return lurker_feet(pose, {leg: (0, s * 0.07 * lift, (0.07 if leg[0] == "F" else 0.05) * lift) for leg in LURKER_REST if leg[1] == struck})
    if clip == "hit_stagger":
        # Reared up off its forelegs with the jaw gaping, thrown back, it slaps down, thrashes its head as if dazed and the
        # tail lashes, then settles flat.
        impact = curve(c, (0, 0), (2, 1), (6, 0.8), (11, 0.2), (16, 0))
        slam = curve(c, (6, 0), (7.5, 1), (11, 0))
        daze = math.sin(2 * math.pi * (c - 6) / 5) * curve(c, (6, 0), (9, 1), (15, 1), (20, 0))
        lash = math.sin(2 * math.pi * (c - 2) / 6) * curve(c, (2, 0), (5, 1), (15, 0.6), (21, 0))
        pose = {"Body": [("loc", (curve(c, (0, 0), (3, -0.1), (12, -0.1), (18, 0)), 0, 0.05 * impact - 0.015 * slam)), (Y, -22 * impact + 5 * slam),
                         (Z, 8 * lash)],
                "Head": [(Y, -26 * impact + 8 * slam), (Z, 22 * daze)], "Jaw": [(Y, 44 * impact + 10 * max(0.0, daze))],
                "Tail1": [(Y, 18 * impact), (Z, -14 * lash)], "Tail2": [(Z, -22 * lash)], "Tail3": [(Z, -30 * lash)]}
        # The forefeet are thrown up and slap down a step back; the hind feet shuffle back under it; all step forward again.
        feet = {}
        for leg, moves in (("FL", ((0, 7, -0.09, 0.17), (13, 16.5, 0, 0.03))), ("FR", ((0, 7.5, -0.09, 0.15), (14.5, 18, 0, 0.03))),
                           ("HL", ((1.5, 5, -0.09, 0.03), (12, 15, 0, 0.03))), ("HR", ((3, 6.5, -0.09, 0.03), (13.5, 17, 0, 0.03)))):
            at, lift = stepping(c, moves)
            feet[leg] = (at, 0, lift)
        return lurker_feet(pose, feet)
    # Knockback: flipped belly-up, it thrashes on its back, jaw gaping and tail lashing, rolls back over with a twist and
    # shakes itself off.
    hit = curve(c, (0, 0), (2, 1), (5, 0))
    flip = curve(c, (1, 0), (7, 1), (14, 1), (20, 0))
    thrash = math.sin(2 * math.pi * c / 4) * curve(c, (6, 0), (8, 1), (14, 1), (17, 0))
    shake = math.sin(2 * math.pi * (c - 21) / 3) * curve(c, (21, 0), (22, 1), (26, 1), (29, 0))
    roll = math.radians(172 * flip)
    pose = {"Body": [("loc", (-0.06 * hit, 0, 0.12 * math.sin(roll) - 0.095 * flip + 0.05 * hit)), (Y, -16 * hit), (Z, 14 * thrash + 10 * shake),
                     (X, -172 * flip)],
            "Head": [(Y, -20 * hit - 10 * flip), (Z, -18 * thrash - 16 * shake)], "Jaw": [(Y, curve(c, (0, 0), (2, 40), (6, 20), (9, 36), (15, 30), (19, 0)))]}
    for i, bone in enumerate(("Tail1", "Tail2", "Tail3"), 1):
        pose[bone] = [(Z, -20 * thrash * i * 0.6 + 18 * shake * i * 0.5 + 10 * flip * i)]
    for leg in ("FL", "FR", "HL", "HR"):
        side = 1 if leg[1] == "L" else -1
        kick = math.sin(2 * math.pi * (c / 3 + (0.5 if leg in ("FR", "HL") else 0)))
        pose[f"Leg{leg}"] = [(X, side * (24 * flip + 20 * kick * thrash)), (Z, side * (12 * thrash + 60 * math.sin(roll)))]
        pose[f"Shin{leg}"] = [(X, -side * 30 * flip)]
    return pose


# ---------------------------------------------------------------- marsh adder (#778)

# The adder's spine: ADDER_SEGMENTS equal bones running back from the neck joint at ADDER_NECK_X, with the head forward
# of it. The body's radius along its length (metres from the neck); it lies slightly flattened on the ground.
ADDER_SEGMENTS, ADDER_SEG, ADDER_NECK_X, ADDER_FLAT = 14, 0.093, 0.62, 0.85
ADDER_LENGTH = ADDER_SEGMENTS * ADDER_SEG


def adder_radius(s):
    return curve(s, (0.0, 0.021), (0.12, 0.024), (0.45, 0.037), (0.85, 0.036), (1.06, 0.026), (ADDER_LENGTH, 0.004))


def adder_rest():
    """Spine joints (neck first) at rest: lying straight back along -X."""
    return [Vector((ADDER_NECK_X - i * ADDER_SEG, 0, ADDER_FLAT * adder_radius(i * ADDER_SEG))) for i in range(ADDER_SEGMENTS + 1)]


ADDER_REST = adder_rest()


def build_adder(collection):
    rest = ADDER_REST
    n, h = rest[0], ADDER_FLAT * adder_radius(0.0)
    bones = [(f"Spine{i + 1}", tuple(rest[i]), tuple(rest[i + 1]), f"Spine{i}" if i else None) for i in range(ADDER_SEGMENTS)]
    bones += [("Head", tuple(n), (n.x + 0.06, 0, h), "Spine1"), ("Jaw", (n.x + 0.005, 0, h - 0.008), (n.x + 0.06, 0, h - 0.012), "Head"),
              ("Tongue", (n.x + 0.03, 0, h - 0.004), (n.x + 0.07, 0, h - 0.004), "Head")]
    return baked("Adder", bones, collection, body, "marsh-adder", ADDER_REST, adder_radius, ADDER_FLAT)


def frame_of(direction, up):
    d = direction.normalized()
    side = up.cross(d)
    side = side.normalized() if side.length > 1e-6 else Vector((0, 1, 0))
    return Matrix((d, side, d.cross(side))).transposed()  # columns: along, side, up


def adder_assemble(points, head=None, roll=0.0, twist=0.0, jaw=0.0, tongue=0.0, flick=0.0):
    """The adder's pose from its spine joints (neck first, armature space): the neck bone set by a look-at frame (rolled
    ``roll`` degrees, then ``twist`` more spread down the body), every later bone by parallel transport, so a coil or a
    roll never flips the pattern. ``head`` is the snout's world direction (default: along the neck)."""
    pose = {"Spine1": [("loc", tuple(points[0] - ADDER_REST[0]))]}
    world, parent = [], None
    for i in range(ADDER_SEGMENTS):
        rest_dir = ADDER_REST[i + 1] - ADDER_REST[i]
        new_dir = points[i + 1] - points[i]
        if parent is None:
            spin = Quaternion(new_dir.normalized(), math.radians(roll))
            w = (spin.to_matrix() @ frame_of(new_dir, Vector((0, 0, 1))) @ frame_of(rest_dir, Vector((0, 0, 1))).inverted()).to_quaternion()
        else:
            moved = parent @ rest_dir
            w = moved.rotation_difference(new_dir) @ parent
            if twist:
                w = Quaternion(new_dir.normalized(), math.radians(twist / ADDER_SEGMENTS)) @ w
        local = (parent.inverted() @ w) if parent is not None else w
        axis, angle = local.to_axis_angle()
        pose.setdefault(f"Spine{i + 1}", []).append((tuple(axis), math.degrees(angle)))
        world.append(w)
        parent = w
    neck = world[0]
    snout = neck @ Vector((1, 0, 0)) if head is None else Vector(head)
    rest_head = Vector((1, 0, 0))
    w_head = (neck @ rest_head).rotation_difference(snout) @ neck
    axis, angle = (neck.inverted() @ w_head).to_axis_angle()
    pose["Head"] = [(tuple(axis), math.degrees(angle))]
    pose["Jaw"] = [(Y, jaw)]
    pose["Tongue"] = [("loc", (tongue, 0, 0)), (Z, flick)]
    return pose


def adder_ground(points):
    """Rest each joint on the ground at its body radius."""
    return [Vector((p.x, p.y, ADDER_FLAT * adder_radius(i * ADDER_SEG))) for i, p in enumerate(points)]


def adder_turtle(start, heading, turns):
    """Joints on the ground from the neck back: each bone ADDER_SEG long, its heading (degrees about +Z, 180 = straight
    back) turned by ``turns[i]``."""
    points, h = [Vector(start)], heading
    for i in range(ADDER_SEGMENTS):
        h += turns[i]
        a = math.radians(h)
        points.append(points[-1] + ADDER_SEG * Vector((math.cos(a), math.sin(a), 0)))
    return points


def adder_raise(points, heights, anchor):
    """Raise joints ``0 .. anchor - 1`` by ``heights`` (neck first) above the ground, working forward from the joint
    ``anchor``, which stays put: each bone keeps its length, so a raised neck draws the head back along the body."""
    out = [Vector(p) for p in points]
    for i in range(anchor - 1, -1, -1):
        z = ADDER_FLAT * adder_radius(i * ADDER_SEG) + (heights[i] if i < len(heights) else 0.0)
        flat = (points[i] - points[i + 1]).to_2d()
        dz = z - out[i + 1].z
        run = math.sqrt(max(ADDER_SEG * ADDER_SEG - dz * dz, 1e-6))
        step = flat.normalized() * run
        out[i] = Vector((out[i + 1].x + step.x, out[i + 1].y + step.y, z))
    return out


ADDER_SLITHER = {"wavelength": 0.46, "amplitude": 0.065}


def adder_slither(u):
    """Lateral undulation: the joints lie on one fixed sine path in the world and slide along it, so with the root
    moving forward a wavelength per loop every part of the body follows the path the head took."""
    lam, amp, ds = ADDER_SLITHER["wavelength"], ADDER_SLITHER["amplitude"], 0.002
    top = ADDER_NECK_X + lam + 0.1
    pts = [Vector((top - i * ds, amp * math.sin(2 * math.pi * (top - i * ds) / lam), 0)) for i in range(int((lam + 1.9) / ds))]
    arc = [0.0]
    for a, b in zip(pts, pts[1:]):
        arc.append(arc[-1] + (a - b).length)
    neck_index, one_wave = round((lam + 0.1) / ds), round(0.1 / ds)
    per = arc[neck_index] - arc[one_wave]
    joints = []
    for i in range(ADDER_SEGMENTS + 1):
        target = arc[neck_index] - per * u + i * ADDER_SEG
        j = min(bisect.bisect_right(arc, target) - 1, len(arc) - 2)
        p = pts[j].lerp(pts[j + 1], (target - arc[j]) / (arc[j + 1] - arc[j]))
        joints.append(Vector((p.x - lam * u, p.y, 0)))
    return adder_ground(joints)


def adder_coil():
    """The resting coil: the body spirals out flat on the ground, rings a body's width apart, and the neck rises from
    the inner ring to hold the head over the coil, facing forward."""
    turns, radius = [0.0, 40.0], 0.11
    for _ in range(2, ADDER_SEGMENTS):
        turns.append(math.degrees(ADDER_SEG / radius))
        radius += 0.096 * ADDER_SEG / (2 * math.pi * radius)
    pts = adder_ground(adder_turtle(Vector((0.1, -0.1, 0.0)), 180.0, turns))
    return adder_raise(pts, [0.15, 0.085, 0.025], 3)


# The warning posture's horizontal bends (degrees per bone, neck first). Joint ADDER_ANCHOR and everything behind it
# stay where they are through the warning, the strike and the recovery.
ADDER_BEND = (0.0, 18.0, 22.0, 14.0, -30.0, -40.0, -38.0, -20.0, 22.0, 30.0, 24.0, 12.0, 0.0, 0.0)
ADDER_ANCHOR = 8
ADDER_WARN = adder_ground(adder_turtle(Vector((0.12, 0.0, 0.0)), 180.0, ADDER_BEND))


def adder_warn(sway=0.0, coil=0.0, strike=0.0):
    """The forebody raised in an S, head level and forward, the rest lying in a horizontal S behind. ``coil`` raises it
    and draws the head back (the strike's cock); ``strike`` (0..1) straightens the forebody forward and down along the
    ground from the anchored joint; ``sway`` (degrees) swings the raised part side to side."""
    a = ADDER_ANCHOR
    heading = 180.0 + sum(ADDER_BEND[:a + 1])
    total = sum(ADDER_BEND[1:a + 1])
    turns = [(1 - strike) * ADDER_BEND[i] + strike * total / a for i in range(a + 1)]
    turns[1] += sway
    turns[3] -= sway
    pts = [Vector(p) for p in ADDER_WARN]
    for i in range(a - 1, -1, -1):
        heading -= turns[i + 1]
        h = math.radians(heading)
        pts[i] = pts[i + 1] - ADDER_SEG * Vector((math.cos(h), math.sin(h), 0))
    lift = (0.2 + 0.04 * coil, 0.238 + 0.045 * coil, 0.212 + 0.045 * coil, 0.135 + 0.03 * coil, 0.052 + 0.012 * coil, 0.01)  # no joint bends 50 degrees
    heights = [v * (1 - strike) for v in lift]
    heights[0] += 0.035 * strike  # the struck head stays just off the ground
    return adder_raise(adder_ground(pts), heights, a)
def adder_pose(clip, u):
    t = u * CLIP_FRAMES["marsh-adder"][clip]
    if clip == "Idle_Coil_Loop":
        flicks = sum(curve(u, (c - 0.02, 0), (c, 1), (c + 0.02, 0)) for c in (0.3, 0.35, 0.4, 0.76, 0.81))
        pts = adder_coil()
        pts[0] = pts[0] + Vector((0.004 * wave(u, 1), 0.01 * wave(u, 1, 0.25), 0.003 * wave(u, 2)))
        look = curve(u, (0.45, 0), (0.52, 1), (0.66, 1), (0.72, 0))
        return adder_assemble(pts, head=(math.cos(math.radians(25 * look)), math.sin(math.radians(25 * look)), -0.05), tongue=0.03 * flicks,
                              flick=10 * wave(u, 24) * flicks)
    if clip == "Slither_Loop":
        pts = adder_slither(u)
        direction = (pts[0] - pts[2]).normalized().lerp(Vector((1, 0, 0)), 0.5)
        direction.z = -0.05
        flick = curve(u, (0.5, 0), (0.55, 1), (0.62, 0))
        return adder_assemble(pts, head=tuple(direction), tongue=0.03 * flick, flick=12 * wave(u, 12) * flick)
    if clip == "Warn_Hiss_Loop":
        sway = 7 * wave(u, 1)
        hiss = max(0.0, wave(u, 2, -0.1)) ** 0.7
        pts = adder_warn(sway=sway, coil=0.25 + 0.15 * hiss)
        return adder_assemble(pts, head=(1, 0.1 * wave(u, 1), -0.08), jaw=8 + 34 * hiss, tongue=0.035 * (1 - hiss) * max(0.0, wave(u, 4)),
                              flick=10 * wave(u, 16))
    if clip == "Strike":
        # Cocks back for two frames, then the S whips straight: the head shoots forward and down, the jaw gaping to the
        # bite at 5 (contact), and the body ends stretched along the ground.
        coil = curve(t, (0, 0.25), (2, 1), (3, 1), (4, 0))
        strike = curve(t, (2, 0), (5, 1))
        pts = adder_warn(coil=coil, strike=strike)
        jaw = curve(t, (0, 8), (2, 30), (4, 70), (4.7, 70), (5.2, 10), (10, 6))
        return adder_assemble(pts, head=(1, 0, -0.08 - 0.12 * strike), jaw=jaw)
    if clip == "Strike_Recover":
        # Exposed: lies stretched out with its head down for a beat, then slowly gathers the S back up into the warning
        # posture it started from.
        back = curve(t, (6, 0), (19, 1))
        pts = adder_warn(coil=0.25 * back, strike=1 - back)
        return adder_assemble(pts, head=(1, 0, -0.2 + 0.12 * back), jaw=6 + 2 * back)
    if clip == "Hit":
        jolt = curve(t, (0, 0), (2, 1), (8, 0))
        pts = adder_warn(sway=-14 * jolt, coil=0.25 + 0.6 * jolt)
        return adder_assemble(pts, head=(1, -0.3 * jolt, -0.08 + 0.3 * jolt), jaw=8 + 40 * jolt, roll=12 * jolt)
    # Death: writhes, rolls belly-up along its length and goes limp, stretched out.
    thrash = curve(t, (0, 0), (2, 1), (12, 1), (18, 0))
    writhe = math.sin(2 * math.pi * t / 6) * thrash
    fall = curve(t, (4, 0), (20, 1))
    pts = adder_warn(sway=22 * writhe, coil=0.25 * (1 - fall), strike=fall * 0.85)
    for i, p in enumerate(pts):
        p.y += 0.05 * writhe * math.sin(i * 0.9) * (1 - fall)
        ground = ADDER_FLAT * adder_radius(i * ADDER_SEG)
        # Rolled, the wider side is down; mid-roll the body rides up a little over its own turning flank.
        p.z = max(p.z * (1 - fall) + ground * fall, ground) + 0.15 * ground * fall + 0.006 * fall + 0.02 * math.sin(math.pi * fall) + 0.014 * thrash
    return adder_assemble(pts, head=(1, 0.2 * writhe, -0.06 + 0.06 * fall), jaw=20 * (1 - fall) + 6, roll=150 * fall, twist=40 * fall)


# The stag's charge (#782) and the toad's hop (#783): (first frame, contact frame, metres) the consumer moves the root in a straight line
# while the clip gallops or hops in place.
CHARGES = {("stag", "Attack_A"): (8, 15, 2.0), ("bog-toad", "Attack_B"): (6, 14, 0.6),
           ("cave-bat", "Dive_Contact"): (0, 8, 2.4)}


# ---------------------------------------------------------------- river crayfish and bog toad (#783)

# A giant river crayfish: a broad, dull olive-brown carapace, a five-part segmented tail ending in the fan, long whip
# antennae, two differentiated claws (the right a heavy crusher, the left a slimmer cutter) whose outer finger opens, and
# four pairs of walking legs placed each frame by the spider's two-bone solve, so planted feet stay planted.
# Per walking-leg pair, front to back: degrees from forward, attachment x, horizontal reach to the foot, knee height.
CRAYFISH_LEGS = ((60, 0.1, 0.19, 0.16), (80, 0.05, 0.2, 0.17), (100, 0.0, 0.19, 0.17), (120, -0.05, 0.17, 0.15))
CRAYFISH_PIVOT = Vector((-0.1, 0, 0.15))  # the Body bone's head
CRAYFISH_CLAWS = {"L": (1, 1.1), "R": (-1, 1.6)}  # side and size: the right is the heavy crusher
CRAYFISH_HAND_Y = 0.13  # the claws are held forward, this far out from the midline


def crayfish_hand(size):
    """A claw of ``size``: the palm's radii, where its fingers start and where they end (x). The crusher is broad and short
    fingered, the cutter slimmer with longer fingers."""
    palm = (0.08 + 0.02 * size, 0.035 * size, 0.025 * size)
    fingers = 0.31 + 1.5 * palm[0]
    return palm, fingers, fingers + 0.2 - 0.03 * size


def crayfish_rest():
    legs = {}
    for i, (angle, x, reach, knee) in enumerate(CRAYFISH_LEGS, 1):
        a = math.radians(angle)
        for side, s in (("L", 1), ("R", -1)):
            d = Vector((math.cos(a), s * math.sin(a), 0))
            attach = Vector((x, s * 0.06, 0.1))
            legs[f"{side}{i}"] = (d, attach, attach + d * reach * 0.45 + Vector((0, 0, knee - 0.1)), Vector((x, s * 0.06, 0)) + d * reach)
    return legs


CRAYFISH_REST = crayfish_rest()


def build_crayfish(collection):
    bones = [("Body", tuple(CRAYFISH_PIVOT), (0.22, 0, 0.16), None),
             ("Tail1", (-0.12, 0, 0.15), (-0.23, 0, 0.14), "Body"), ("Tail2", (-0.23, 0, 0.14), (-0.33, 0, 0.12), "Tail1"),
             ("Tail3", (-0.33, 0, 0.12), (-0.42, 0, 0.1), "Tail2"), ("Fan", (-0.42, 0, 0.1), (-0.52, 0, 0.08), "Tail3")]
    for side, (s, size) in CRAYFISH_CLAWS.items():
        palm, fingers, tip = crayfish_hand(size)
        bones += [(f"Antenna{side}", (0.22, s * 0.035, 0.19), (0.4, s * 0.12, 0.23), "Body"),
                  (f"Arm{side}", (0.17, s * 0.07, 0.13), (0.31, s * CRAYFISH_HAND_Y, 0.15), "Body"),
                  (f"Hand{side}", (0.31, s * CRAYFISH_HAND_Y, 0.15), (tip, s * CRAYFISH_HAND_Y, 0.15), f"Arm{side}"),
                  (f"Finger{side}", (fingers, s * (CRAYFISH_HAND_Y + 0.6 * palm[1]), 0.15), (tip, s * (CRAYFISH_HAND_Y + 0.01), 0.15), f"Hand{side}")]
    for leg, (_, attach, knee, foot) in CRAYFISH_REST.items():
        bones += [(f"Leg{leg}", tuple(attach), tuple(knee), "Body"), (f"Shin{leg}", tuple(knee), tuple(foot), f"Leg{leg}")]
    hands = {side: (s, size, Vector((0.31, s * CRAYFISH_HAND_Y, 0.15)), *crayfish_hand(size)) for side, (s, size) in CRAYFISH_CLAWS.items()}
    return baked("Crayfish", bones, collection, sculpt, "river-crayfish", CRAYFISH_REST, hands)


def crayfish_feet(pose, feet):
    return solve_feet(pose, feet, CRAYFISH_REST, CRAYFISH_PIVOT)


def crayfish_claws(left, right):
    """Each claw (lift, spread, bend, gape) in degrees: the arm raised and swung out, the hand bent in, the dactyl open."""
    pose = {}
    for side, (lift, spread, bend, gape) in (("L", left), ("R", right)):
        s = CRAYFISH_CLAWS[side][0]
        pose[f"Arm{side}"] = [(Z, s * spread), (Y, -lift)]
        pose[f"Hand{side}"] = [(Z, -s * bend)]
        pose[f"Finger{side}"] = [(Z, s * gape)]
    return pose


def crayfish_gait(u, stride, lift, out):
    """Alternating legs, each foot swung forward and out to the side as it lifts."""
    feet = {}
    for leg, (d, *_rest) in CRAYFISH_REST.items():
        x, z = even_step(u + (0.5 if (leg[0] == "L") == (int(leg[1]) % 2 == 1) else 0.0), stride, lift)
        feet[leg] = (x + out * z / lift * d.x, out * z / lift * d.y, z)
    return feet


def crayfish_pose(clip, u):
    t = u * CLIP_FRAMES["river-crayfish"][clip]
    if clip == "Idle":
        open_l, open_r = 6 + 10 * max(0.0, wave(u, 2)), 4 + 8 * max(0.0, wave(u, 2, 0.4))
        pose = {"Body": [("loc", (0, 0, 0.004 * wave(u, 2)))], "Tail1": [(Y, 2 * wave(u, 1))], "Tail2": [(Y, 3 * wave(u, 1, 0.1))], "Fan": [(Y, 6 * wave(u, 2))],
                "AntennaL": [(Z, 16 * wave(u, 1)), (Y, -6 * wave(u, 2))], "AntennaR": [(Z, -16 * wave(u, 1, 0.3)), (Y, -6 * wave(u, 2, 0.2))],
                **crayfish_claws((10 + 3 * wave(u, 1), 4, 8, open_l), (8 + 2 * wave(u, 1, 0.5), 2, 10, open_r))}
        return crayfish_feet(pose, {})
    if clip in ("Walk", "Run"):
        run = clip == "Run"
        pose = {"Body": [("loc", (0, 0, (-0.02 if run else 0) + 0.005 * wave(u, 2))), (X, 2.5 * wave(u, 1))], "Fan": [(Y, 4 * wave(u, 2))],
                "AntennaL": [(Z, (-14 if run else 0) + 8 * wave(u, 1)), (Y, 8 if run else 0)], "AntennaR": [(Z, (14 if run else 0) - 8 * wave(u, 1, 0.2)), (Y, 8 if run else 0)],
                **(crayfish_claws((18, -12, 25, 2), (16, -12, 25, 2)) if run else crayfish_claws((12, 2, 8, 6), (10, 2, 10, 4)))}
        return crayfish_feet(pose, crayfish_gait(u, 0.07 if run else 0.045, 0.06 if run else 0.045, 0.03))
    if clip == "Eat":
        # Picks at the riverbed, each claw in turn tearing a morsel and folding it in under the rostrum to the mouthparts.
        pick_l, pick_r = max(0.0, wave(u, 2)) ** 1.5, max(0.0, wave(u, 2, 0.5)) ** 1.5
        pose = {"Body": [(Y, 4), ("loc", (0, 0, -0.01))], "AntennaL": [(Z, 10 * wave(u, 1))], "AntennaR": [(Z, -10 * wave(u, 1, 0.3))],
                **crayfish_claws((-4 - pick_l, -14 * pick_l, 10 + 50 * pick_l, 14 * (1 - pick_l)), (-4 - pick_r, -10 * pick_r, 10 + 45 * pick_r, 10 * (1 - pick_r)))}
        return crayfish_feet(pose, {})
    if clip == "Alert":
        # The warning: both claws lift high and wide with the fingers gaping, the body rears up on its legs, the tail
        # curls under and the antennae sweep at the threat; the raised claws tremble.
        up = curve(t, (0, 0), (5, 1), (19, 1), (24, 0))
        tremble = math.sin(2 * math.pi * t / 3) * up
        pose = {"Body": [("loc", (-0.02 * up, 0, 0.055 * up)), (Y, -5 * up)], "Tail1": [(Y, -3 * up)], "Tail2": [(Y, -5 * up)], "Tail3": [(Y, -5 * up)],
                "Fan": [(Y, -4 * up)], "AntennaL": [(Z, -10 * up + 10 * wave(t / 24, 2)), (Y, -10 * up)], "AntennaR": [(Z, 10 * up - 10 * wave(t / 24, 2, 0.2)), (Y, -10 * up)],
                **crayfish_claws((48 * up + 3 * tremble, 26 * up, -10 * up, 6 + 30 * up), (44 * up + 3 * tremble, 30 * up, -8 * up, 4 + 28 * up))}
        return crayfish_feet(pose, {})
    if clip == "Attack_A":
        # The committed pinch: a slow warning lift of both claws, the fingers gaping, held trembling; then the crayfish
        # lunges and the heavy right claw drives down and in, slamming shut at 18/30, and yanks before it lets go.
        k = lambda *keys: curve(t, (0, 0), *keys, (30, 0))
        raise_ = curve(t, (0, 0), (10, 1), (15, 1), (18, 0.2), (22, 0.15), (28, 0))
        lunge = curve(t, (14, 0), (18, 1), (21, 1), (27, 0))
        snap = curve(t, (16.5, 0), (18, 1), (23, 1), (25, 0))
        tremble = math.sin(2 * math.pi * t / 2.5) * curve(t, (9, 0), (10, 1), (14, 1), (15, 0))
        yank = math.sin(2 * math.pi * (t - 18) / 3) * curve(t, (18, 0), (19, 1), (21, 1), (22, 0))
        gape = curve(t, (2, 0), (10, 1), (17, 1))
        loc = (-0.04 * raise_ + 0.13 * lunge, 0.035 * raise_ - 0.012 * lunge)
        pose = {"Body": [("loc", (loc[0], 0, loc[1])), (Y, -9 * raise_ + 7 * lunge), (Z, -8 * yank)],
                "Tail1": [(Y, k((10, 6), (18, -4), (24, -2)))], "Tail2": [(Y, k((10, 6), (18, -5), (24, -2)))], "Fan": [(Y, k((10, 8), (18, -6)))],
                "AntennaL": [(Z, -12 * raise_), (Y, -8 * raise_)], "AntennaR": [(Z, 12 * raise_), (Y, -8 * raise_)],
                **crayfish_claws((40 * raise_ + 6 * lunge + 2 * tremble, 22 * raise_ - 4 * lunge, -6 * raise_ + 18 * lunge, 6 + 26 * gape * (1 - snap)),
                                 (54 * raise_ - 10 * lunge + 3 * tremble, 30 * raise_ - 20 * lunge + 6 * yank, -10 * raise_ + 12 * lunge, 4 + 40 * gape * (1 - snap)))}
        step = curve(t, (14, 0), (17, 1), (22, 1), (27, 0))
        feet = {}
        for leg in CRAYFISH_REST:
            first = (leg[0] == "L") == (int(leg[1]) % 2 == 1)
            lift = 0.03 * (curve(t, (14, 0), (15.5, 1), (17, 0)) if first else curve(t, (15, 0), (16.5, 1), (18, 0)))
            lift += 0.025 * (curve(t, (22, 0), (23.5, 1), (25, 0)) if first else curve(t, (24, 0), (25.5, 1), (27, 0)))
            feet[leg] = (0.08 * step, 0, lift)
        return crayfish_feet(pose, feet)
    if clip == "Attack_B":
        # Scissor clamp: both claws swing out wide with the fingers open, then sweep in together and clamp shut across the
        # front at 12/24 as the body surges forward and twists.
        k = lambda *keys: curve(t, (0, 0), *keys, (24, 0))
        wide = curve(t, (0, 0), (7, 1), (9, 1), (12, 0))
        clamp = curve(t, (9, 0), (12, 1), (15, 1), (20, 0))
        loc = (k((7, -0.04), (12, 0.07), (15, 0.06)), k((7, 0.02), (12, -0.008)))
        pose = {"Body": [("loc", (loc[0], 0, loc[1])), (Y, k((7, -7), (12, 5), (15, 4))), (Z, k((7, 5), (12, -4), (15, -3)))],
                "Tail1": [(Y, k((7, 6), (12, -3)))], "Tail2": [(Y, k((7, 6), (12, -4)))], "Fan": [(Y, k((12, -5)))],
                **crayfish_claws((20 * wide + 6 * clamp, 50 * wide - 18 * clamp, -16 * wide + 30 * clamp, 6 + 30 * wide * (1 - clamp)),
                                 (18 * wide + 4 * clamp, 54 * wide - 20 * clamp, -16 * wide + 28 * clamp, 4 + 34 * wide * (1 - clamp)))}
        step = curve(t, (9, 0), (12, 1), (16, 1), (21, 0))
        return crayfish_feet(pose, {leg: (0.05 * step, 0, 0.025 * curve(t, (9, 0), (10.5, 1), (12, 0)) if leg[1] in "13" else 0.0) for leg in CRAYFISH_REST})
    if clip == "Hit":
        jolt = curve(t, (0, 0), (2, 1), (8, 0))
        pose = {"Body": [("loc", (-0.05 * jolt, 0, 0.02 * jolt)), (Y, -6 * jolt), (X, 5 * jolt)], "Tail1": [(Y, 8 * jolt)], "Tail2": [(Y, 10 * jolt)],
                "Fan": [(Y, 10 * jolt)], "AntennaL": [(Y, -14 * jolt)], "AntennaR": [(Y, -14 * jolt)],
                **crayfish_claws((10 + 24 * jolt, 4 + 14 * jolt, 8 - 10 * jolt, 6 + 20 * jolt), (8 + 26 * jolt, 2 + 14 * jolt, 10 - 10 * jolt, 4 + 20 * jolt))}
        return crayfish_feet(pose, {leg: (-0.03 * jolt, 0, 0.0) for leg in CRAYFISH_REST})
    # Death: the claws flail, every leg curls in and it rolls onto its back, claws splayed; lies still.
    flail = math.sin(2 * math.pi * t / 4) * curve(t, (0, 0), (2, 1), (9, 1), (12, 0))
    curl = curve(t, (4, 0), (14, 1))
    flip = curve(t, (8, 0), (20, 1))
    settle = curve(t, (20, 0), (23, 1), (26, 0))
    roll = math.radians(180 * flip)
    splay = curl * (1 - 1.3 * math.sin(roll))  # the claws stay in while it rolls over them
    pose = {"Body": [("loc", (0, 0, 0.14 * math.sin(roll) - 0.04 * flip + 0.012 * settle)), (Y, 6 * flail), (X, 180 * flip)],
            "Tail1": [(Y, 6 * curl)], "Tail2": [(Y, 4 * curl)], "Tail3": [(Y, -4 * curl)], "Fan": [(Y, -12 * curl)],
            "AntennaL": [(Z, 20 * curl), (Y, 10 * flail)], "AntennaR": [(Z, -20 * curl), (Y, -10 * flail)],
            **crayfish_claws((20 * flail + 10 * (1 - flip), 30 * splay + 10 * flail, -20 * splay, 30 * curl), (-20 * flail + 10 * (1 - flip), 34 * splay - 10 * flail, -20 * splay, 34 * curl))}
    for leg, (d, *_rest) in CRAYFISH_REST.items():
        lift = d.cross(Vector((0, 0, 1))).to_tuple()  # positive about this axis raises the leg
        pose[f"Leg{leg}"] = [(lift, 15 * abs(flail) + 20 * curl - 30 * flip)]
        pose[f"Shin{leg}"] = [(lift, -60 * curl + 8 * settle)]
    return pose


# A bog toad: a broad, squat, warty amphibian with a throat pouch that pumps as it breathes and swells before it spits. Its
# four legs are solved to their hands and ankles each frame (the hind feet kept flat on the ground), and the pouch is the one
# scaled bone.
TOAD_PIVOT = Vector((-0.22, 0, 0.15))  # the Body bone's head
TOAD_SWELL = (0.6, 0.25, 1.6)  # how much of a swelling the pouch takes across, along and down


def toad_rest():
    """Front legs (Arm, Hand to the ground) and hind legs (Thigh, Shin to the ankle), each (direction, attachment, knee, end)."""
    front, hind = {}, {}
    for side, s in (("L", 1), ("R", -1)):
        front[f"F{side}"] = (Vector((-0.35, s * 0.94, 0)), Vector((0.1, s * 0.09, 0.12)), Vector((0.15, s * 0.12, 0.06)), Vector((0.19, s * 0.125, 0.0)))
        hind[f"H{side}"] = (Vector((0.9, s * 0.44, 0)), Vector((-0.14, s * 0.09, 0.12)), Vector((-0.02, s * 0.14, 0.09)), Vector((-0.17, s * 0.13, 0.025)))
    return front, hind


TOAD_FRONT, TOAD_HIND = toad_rest()


def build_toad(collection):
    bones = [("Body", tuple(TOAD_PIVOT), (0.12, 0, 0.19), None), ("Head", (0.12, 0, 0.19), (0.33, 0, 0.16), "Body"),
             ("Jaw", (0.12, 0, 0.13), (0.32, 0, 0.115), "Head"), ("Throat", (0.13, 0, 0.11), (0.25, 0, 0.09), "Jaw")]
    for leg, (_, attach, knee, end) in TOAD_FRONT.items():
        bones += [(f"Arm{leg}", tuple(attach), tuple(knee), "Body"), (f"Hand{leg}", tuple(knee), tuple(end), f"Arm{leg}")]
    for leg, (_, attach, knee, end) in TOAD_HIND.items():
        s = 1 if leg[1] == "L" else -1
        bones += [(f"Thigh{leg}", tuple(attach), tuple(knee), "Body"), (f"Shin{leg}", tuple(knee), tuple(end), f"Thigh{leg}"),
                  (f"Foot{leg}", tuple(end), (-0.05, s * 0.155, 0.0), f"Shin{leg}")]
    return baked("Toad", bones, collection, body, "bog-toad", TOAD_FRONT, TOAD_HIND)


def toad_solve(pose, front=None, hind=None):
    """Plant the hands and ankles at rest plus their offsets, the hind feet flat on the ground."""
    solve_feet(pose, front or {}, TOAD_FRONT, TOAD_PIVOT, ("Arm", "Hand"), lean=3.0)
    return solve_feet(pose, hind or {}, TOAD_HIND, TOAD_PIVOT, ("Thigh", "Shin"), flat="Foot", lean=3.0)


def toad_hop(p, height, reach=0.0):
    """One hop at phase ``p``: a crouch, the push off the hind legs, the flight and the landing on the forelegs. Returns
    the body's (x, z) and pitch, and the hands' and ankles' (x, z) offsets."""
    crouch = curve(p, (0, 0), (0.2, 1), (0.3, 1), (0.38, 0)) - 0.6 * curve(p, (0.72, 0), (0.8, 1), (0.95, 0))
    air = math.sin(math.pi * min(max((p - 0.3) / 0.45, 0.0), 1.0))
    z = -0.03 * crouch + height * air
    x = reach * curve(p, (0.3, 0), (0.75, 1)) - 0.015 * crouch
    pitch = -14 * curve(p, (0.25, 0), (0.38, 1), (0.55, 0)) + 5 * curve(p, (0.52, 0), (0.75, 1), (0.92, 0))
    takeoff, landing = curve(p, (0.32, 0), (0.42, 1)), curve(p, (0.68, 0), (0.75, 1))
    hands = (x * landing + (x + 0.06) * (1 - landing) * curve(p, (0.32, 0), (0.45, 1)), max(0.0, z - 0.005) * (1 - landing))
    ankles = (x * landing + (x - 0.1) * takeoff * (1 - landing), max(0.0, z + 0.02) * takeoff * (1 - landing))
    return (x, z), pitch, hands, ankles


def toad_pose(clip, u):
    pose = toad_clip(clip, u)
    pose.setdefault("Scale", {"Throat": 1.0})
    return pose


def toad_clip(clip, u):
    t = u * CLIP_FRAMES["bog-toad"][clip]
    if clip == "Idle":
        # Sits breathing, the throat pumping, and turns its head a little.
        look = curve(u, (0.5, 0), (0.6, 1), (0.8, 1), (0.9, 0))
        pose = {"Body": [("loc", (0, 0, 0.003 * wave(u, 3)))], "Head": [(Z, 10 * look), (Y, -3 * look)], "Scale": {"Throat": 1.0 + 0.2 * max(0.0, wave(u, 12)) ** 2}}
        return toad_solve(pose)
    if clip == "Walk":
        # A toad's crawl: diagonal pairs, the hind feet shoved back, the body swinging side to side.
        pose = {"Body": [("loc", (0, 0, 0.008 * abs(wave(u, 2)))), (Z, 5 * wave(u, 1)), (X, 3 * wave(u, 1, 0.25))], "Head": [(Z, -3 * wave(u, 1))],
                "Scale": {"Throat": 1.0 + 0.1 * max(0.0, wave(u, 4)) ** 2}}
        front, hind = {}, {}
        for leg, phase in (("FL", 0.0), ("HR", 0.0), ("FR", 0.5), ("HL", 0.5)):
            x, z = even_step(u + phase, 0.045, 0.035 if leg[0] == "F" else 0.03)
            (front if leg[0] == "F" else hind)[leg] = (x, 0, z)
        return toad_solve(pose, front, hind)
    if clip == "Eat":
        # Watches, then snaps at a fly on the ground and gulps it down, the eyes pressing in as it swallows.
        snap = curve(u, (0.3, 0), (0.36, 1), (0.42, 0))
        gulp = curve(u, (0.45, 0), (0.55, 1), (0.7, 0))
        pose = {"Body": [(Y, 4 * snap + 2 * gulp), ("loc", (0.03 * snap, 0, -0.005 * gulp))], "Head": [(Y, 6 * snap + 4 * gulp), (Z, 8 * curve(u, (0.1, 0), (0.25, 1), (0.85, 1), (1, 0)))],
                "Jaw": [(Y, 22 * curve(u, (0.3, 0), (0.34, 1), (0.38, 1), (0.42, 0)))], "Scale": {"Throat": 1.0 + 0.3 * gulp}}
        return toad_solve(pose)
    if clip == "Run":
        # Hops, one per loop, in place.
        (x, z), pitch, hands, ankles = toad_hop(u, 0.09)
        pose = {"Body": [("loc", (x, 0, z)), (Y, pitch)], "Head": [(Y, 0.4 * pitch)], "Scale": {"Throat": 1.0}}
        return toad_solve(pose, {leg: (hands[0], 0, hands[1]) for leg in TOAD_FRONT}, {leg: (ankles[0], 0, ankles[1]) for leg in TOAD_HIND})
    if clip == "Alert":
        # The defensive puff: it rises stiff-legged, tips forward to present the swollen glands behind its eyes, the throat
        # inflated, and sways side to side at the threat.
        up = curve(t, (0, 0), (5, 1), (19, 1), (24, 0))
        sway = wave(t / 24, 1.5) * up
        pose = {"Body": [("loc", (0.01 * up, 0, 0.04 * up)), (Y, 8 * up), (X, 8 * sway)], "Head": [(Y, 0), (Z, -8 * sway)],
                "Jaw": [(Y, 4 * up)], "Scale": {"Throat": 1.0 + 0.5 * up}}
        return toad_solve(pose)
    if clip == "Attack_A":
        # The spit: it sinks back on its haunches, head tipped up, the throat swelling, and drags its hands in under it; then the
        # hind legs throw the whole body forward over hands that slap down ahead, the jaw gaping wide as the glob leaves at
        # 13/24 and the throat empties. The body rides up over its hands with the recoil and the hands step back.
        draw = curve(t, (0, 0), (8, 1), (11, 1), (13, 0))
        spit = curve(t, (11, 0), (13, 1), (15, 0.9), (21, 0))
        recoil = curve(t, (13, 0), (15, 1), (18, 0))
        pump = 0.1 * max(0.0, math.sin(2 * math.pi * t / 3)) * curve(t, (2, 0), (4, 1), (9, 1), (11, 0))
        pose = {"Body": [("loc", (-0.05 * draw + 0.065 * spit - 0.02 * recoil, 0, -0.03 * draw + 0.022 * spit + 0.012 * recoil)), (Y, -9 * draw + spit - 4 * recoil)],
                "Head": [(Y, -17 * draw - 14 * spit)], "Jaw": [(Y, 6 * draw + 38 * curve(t, (11.5, 0), (13, 1), (15, 1), (18, 0)))],
                "Scale": {"Throat": 1.0 + 0.6 * draw + pump - 0.2 * curve(t, (12, 0), (13, 1), (16, 1), (20, 0))}}
        hands = {leg: stepping(t - lag, ((2, 5, -0.03, 0.02), (11, 13, 0.035, 0.035), (17, 20.5, 0, 0.03))) for leg, lag in (("FL", 0.0), ("FR", 0.5))}
        return toad_solve(pose, {leg: (x, 0, z) for leg, (x, z) in hands.items()})
    if clip == "Attack_B":
        # The hop-bite: a crouch, a short hop forward (the consumer moves the root from 6 to 14) and the jaw snapping on
        # the landing at 14/24, then it settles.
        p = min(t / 16, 1.0)
        (x, z), pitch, hands, ankles = toad_hop(p, 0.11)
        bite = curve(t, (10, 0), (12.5, 1), (13.5, 1), (14, 0))
        pose = {"Body": [("loc", (x, 0, z)), (Y, pitch + 3 * curve(t, (13, 0), (14, 1), (18, 0)))], "Head": [(Y, 0.4 * pitch - 16 * bite)],
                "Jaw": [(Y, 20 * bite)], "Scale": {"Throat": 1.0 + 0.15 * bite}}
        return toad_solve(pose, {leg: (hands[0], 0, hands[1]) for leg in TOAD_FRONT}, {leg: (ankles[0], 0, ankles[1]) for leg in TOAD_HIND})
    if clip == "Hit":
        jolt = curve(t, (0, 0), (2, 1), (8, 0))
        pose = {"Body": [("loc", (-0.04 * jolt, 0, 0.015 * jolt)), (Y, -10 * jolt), (X, 6 * jolt)], "Head": [(Y, -10 * jolt)], "Jaw": [(Y, 16 * jolt)],
                "Scale": {"Throat": 1.0 - 0.15 * jolt}}
        return toad_solve(pose)
    # Death: it puffs up, convulses, rolls belly-up and goes limp with its legs splayed.
    puff = curve(t, (0, 0), (4, 1), (12, 1), (18, 0.6))
    twitch = math.sin(2 * math.pi * t / 3) * curve(t, (2, 0), (4, 1), (9, 1), (12, 0))
    flip = curve(t, (9, 0), (21, 1))
    settle = curve(t, (21, 0), (24, 1), (27, 0))
    roll = math.radians(178 * flip)
    pose = {"Body": [("loc", (0, 0, 0.02 * math.sin(roll) + 0.03 * puff * (1 - flip) + 0.01 * settle)), (Y, 6 * twitch), (X, -178 * flip)],
            "Head": [(Y, -14 * flip)], "Jaw": [(Y, curve(t, (0, 0), (4, 20), (12, 8), (24, 14)))], "Scale": {"Throat": 1.0 + 0.4 * puff}}
    for leg in TOAD_FRONT:
        s = 1 if leg[1] == "L" else -1
        pose[f"Arm{leg}"] = [(X, s * (30 * flip + 10 * twitch))]
        pose[f"Hand{leg}"] = [(X, -s * 20 * flip)]
    for leg in TOAD_HIND:
        s = 1 if leg[1] == "L" else -1
        pose[f"Thigh{leg}"] = [(Z, -s * 50 * flip), (X, s * 20 * twitch)]
        pose[f"Shin{leg}"] = [(Z, s * 30 * flip)]
    return pose


# ---------------------------------------------------------------- cave bat (#784)

# A giant cave bat for the Greyfang Cave, life-size at scale 1: a small furred body with a broad chest, big ears and a
# snub, nose-leafed face, and two broad leather wings 1.3 m across when spread. Each wing is an arm, a forearm and three
# digits; its membrane is one sheet per panel (between the digits, from the fifth digit back to the ankle, in front of
# the elbow, and the tail membrane between the legs), every vertex weighted between the bones whose points it lies
# between, so the sheet stretches open and folds away with the wing. The origin is the bat's centre (the Body bone's
# head), not the ground under it, because the game moves it through the air: Perch hangs from a grip point
# ``gripHeight`` above the origin and the dead bat lies with the origin ``groundHeight`` above the ground (``flight``).
# The left wing's joints and digit tips at rest, spread flat (x forward, y out, z up); the right wing mirrors it.
BAT_WING = {"shoulder": Vector((0.035, 0.045, 0.012)), "elbow": Vector((-0.005, 0.175, 0.012)), "wrist": Vector((0.05, 0.37, 0.012)),
            "Dig3": Vector((0.0, 0.66, 0.012)), "Dig4": Vector((-0.17, 0.56, 0.012)), "Dig5": Vector((-0.2, 0.4, 0.012))}
BAT_HIP, BAT_ANKLE = Vector((-0.07, 0.03, -0.01)), Vector((-0.15, 0.075, -0.012))
BAT_TAIL = (Vector((-0.085, 0, -0.008)), Vector((-0.2, 0, -0.012)))
BAT_DIGITS = ("Dig3", "Dig4", "Dig5")
BAT_DEATH_LAND = 14  # the frame the falling dead bat reaches the ground
# The left wing folded (fold 1), per bone its direction in the body's axes, with the membrane's outer face turned out
# against the flank: the arm back and down from the shoulder, the forearm forward along the side to the wrist beside the
# head, and the digits laid back along the forearm, a little fanned.
BAT_FOLDED = {"Arm": Vector((-0.82, 0.12, -0.56)), "Fore": Vector((0.97, 0.05, 0.22)), "Dig3": Vector((-0.985, 0.03, -0.17)),
              "Dig4": Vector((-0.99, 0.05, -0.1)), "Dig5": Vector((-0.99, 0.07, -0.03))}


def bat_fold_rotations():
    """Each wing bone's own rotation (in its parent's rest axes, as key_pose takes it) from spread flat to folded."""
    def frame(direction, normal):
        x = direction.normalized()
        z = (normal - x * normal.dot(x)).normalized()
        return Matrix((x, z.cross(x), z)).transposed()

    w, out = BAT_WING, {}
    rest = {"Arm": w["elbow"] - w["shoulder"], "Fore": w["wrist"] - w["elbow"], **{d: w[d] - w["wrist"] for d in BAT_DIGITS}}
    world = {}
    for bone, parent in (("Arm", None), ("Fore", "Arm"), *((d, "Fore") for d in BAT_DIGITS)):
        world[bone] = (frame(BAT_FOLDED[bone], Vector((0, 1, 0))) @ frame(rest[bone], Vector((0, 0, 1))).transposed()).to_quaternion()
        out[bone] = (world[parent].inverted() @ world[bone]) if parent else world[bone]
    return out


BAT_FOLD = bat_fold_rotations()


def bat_mirror(p, s):
    return Vector((p.x, s * p.y, p.z))


def build_bat(collection):
    w = BAT_WING
    bones = [("Body", (0, 0, 0), (0.08, 0, 0), None), ("Head", (0.07, 0, 0.005), (0.15, 0, 0.0), "Body"),
             ("Jaw", (0.115, 0, -0.012), (0.155, 0, -0.02), "Head"), ("Tail", tuple(BAT_TAIL[0]), tuple(BAT_TAIL[1]), "Body")]
    for side, s in (("L", 1), ("R", -1)):
        m = lambda p: tuple(bat_mirror(p, s))
        bones += [(f"Ear{side}", (0.095, s * 0.025, 0.035), (0.09, s * 0.04, 0.1), "Head"),
                  (f"Arm{side}", m(w["shoulder"]), m(w["elbow"]), "Body"), (f"Fore{side}", m(w["elbow"]), m(w["wrist"]), f"Arm{side}"),
                  *((f"{d}{side}", m(w["wrist"]), m(w[d]), f"Fore{side}") for d in BAT_DIGITS),
                  (f"Leg{side}", m(BAT_HIP), m(BAT_ANKLE), "Body"),
                  *((f"Mem{k}{side}", tuple(bat_plagio(bat_anchors(s), u, v)), tuple(bat_plagio(bat_anchors(s), u, v) + Vector((0.02, 0, 0))), "Body")
                    for k, u, v in BAT_MEMBRANE)]
    return baked("Bat", bones, collection, body, "cave-bat", BAT_WING, BAT_HIP, BAT_ANKLE, BAT_TAIL, {side: bat_membrane(side, s) for side, s in (("L", 1), ("R", -1))})


def bat_polyline(points, u):
    """The point a fraction ``u`` along ``points`` by length, and the index of its segment."""
    lengths = [(b - a).length for a, b in zip(points, points[1:])]
    target = u * sum(lengths)
    for i, length in enumerate(lengths):
        if target <= length or i == len(lengths) - 1:
            return points[i].lerp(points[i + 1], min(target / length, 1.0)), i
        target -= length


def bat_anchors(s, rotations=None):
    """The points one side's plagiopatagium hangs from, in the body's axes: shoulder, elbow, wrist, the fifth digit's tip
    and the ankle, at rest or turned by ``rotations`` (bone -> its rotation in the body's axes, from ``bat_wing_fk``)."""
    w, m = BAT_WING, lambda p: bat_mirror(p, s)
    if rotations is None:
        return {"shoulder": m(w["shoulder"]), "elbow": m(w["elbow"]), "wrist": m(w["wrist"]), "tip": m(w["Dig5"]), "ankle": m(BAT_ANKLE)}
    elbow = m(w["shoulder"]) + rotations["Arm"] @ (m(w["elbow"]) - m(w["shoulder"]))
    wrist = elbow + rotations["Fore"] @ (m(w["wrist"]) - m(w["elbow"]))
    return {"shoulder": m(w["shoulder"]), "elbow": elbow, "wrist": wrist, "tip": wrist + rotations["Dig5"] @ (m(w["Dig5"]) - m(w["wrist"])),
            "ankle": m(BAT_HIP) + rotations["Leg"] @ (m(BAT_ANKLE) - m(BAT_HIP))}


def bat_plagio(anchors, u, v):
    """A point of the plagiopatagium: ``u`` along the arm and forearm (and along the trailing edge from the ankle to the
    fifth digit's tip, which sags inward), ``v`` back from the leading edge to the trailing edge. The sag shrinks with
    the chord as the wing folds."""
    lead = bat_polyline([anchors["shoulder"], anchors["elbow"], anchors["wrist"]], u)[0]
    line = anchors["ankle"].lerp(anchors["tip"], u)
    rest = bat_anchors(1)
    chord = (lead - line).length / max((bat_polyline([rest["shoulder"], rest["elbow"], rest["wrist"]], u)[0] - rest["ankle"].lerp(rest["tip"], u)).length, 1e-6)
    inward = (lead - line).normalized() if (lead - line).length > 1e-6 else Vector()
    return lead.lerp(line + inward * 0.055 * math.sin(math.pi * u) * min(chord, 1.0), v)


# The plagiopatagium's helper bones per side, where they sit in it (u, v); each is posed every frame to follow the wing.
BAT_MEMBRANE = ((1, 1 / 3, 0.5), (2, 2 / 3, 0.5), (3, 1 / 3, 1.0), (4, 2 / 3, 1.0))


def bat_wing_fk(pose, side):
    """Each wing bone's and the leg's rotation in the body's axes, chained from ``pose`` as key_pose turns them."""
    def turn(items):
        q = Quaternion()
        for axis, degrees in items:
            q = Quaternion(Vector(axis), math.radians(degrees)) @ q
        return q

    arm = turn(pose[f"Arm{side}"])
    fore = arm @ turn(pose[f"Fore{side}"])
    return {"Arm": arm, "Fore": fore, "Dig5": fore @ turn(pose[f"Dig5{side}"]), "Leg": turn(pose[f"Leg{side}"])}


def bat_membrane(side, s):
    """One side's wing and tail membranes at rest: per panel a grid of (position, bone weights) over (u, v) in the unit square.
    Panels that meet share the points along their border, so the body recipe welds them into one sheet."""
    w, m = BAT_WING, lambda p: bat_mirror(p, s)
    lead = [m(w["shoulder"]), m(w["elbow"]), m(w["wrist"])]
    lead_bone = lambda u: f"Arm{side}" if bat_polyline(lead, u)[1] == 0 else f"Fore{side}"
    wrist, hip, ankle = m(w["wrist"]), m(BAT_HIP), m(BAT_ANKLE)
    elbow = (lead[1] - lead[0]).length / ((lead[1] - lead[0]).length + (lead[2] - lead[1]).length)
    along, down = (0.0, elbow / 2, elbow, (2 * elbow + 1) / 3, (elbow + 2) / 3, 1.0), (0.0, 0.25, 0.5, 0.75, 1.0)
    sheet = lambda place, weigh, us, vs: [[(place(u, v), {bone: share for bone, share in weigh(u, v).items() if share > 1e-4}) for v in vs] for u in us]

    def mix(*pairs):
        out = {}
        for weight, weights in pairs:
            for bone, share in weights.items():
                out[bone] = out.get(bone, 0.0) + weight * share
        return out

    # The chiropatagium between the digits, fanned from the wrist, its trailing edge scalloped between the tips.
    panels = []
    for a, b, sag in (("Dig3", "Dig4", 0.22), ("Dig4", "Dig5", 0.16)):
        ta, tb = m(w[a]), m(w[b])
        panels.append(sheet(lambda u, v: wrist + (ta.lerp(tb, v) - wrist) * u * (1 - sag * math.sin(math.pi * v)), lambda u, v: {f"{a}{side}": 1 - v, f"{b}{side}": v}, down, down))
    # The plagiopatagium, from the arm and forearm back to the trailing edge between the ankle and the fifth digit
    # (``bat_plagio``). Its leading edge rides the arm and forearm, its outer column the fifth digit, its inner one the flank
    # and ankle; inside, the weights blend over a lattice of helper bones (``BAT_MEMBRANE``) that follow the posed bones, so
    # the sheet folds with the wing instead of swinging rigidly with the arm or the leg.
    rest = bat_anchors(s)
    columns = {0.5: ["Body", *(f"Mem{k}{side}" for k in (1, 2)), f"Dig5{side}"], 1.0: [f"Leg{side}", *(f"Mem{k}{side}" for k in (3, 4)), f"Dig5{side}"]}

    def row(v, u):
        bones = columns[v]
        x = u * (len(bones) - 1)
        i = min(int(x), len(bones) - 2)
        return mix((1 - (x - i), {bones[i]: 1.0}), (x - i, {bones[i + 1]: 1.0}))

    def weigh(u, v):
        if v <= 0.5:
            return mix((1 - v / 0.5, {lead_bone(u): 1.0}), (v / 0.5, row(0.5, u)))
        return mix((1 - (v - 0.5) / 0.5, row(0.5, u)), ((v - 0.5) / 0.5, row(1.0, u)))
    panels.append(sheet(lambda u, v: bat_plagio(rest, u, v), weigh, along, down))
    # The skin between that inner column and the flank, down to the hip.
    panels.append(sheet(lambda u, v: bat_plagio(rest, 0.0, v).lerp(lead[0].lerp(hip, v) - Vector((0, s * 0.015 * math.sin(math.pi * v), 0)), u),
                        lambda u, v: mix((1 - u, weigh(0.0, v)), (u, {"Body": 1 - v, f"Leg{side}": v})), (0.0, 1.0), down))
    # The propatagium in front of the elbow, from the shoulder straight to the wrist.
    panels.append(sheet(lambda u, v: lead[0].lerp(wrist, u).lerp(bat_polyline(lead, u)[0], v) + Vector((0.012 * math.sin(math.pi * u) * (1 - v), 0, 0)),
                        lambda u, v: mix((1 - v, {f"Arm{side}": 1 - u, f"Fore{side}": u}), (v, {lead_bone(u): 1.0})), along, (0.0, 1.0)))
    # The tail membrane, from the leg to the tail, its trailing edge scalloped forward.
    panels.append(sheet(lambda u, v: hip.lerp(ankle, u).lerp(BAT_TAIL[0].lerp(BAT_TAIL[1], u), v) + Vector((0.025 * u * math.sin(math.pi * v), 0, 0)),
                        lambda u, v: {f"Leg{side}": 1 - v, "Tail": v}, (0.0, 0.5, 1.0), (0.0, 0.5, 1.0)))
    return panels


# A pose state: the body's offset (x, z) and turns (pitch nose-down, roll left wing up, yaw), the head's pitch, yaw and
# tilt, the jaw's gape, the ears laid back, each wing's raise, sweep back, twist and fold, the legs' swing (feet up +) and
# spread, and the tail. Clips blend between states.
BAT_NEUTRAL = {"x": 0.0, "z": 0.0, "pitch": 0.0, "roll": 0.0, "yaw": 0.0, "head": 0.0, "look": 0.0, "tilt": 0.0, "jaw": 0.0, "ears": 0.0,
               **{f"{key}{side}": 0.0 for key in ("raise", "back", "twist", "fold") for side in "LR"}, "legs": 0.0, "spread": 0.0, "tail": 0.0}


def bat_state(base=None, **changes):
    state = dict(base or BAT_NEUTRAL)
    for key, value in changes.items():
        if key in ("raise", "back", "twist", "fold"):
            state[f"{key}L"] = state[f"{key}R"] = value
        else:
            state[key] = value
    return state


def bat_mix(a, b, s):
    return {key: a[key] + (b[key] - a[key]) * s for key in a}


def bat_fly(p, amplitude=50.0, base=10.0, flex=0.38):
    """The flight wingbeat at phase ``p`` (0 at the top of the upstroke): the extended wings sweep down and forward, then
    flex at the elbow and wrist and rise up and back; the body lifts on each downstroke."""
    a = 2 * math.pi * p
    return bat_state(z=-0.02 * math.cos(a), pitch=-3 * math.sin(a), head=3 * math.sin(a), ears=25, legs=10 + 6 * math.sin(a + 1),
                     tail=5 * math.sin(a + 1), **{"raise": base + amplitude * math.cos(a), "back": 4 - 8 * math.sin(a), "twist": 8 * math.sin(a),
                                                  "fold": 0.05 + flex * (0.5 + 0.5 * math.sin(a - math.pi))})


def bat_perch(u):
    """Hanging head down from its feet, wings folded and wrapped round the body, the tail tucked under; the head lifted to
    look out, the ears flicking, and once a loop the left wing half opens in a stretch."""
    stretch = curve(u, (0.5, 0), (0.58, 1), (0.66, 1), (0.74, 0))
    state = bat_state(pitch=90, roll=2 * wave(u, 1), z=0.002 * wave(u, 4), head=62 + 4 * wave(u, 2), tilt=24 * wave(u, 1, 0.1),
                      ears=8 * max(0.0, wave(u, 3, 0.2)) ** 4, fold=1.0, legs=0, spread=14, tail=-80)
    state.update(raiseL=-25 + 30 * stretch, foldL=1 - 0.5 * stretch, backL=-15 * stretch, raiseR=-25)
    return state


def bat_assemble(state):
    q = state
    pose = {"Body": [("loc", (q["x"], 0, q["z"])), (X, q["roll"]), (Y, q["pitch"]), (Z, q["yaw"])],
            "Head": [(Z, q["look"]), (Y, q["head"]), (X, q["tilt"])], "Jaw": [(Y, q["jaw"])], "Tail": [(Y, q["tail"])]}
    for side, s in (("L", 1), ("R", -1)):
        folds = {}
        for bone, rotation in BAT_FOLD.items():
            # Part of the way to folded; the right wing's rotation mirrored across the body's midplane.
            axis, angle = Quaternion().slerp(rotation, q[f"fold{side}"]).to_axis_angle()
            folds[bone] = (tuple(axis) if s > 0 else (-axis.x, axis.y, -axis.z), math.degrees(angle))
        pose[f"Ear{side}"] = [(Y, -q["ears"])]
        pose[f"Arm{side}"] = [folds["Arm"], (Y, q[f"twist{side}"]), (Z, s * q[f"back{side}"]), (X, s * q[f"raise{side}"])]
        for bone in ("Fore", *BAT_DIGITS):
            pose[f"{bone}{side}"] = [folds[bone]]
        pose[f"Leg{side}"] = [(Z, -s * q["spread"]), (Y, q["legs"])]
        # The plagiopatagium's helpers sit where the posed wing puts their spot of the sheet, turned between the bones round it.
        turns, rest = bat_wing_fk(pose, side), bat_anchors(s)
        posed = bat_anchors(s, turns)
        for k, u, v in BAT_MEMBRANE:
            lead = turns["Arm"] if bat_polyline([rest["shoulder"], rest["elbow"], rest["wrist"]], u)[1] == 0 else turns["Fore"]
            axis, angle = lead.slerp(turns["Leg"].slerp(turns["Dig5"], u), v).to_axis_angle()
            pose[f"Mem{k}{side}"] = [("loc", tuple(bat_plagio(posed, u, v) - bat_plagio(rest, u, v))), (tuple(axis), math.degrees(angle))]
    return pose


def bat_pose(clip, u):
    return bat_assemble(bat_clip(clip, u))


def bat_clip(clip, u):
    t = u * CLIP_FRAMES["cave-bat"][clip]
    if clip == "Perch":
        return bat_perch(u)
    if clip == "Fly":
        return bat_fly(u)
    if clip == "Idle":
        # Hovering on the spot: body tipped up, the wings sculling forward and back, the head level and looking round.
        state = bat_fly(2 * u, amplitude=38, base=14, flex=0.3)
        a = 2 * math.pi * 2 * u
        state.update(pitch=-35 - 3 * math.sin(a), head=30 + 3 * math.sin(a), look=25 * wave(u, 1), legs=-25, backL=4 - 22 * math.sin(a), backR=4 - 22 * math.sin(a))
        return state
    if clip == "Launch":
        # Lets go: the head comes up, the feet release and it drops head first, the wings snap open as it swings out of
        # the drop into level flight with one hard downstroke, then rises into the flight wingbeat's first pose.
        start, end = bat_perch(0.0), bat_fly(0.0)
        state = bat_mix(start, end, curve(t, (2, 0), (12, 1)))
        state["pitch"] = 90 * (1 - curve(t, (3, 0), (10, 1))) - 12 * curve(t, (7, 0), (10, 1), (14, 0))
        state["head"] = curve(t, (0, 62), (4, 20), (10, -10), (16, end["head"]))
        open_ = curve(t, (3, 0), (6, 1))
        stroke = curve(t, (3, 0), (6, 60), (10, -45), (16, end["raiseL"]))
        for side in "LR":
            state[f"fold{side}"] = curve(t, (0, 1.0), (3, 0.9), (6, 0.04), (10, 0.06), (16, end["foldL"]))
            state[f"raise{side}"] = start[f"raise{side}"] + (stroke - start[f"raise{side}"]) * open_
            state[f"back{side}"] = curve(t, (3, 0), (6, -10), (10, -12), (16, end["backL"]))
        return state
    if clip == "Land":
        # Flares nose-up, brakes with the wings thrown forward, swings its feet up to the roost in a backward half
        # cartwheel and folds its wings round itself, hanging.
        start, end = bat_fly(0.0), bat_perch(0.0)
        state = bat_mix(start, end, curve(t, (6, 0), (16, 1)))
        state["pitch"] = curve(t, (0, 0), (5, -95), (11, -270), (16, -270))
        state["head"] = curve(t, (0, start["head"]), (5, 40), (11, 70), (16, end["head"]))
        for side in "LR":
            state[f"raise{side}"] = curve(t, (0, start[f"raise{side}"]), (3, 45), (6, -20), (9, 30), (12, -10), (16, end[f"raise{side}"]))
            state[f"back{side}"] = curve(t, (0, start[f"back{side}"]), (4, -28), (8, -10), (12, 0), (16, end[f"back{side}"]))
            state[f"fold{side}"] = curve(t, (0, start[f"fold{side}"]), (3, 0.06), (8, 0.15), (12, 0.75), (16, 1.0))
        state["legs"] = curve(t, (0, start["legs"]), (6, 20), (11, 0), (16, end["legs"]))
        return state
    if clip == "Dive_Windup":
        # The telegraph: one big flaring stroke up into an upright hover facing the target, the wings spread wide and
        # forward round it, the ears pinned and the jaw gaping in a trembling hiss; then it tips nose-down and half-folds
        # the wings back, loaded.
        fly = bat_fly(0.0)
        flare = bat_state(fly, pitch=-48, head=44, jaw=50, ears=45, legs=-30, z=0.04, **{"raise": 36, "back": -24, "twist": -15, "fold": 0.0})
        cocked = bat_dive_states()[0]
        state = bat_mix(fly, flare, curve(t, (0, 0), (3, 1)))
        state = bat_mix(state, cocked, curve(t, (8, 0), (12, 1)))
        tremble = math.sin(2 * math.pi * t / 2) * curve(t, (2, 0), (3, 1), (8, 1), (9, 0))
        for side in "LR":
            state[f"raise{side}"] += 5 * tremble
        state["jaw"] += 8 * tremble
        state["look"] = 6 * tremble
        return state
    if clip == "Dive_Contact":
        # The stoop: one hard downstroke drives it off, then the wings sweep back tight and the head stretches out as it
        # plunges, steepening; at 8/12 the wings fling open forward round the target, the body pitches up and the feet
        # rake forward as the jaw snaps shut; then one braking downstroke.
        cocked, plunge, strike, brake = bat_dive_states()
        state = bat_mix(cocked, plunge, curve(t, (0, 0), (5, 1)))
        state = bat_mix(state, strike, curve(t, (6.5, 0), (8, 1)))
        state = bat_mix(state, brake, curve(t, (8, 0), (12, 1)))
        state["jaw"] = curve(t, (0, 30), (4, 40), (7, 50), (8, 0), (9.5, 0), (12, 12))
        state["pitch"] += curve(t, (2, 0), (5, 0), (6.5, 8), (8, 0))
        for side in "LR":
            state[f"raise{side}"] += curve(t, (0, 0), (2, -40), (4, 0)) + 3 * math.sin(2 * math.pi * t / 2) * curve(t, (3, 0), (4, 1), (6, 1), (6.5, 0))
            state[f"fold{side}"] += curve(t, (0, 0), (2, -0.4), (4, 0))
        return state
    if clip == "Dive_Recover":
        # Exposed: two heavy, labouring wingbeats, sinking on the first, shaking its head after the bite, before it
        # climbs back into the flight wingbeat.
        brake = bat_dive_states()[3]
        settle = curve(t, (12, 0), (20, 1))
        flap = bat_fly(0.5 + 1.5 * t / 20, amplitude=62 - 12 * settle, flex=0.55 - 0.17 * settle)
        # Nose-up and stalling at first, levelling into the wingbeat's own pitch by the end.
        flap["pitch"] = curve(t, (0, -35), (4, -24), (14, -8), (20, 0)) + flap["pitch"] * settle
        state = bat_mix(brake, flap, curve(t, (0, 0), (4, 1)))
        state["z"] += -0.06 * curve(t, (0, 0), (6, 1), (14, 0.5), (20, 0))
        state["look"] = 22 * math.sin(2 * math.pi * t / 3) * curve(t, (1, 0), (2, 1), (8, 1), (10, 0))
        state["jaw"] = curve(t, (0, 12), (4, 22), (9, 0))
        state["ears"] = curve(t, (0, 50), (12, 25))
        return state
    if clip == "Hit":
        jolt = curve(t, (0, 0), (2, 1), (8, 0))
        state = bat_mix(bat_fly(0.0), bat_state(bat_fly(0.0), pitch=-20, roll=25, head=-20, look=15, jaw=35, ears=45, x=-0.04, z=0.03,
                                                **{"raise": 70, "fold": 0.45, "back": 10}), jolt)
        state["raiseR"] -= 20 * jolt
        return state
    # Death: a jolt and a shriek, the wings crumple and flail as it tumbles over once, then it lands belly-down with the
    # wings spread askew, bounces, a last twitch of the left wing, and lies still.
    fall, land = curve(t, (3, 0), (BAT_DEATH_LAND, 1)), curve(t, (BAT_DEATH_LAND - 2, 0), (BAT_DEATH_LAND + 2, 1))
    jolt = bat_state(bat_fly(0.0), pitch=-20, roll=-20, head=-25, jaw=55, ears=45, **{"raise": 75, "fold": 0.35})
    tumble = bat_state(pitch=25, head=-10, jaw=40, ears=40, legs=-30, raiseL=55, foldL=0.75, raiseR=-15, foldR=0.4, backL=20, backR=10)
    dead = bat_state(head=22, look=28, jaw=18, ears=30, legs=-15, spread=10, z=0.0, raiseL=10, foldL=0.22, backL=12, raiseR=34, foldR=0.4,
                     backR=25, twistL=8, twistR=24)
    state = bat_mix(bat_fly(0.0), jolt, curve(t, (0, 0), (3, 1)))
    state = bat_mix(state, tumble, curve(t, (3, 0), (6, 1)))
    state = bat_mix(state, dead, land)
    state["roll"] = 380 * fall - 20 * curve(t, (13, 0), (16, 1))
    state["raiseR"] += 25 * math.sin(2 * math.pi * t / 5) * curve(t, (4, 0), (6, 1), (11, 1), (13, 0))
    state["z"] += 0.015 * curve(t, (14, 0), (16, 1), (19, 0))
    state["raiseL"] += 7 * math.sin(2 * math.pi * (t - 20) / 4) * curve(t, (20, 0), (21, 1), (23, 1), (24, 0))
    return state


def bat_dive_states():
    """Dive_Contact's key states: cocked (Dive_Windup's end), the plunge, the strike at the contact and the brake."""
    fly = bat_fly(0.0)
    cocked = bat_state(fly, pitch=25, head=0, jaw=30, ears=55, legs=-40, z=0.0, **{"raise": 38, "back": 32, "twist": 10, "fold": 0.5})
    plunge = bat_state(fly, pitch=40, head=-8, jaw=40, ears=60, legs=-40, z=0.0, **{"raise": 20, "back": 50, "twist": 4, "fold": 0.68})
    strike = bat_state(fly, pitch=-35, head=35, jaw=0, ears=50, legs=-140, z=0.03, **{"raise": 8, "back": -35, "twist": -15, "fold": 0.0})
    brake = bat_state(fly, pitch=-35, head=25, jaw=12, ears=50, legs=-80, z=0.05, **{"raise": -40, "back": -20, "twist": -5, "fold": 0.05})
    return cocked, plunge, strike, brake


# Per bird: wingbeat degrees, walk style ("hop" or "step"), how far the neck dips to feed.
BIRD_MOTION = {"crow": (55, "step", 70), "songbird": (60, "hop", 60), "duck": (50, "step", 55), "heron": (40, "step", 60)}


def bird_pose(animal, clip, u):
    flap, gait, dip = BIRD_MOTION[animal]
    if clip == "Idle":
        look = 35 * wave(u, 1) if (u % 0.5) < 0.38 else 0
        return {"Body": [("loc", (0, 0, 0.002 * wave(u, 2)))], "Neck": [(Z, look), (Y, 5 * wave(u, 3))], "Head": [(Y, 6 * wave(u, 2, 0.2))],
                "Tail": [(Y, 6 * wave(u, 4))], "WingL": [(X, 2 * wave(u, 2))], "WingR": [(X, -2 * wave(u, 2))]}
    if clip == "Walk":
        if gait == "hop":
            lift = max(0.0, wave(u, 1))
            return {"Body": [("loc", (0, 0, 0.03 * lift))], "Neck": [(Y, 8 * wave(u, 1, 0.2))], "Tail": [(Y, -12 * lift)],
                    "LegL": [(Y, 25 * lift)], "LegR": [(Y, 25 * lift)]}
        return {"Body": [("loc", (0, 0, 0.004 * abs(wave(u, 1)))), (X, 5 * wave(u, 1))], "Neck": [(Y, 10 * wave(u, 2))],
                "Head": [(Y, -6 * wave(u, 2))], "LegL": [(Y, -26 * wave(u, 1))], "LegR": [(Y, 26 * wave(u, 1))],
                "Tail": [(Z, 8 * wave(u, 1))]}
    if clip == "Eat":
        peck = max(0.0, wave(u, 2)) ** 2
        return {"Body": [(Y, 22 + 5 * peck)], "Neck": [(Y, dip * 0.55 + dip * 0.45 * peck)], "Head": [(Y, 15 * peck)], "Tail": [(Y, -14)],
                "LegL": [(Y, -14)], "LegR": [(Y, -14)]}
    # Fly: wings unrolled flat and swept out, beating; legs tucked back; the body rises and falls against each stroke.
    beat = wave(u, 1)
    pose = {"Body": [("loc", (0, 0, -0.01 * beat))], "Neck": [(Y, -25 if animal == "heron" else 8)], "Tail": [(Y, -6 * beat)],
            "LegL": [(Y, 80)], "LegR": [(Y, 80)]}
    for s, wing in ((1, "WingL"), (-1, "WingR")):
        pose[wing] = [(Y, -math.degrees(BIRD_SPECS[animal]["body"][2])), (X, s * 34), (Z, -s * 88), (X, s * flap * beat)]
    return pose


CLIP_FRAMES = {
    "rabbit": {"Idle": 72, "Walk": 14, "Eat": 48},
    "crow": {"Idle": 72, "Walk": 16, "Eat": 48, "Fly": 16}, "songbird": {"Idle": 48, "Walk": 10, "Eat": 32, "Fly": 8},
    "duck": {"Idle": 72, "Walk": 18, "Eat": 56, "Fly": 10}, "heron": {"Idle": 96, "Walk": 36, "Eat": 64, "Fly": 28},
    "spider": {"Idle": 48, "Walk": 12, "Eat": 48, "Run": 10, "Attack_A": 18, "Attack_B": 24, "Hit": 8, "Death": 28, "Alert": 20, **reaction_frames("spider")},
    "marsh-lurker": {"Idle": 72, "Walk": 24, "Eat": 48, "Run": 14, "Attack_A": 18, "Attack_B": 26, "Hit": 8, "Death": 30, "Alert": 20, **reaction_frames("marsh-lurker")},
    "marsh-adder": {"Idle_Coil_Loop": 96, "Slither_Loop": 24, "Warn_Hiss_Loop": 32, "Strike": 10, "Strike_Recover": 20, "Hit": 8, "Death": 30},
    "river-crayfish": {"Idle": 48, "Walk": 24, "Eat": 48, "Run": 12, "Attack_A": 30, "Attack_B": 24, "Hit": 8, "Death": 30, "Alert": 24},
    "bog-toad": {"Idle": 72, "Walk": 28, "Eat": 48, "Run": 14, "Attack_A": 24, "Attack_B": 24, "Hit": 8, "Death": 30, "Alert": 24},
    "cave-bat": {"Perch": 96, "Launch": 16, "Idle": 24, "Fly": 10, "Dive_Windup": 12, "Dive_Contact": 12, "Dive_Recover": 20, "Land": 16,
                 "Hit": 8, "Death": 30},
}


# Clips in which a baked beast leaves its feet, and the frames (from, fully, until, over) it lies on the ground (#968):
# its body is lifted out of the ground wherever it would sink in and let down onto it while it lies there.
FALLS = {
    "spider": {"Death": (12, 20, 28, 28), "hit_knockback": (6, 10, 14, 17)},
    "marsh-lurker": {"Death": (12, 20, 30, 30), "hit_knockback": (6, 9, 14, 17)},
    "river-crayfish": {"Death": (12, 20, 30, 30)},
    "bog-toad": {"Death": (12, 21, 30, 30)},
}


def lowest_point(mesh):
    """The height of ``mesh``'s lowest posed vertex over its rig's origin."""
    bpy.context.view_layer.update()
    evaluated = mesh.evaluated_get(bpy.context.evaluated_depsgraph_get())
    data = evaluated.to_mesh()
    lowest = min(v.co.z for v in data.vertices)
    evaluated.to_mesh_clear()
    return lowest


def fall_height(lowest, fall, t):
    """How far to raise a body ``lowest`` metres over the ground so that it clears it, or lies on it where ``fall`` says it
    is down."""
    start, down, until, end = fall
    lying = curve(t, (start, 0), (down, 1)) if until == end else curve(t, (start, 0), (down, 1), (until, 1), (end, 0))
    return max(0.0, -lowest) + lying * min(0.0, -lowest)


def build_authored(animal, collection, source_path=None):
    if animal in BIRDS:
        armature, mesh = build_bird(animal, collection)
        pose_of = lambda clip, u: bird_pose(animal, clip, u)
    else:
        armature, mesh = {"rabbit": build_rabbit, "spider": build_spider, "marsh-lurker": build_lurker,
                          "marsh-adder": build_adder,
                          "river-crayfish": build_crayfish, "bog-toad": build_toad, "cave-bat": build_bat}[animal](collection, *([source_path] if animal in SOURCED else []))
        pose_of = {"rabbit": rabbit_pose, "spider": spider_pose, "marsh-lurker": lurker_pose,
                   "marsh-adder": adder_pose,
                   "river-crayfish": crayfish_pose, "bog-toad": toad_pose, "cave-bat": bat_pose}[animal]
    actions = {}
    for clip, count in CLIP_FRAMES[animal].items():
        action = bpy.data.actions.new(clip)
        slot_for(armature, action)
        # The baked beasts key every frame: their planted feet and the adder's path-following body are solved per frame, and
        # the bat beats its wings fast.
        every = count <= 16 or clip in ONE_SHOT or animal in (*SCULPTED, *BODIED)
        fall = FALLS.get(animal, {}).get(clip)
        for frame in range(0, count + 1, 1 if every else 2):
            pose = pose_of(clip, frame / count)
            key_pose(armature, frame, pose)
            if animal in FALLS and clip == "Idle" and frame == 0:
                ground = lowest_point(mesh)  # where ``prepare`` puts the ground: under the first idle frame
            if fall:
                pose["Body"].append(("loc", (0, 0, fall_height(lowest_point(mesh) - ground, fall, frame))))
                key_pose(armature, frame, pose)
            # The toad's throat pouch swells by scale (#783); key_pose skips the "Scale" entry, which names no bone.
            for bone, size in pose.get("Scale", {}).items():
                armature.pose.bones[bone].scale = [1 + (size - 1) * share for share in TOAD_SWELL]
                armature.pose.bones[bone].keyframe_insert("scale", frame=frame)
        actions[clip] = action
    for action in actions.values():
        for fcurve in getattr(action, "fcurves", ()):
            for point in fcurve.keyframe_points:
                point.interpolation = "LINEAR"
    return armature, [mesh], actions


# ---------------------------------------------------------------- organic surface (#782, #779)

# Material -> (detail, metres per texture repeat, roughness); detail None keeps a plain colour. Every animal lists every
# material and every material ships nonmetallic: the Quaternius GLBs author metallic 0.4 and roughness 0.415, which a PBR
# renderer draws as dull metal. Each detailed material multiplies its colour by a small tileable greyscale detail texture
# (glTF baseColorTexture times baseColorFactor), so coats read as hair or wool and the birds as feathers at the game camera
# rather than smooth plastic or metal. The BAKED animals (#968, #1299) are not here: they carry their own atlas. The textures
# are shared by kind, so the bundle carries each once.
EYE = (None, 0, 0.3)
COAT = lambda tile=0.3, roughness=0.9: ("hair", tile, roughness)
FEATHERS = lambda palette, animal: {f"{animal.capitalize()}-{key}": (("feather", 0.05 if animal == "songbird" else 0.1, 0.9) if key not in ("beak", "leg", "eye")
                                                                       else EYE if key == "eye" else ("skin", 0.04, 0.7) if key == "leg" else (None, 0, 0.55))
                                    for key in palette}
ORGANIC = {
    "stag": {"Material.002": COAT(), "Material.003": COAT(), "Material.010": COAT(), "Material.001": ("antler", 0.2, 0.7), "Material.011": EYE},
    "fox": {"Main": COAT(0.16), "Main_Light": COAT(0.16), "Grey": COAT(0.16), "Black": COAT(0.16), "Eyes": EYE},
    "wolf": {"Main": COAT(0.22), "Main_Light": COAT(0.22), "Eyes_Black": EYE, "Nose": (None, 0, 0.5)},
    "rat": {"Grey": COAT(0.1), "Pink": ("skin", 0.06, 0.7)},
    "rabbit": {"Rabbit-fur": COAT(0.1), "Rabbit-pale": COAT(0.1), "Rabbit-pink": ("skin", 0.06, 0.7), "Rabbit-dark": EYE},
    **{bird: FEATHERS(BIRD_SPECS[bird]["palette"], bird) for bird in BIRDS},
}
# The authored animals built from rigid parts shade smooth within SMOOTH_ANGLE and keep sharp creases (tube caps) beyond
# it, so their ellipsoids read as rounded bodies rather than faceted, polished solids.
SMOOTH_ANGLE = 75.0
DETAIL_SIZE = 128


def lattice(ix, iy, seed):
    h = (ix * 374761393 + iy * 668265263 + seed * 982451653) & 0xFFFFFFFF
    h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
    return ((h ^ (h >> 16)) & 0xFFFF) / 65535.0


def tile_noise(x, y, cells_x, cells_y, seed):
    """Smooth value noise over the unit square that tiles: ``cells_x`` by ``cells_y`` lattice cells."""
    fx, fy = x * cells_x, y * cells_y
    ix, iy = math.floor(fx), math.floor(fy)
    sx, sy = fx - ix, fy - iy
    sx, sy = sx * sx * (3 - 2 * sx), sy * sy * (3 - 2 * sy)
    at = lambda a, b: lattice(a % cells_x, b % cells_y, seed)
    top = at(ix, iy) + (at(ix + 1, iy) - at(ix, iy)) * sx
    bottom = at(ix, iy + 1) + (at(ix + 1, iy + 1) - at(ix, iy + 1)) * sx
    return top + (bottom - top) * sy


def detail_texel(kind, x, y):
    """The linear multiplier (r, g, b) of a detail texture at (x, y) in the unit square; about 0.9 on average."""
    if kind == "hair":  # streaked tufts of short strands along v over a soft mottle, coarse enough to read at the game camera
        n = 0.45 * tile_noise(x, y, 24, 4, 1) + 0.35 * tile_noise(x, y, 48, 8, 2) + 0.2 * tile_noise(x, y, 96, 16, 3)
        b = (0.88 + 0.65 * (n - 0.5)) * (0.88 + 0.22 * tile_noise(x, y, 6, 6, 4))
        return b, b, b * 0.97
    if kind == "antler":  # grooves along v and a rough burr
        b = 0.66 + 0.4 * tile_noise(x, y, 24, 3, 10) + 0.14 * (tile_noise(x, y, 64, 64, 11) - 0.5)
        return b, b, b * 0.98
    if kind == "skin":  # soft blotches, ruddier where darker, with a fine pore grain
        m = tile_noise(x, y, 6, 6, 12)
        b = 0.9 + 0.16 * (m - 0.5) + 0.08 * (tile_noise(x, y, 48, 48, 13) - 0.5)
        return b * (1.0 + 0.04 * (0.5 - m)), b, b * (0.97 + 0.06 * m)
    # feather: overlapping rows of round-tipped feathers, darker at each tip's rim, with barbs along v
    row = math.floor(y * 8)
    fx = x * 6 + 0.5 * (row % 2)
    cx, cy = fx - math.floor(fx) - 0.5, y * 8 - row
    rim = smoothstep(0.7, 0.95, cy + 1.2 * cx * cx)
    b = (0.98 - 0.3 * rim + 0.1 * (tile_noise(x, y, 48, 6, 14) - 0.5)) * (0.9 + 0.16 * tile_noise(x, y, 4, 4, 15))
    return b, b * 0.98, b * 0.95


def smoothstep(a, b, v):
    s = min(max((v - a) / (b - a), 0.0), 1.0)
    return s * s * (3 - 2 * s)


def detail_image(name, kind):
    image = bpy.data.images.new(name, DETAIL_SIZE, DETAIL_SIZE, alpha=False)
    srgb = lambda v: 12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055
    pixels = []
    for j in range(DETAIL_SIZE):
        for i in range(DETAIL_SIZE):
            pixels += [round(srgb(min(c, 1.0)) * 255) / 255 for c in detail_texel(kind, i / DETAIL_SIZE, j / DETAIL_SIZE)] + [1.0]
    image.pixels = pixels
    image.pack()
    return image


def shipped_metre(animal, meshes):
    """Metres per world unit once ``meshes`` ship at the animal's height."""
    zs = [(obj.matrix_world @ v.co).z for obj in meshes for v in obj.data.vertices]
    height = ANIMALS[animal]["height"]
    return height / (max(zs) - min(zs)) if height else 1.0


def organic_surface(animal, meshes):
    """UV-map ``meshes`` (box-projected at the shipped size), give every material its
    ``ORGANIC`` roughness, metallic 0 and detail texture, and smooth the authored animals' rigid parts."""
    spec = ORGANIC[animal]
    missing = sorted({s.material.name for obj in meshes for s in obj.material_slots if s.material} - set(spec))
    if missing:
        raise ValueError(f"{animal}: ORGANIC lists no surface for {missing}")
    metre = shipped_metre(animal, meshes)
    for obj in meshes:
        mesh = obj.data
        if ANIMALS[animal]["format"] == "authored":
            mesh.shade_smooth()
            mesh.set_sharp_from_angle(angle=math.radians(SMOOTH_ANGLE))
        layer = mesh.uv_layers.get("UVMap") or mesh.uv_layers.new(name="UVMap")
        normals = obj.matrix_world.to_3x3().inverted().transposed()
        for poly in mesh.polygons:
            material = obj.material_slots[poly.material_index].material if obj.material_slots else None
            kind, tile, _ = spec.get(material.name if material else "", ("hair", 0.3, 0.8))
            tile = tile or 0.3
            points = [obj.matrix_world @ mesh.vertices[mesh.loops[i].vertex_index].co for i in poly.loop_indices]
            n = normals @ poly.normal
            axis = max(range(3), key=lambda k: abs(n[k]))
            for i, p in zip(poly.loop_indices, points):
                a, b = (p[k] for k in range(3) if k != axis)
                layer.data[i].uv = (a * metre / tile, b * metre / tile)
    images = {}
    materials = {slot.material.name: slot.material for obj in meshes for slot in obj.material_slots if slot.material}
    for name in sorted(materials):
        kind, _, roughness = spec[name]
        tree = materials[name].node_tree
        shader = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")
        shader.inputs["Roughness"].default_value = roughness
        shader.inputs["Metallic"].default_value = 0.0
        if kind is None:
            continue
        if kind not in images:
            images[kind] = detail_image(f"{animal}-{kind}", kind)
        texture = tree.nodes.new("ShaderNodeTexImage")
        texture.image = images[kind]
        mix = tree.nodes.new("ShaderNodeMix")
        mix.data_type, mix.blend_type = "RGBA", "MULTIPLY"
        mix.inputs["Factor"].default_value = 1.0
        mix.inputs[7].default_value = shader.inputs["Base Color"].default_value
        tree.links.new(texture.outputs["Color"], mix.inputs[6])
        tree.links.new(mix.outputs[2], shader.inputs["Base Color"])


# ---------------------------------------------------------------- shared

def root_motion(animal, clip, scale):
    """How a consumer moves the root under the travelling clips, in metres at the shipped scale: a
    gait's even ``travelSpeed`` keeps the adder's body on its path, and a ``rootTravel`` carries a charge, a hop or a dive
    through in a straight line."""
    if (animal, clip) in CHARGES:
        start, end, metres = CHARGES[animal, clip]
        return {"rootTravel": {"metres": metres, "startSeconds": round(start / FPS, 5), "endSeconds": round(end / FPS, 5)}}
    if animal == "marsh-adder" and clip == "Slither_Loop":
        return {"travelSpeed": round(scale * ADDER_SLITHER["wavelength"] / (CLIP_FRAMES[animal][clip] / FPS), 4)}
    return {}


def prepare(animal, source_path):
    """Load or build ``animal`` into the current scene, normalised; return its root and measurements."""
    spec = ANIMALS[animal]
    collection = bpy.context.scene.collection
    if spec["format"] == "authored":
        armature, meshes, actions = build_authored(animal, collection, source_path)
    else:
        armature, meshes, actions = load_source(animal, source_path)
    if animal in ORGANIC:
        organic_surface(animal, meshes)
    if animal == "doe" and paint_doe:
        paint_doe(*meshes, shipped_metre(animal, meshes))
    for name, action in actions.items():
        action.name = name
        action.use_fake_user = True

    root = bpy.data.objects.new(f"greyhaven.wild.{animal}", None)
    collection.objects.link(root)
    top = armature
    while top.parent:
        top = top.parent
    top.parent = root
    root.rotation_euler = (0.0, 0.0, math.radians(spec["turn"]))
    rest, move = spec.get("rest", "Idle"), spec.get("move", "Walk")
    slot_for(armature, actions[rest])
    scene = bpy.context.scene
    scene.frame_set(int(actions[rest].frame_range[0]))
    bpy.context.view_layer.update()
    low, high = bounds(meshes)
    root.scale = ((spec["height"] / (high.z - low.z)) if spec["height"] else 1.0,) * 3
    bpy.context.view_layer.update()
    low, high = bounds(meshes)
    if spec.get("origin") != "body":  # the bat keeps its origin at its centre (#784)
        root.location = Vector((-(low.x + high.x) / 2, -(low.y + high.y) / 2, -low.z))
    bpy.context.view_layer.update()
    low, high = bounds(meshes)

    # In-place check: the walk's horizontal travel of the mesh centre over the clip, in metres.
    slot_for(armature, actions[move])
    start, end = (int(round(v)) for v in actions[move].frame_range)
    centres = []
    for frame in (start, end):
        scene.frame_set(frame)
        bpy.context.view_layer.update()
        a, b = bounds(meshes)
        centres.append(((a.x + b.x) / 2, (a.y + b.y) / 2))
    travel = math.dist(centres[0], centres[1])
    flight = bat_flight(armature, meshes, actions) if spec.get("origin") == "body" else None
    slot_for(armature, actions[rest])
    scene.frame_set(int(actions[rest].frame_range[0]))
    return root, armature, meshes, actions, {
        "low": low, "high": high, "travel": travel, "flight": flight,
        "frames": {name: [int(round(v)) for v in action.frame_range] for name, action in actions.items()},
    }


def bat_flight(armature, meshes, actions):
    """Where the bat's centre origin sits for the consumer (#784): the grip point it hangs from in Perch, the height of the
    origin above the ground once the dead bat lies still, when it lands, and the span of its spread wings in Fly."""
    def measure(clip, frames):
        slot_for(armature, actions[clip])
        for frame in frames:
            bpy.context.scene.frame_set(frame)
            bpy.context.view_layer.update()
            yield bounds(meshes)

    _, perch = next(measure("Perch", [0]))
    dead, _ = next(measure("Death", [CLIP_FRAMES["cave-bat"]["Death"]]))
    span = max(b.x - a.x for a, b in measure("Fly", range(CLIP_FRAMES["cave-bat"]["Fly"])))
    return {"origin": "body", "gripHeight": round(perch.z, 4), "groundHeight": round(-dead.z, 4),
            "landSeconds": round(BAT_DEATH_LAND / FPS, 5), "wingspan": round(span, 4)}


def generate(output_path, arguments, inputs):
    validate(arguments, inputs)
    use_farm(inputs.load_source("farm"))
    animal = arguments["animal"]
    if "sculpts" in inputs:
        use_sculpts(*(inputs.load_source(name) for name in ("sculpts", "monsters", "bake", "bodies") if name in inputs))
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    for action in list(bpy.data.actions):
        bpy.data.actions.remove(action)
    scene = bpy.context.scene
    scene.render.fps, scene.render.fps_base = FPS, 1.0
    root, armature, meshes, actions, measured = prepare(animal, inputs.get("source"))
    bpy.ops.object.select_all(action="DESELECT")
    for obj in [root, *root.children_recursive]:
        obj.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=output_path, export_format="GLB", use_selection=True,
        export_yup=True, export_texcoords=True, export_normals=True, export_tangents=False,
        export_animations=True, export_animation_mode="ACTIONS", export_force_sampling=True, export_frame_step=1,
        export_optimize_animation_size=False, export_optimize_animation_keep_anim_armature=True,
        export_skins=True, export_morph=False, export_cameras=False, export_lights=False, export_extras=False)
    low, high = measured["low"], measured["high"]
    gltf = lambda v: [round(v.x, 5), round(v.z, 5), round(-v.y, 5)]  # glTF axes
    return {
        "recipe": "wildlife-v1", "animal": animal, "root": root.name, "armature": armature.name,
        "joints": len(armature.data.bones), "meshes": sorted(m.name for m in meshes),
        "materials": sorted({s.material.name for m in meshes for s in m.material_slots if s.material}),
        "idleBounds": {"min": gltf(Vector((low.x, high.y, low.z))), "max": gltf(Vector((high.x, low.y, high.z)))},
        "scale": round(root.scale.x, 6), "turnDegrees": ANIMALS[animal]["turn"],
        "clips": {name: {"frames": frames, "fps": scene.render.fps, "loop": name not in ONE_SHOT,
                         **({"contactSeconds": round(CONTACT_FRAMES[animal][name] / FPS, 5)} if name in CONTACT_FRAMES.get(animal, {}) else {}),
                         **root_motion(animal, name, root.scale.x)}
                  for name, frames in measured["frames"].items()},
        "walkTravel": round(measured["travel"], 4),
        "restClip": ANIMALS[animal].get("rest", "Idle"), "moveClip": ANIMALS[animal].get("move", "Walk"),
        **({"length": round(ADDER_LENGTH + 0.092, 4)} if animal == "marsh-adder" else {}),
        **({"flight": measured["flight"]} if measured["flight"] else {}),
    }
