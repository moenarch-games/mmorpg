"""The pieces of Greyhaven's workings (kits/greyhaven-workings.md), a function each, over ``greyhaven_workings_shapes.py``.

``pieces(Work)`` maps each piece's name to its function. Points and sizes are glTF's: +Y up, the front along +Z, metres. Where a
piece stands for something the game's simulation knows, its function says which box it keeps to.
"""
import math

from mathutils import Matrix, Vector

TAU = math.tau


def pieces(Work, place):
    made = {}

    def piece(*names, **options):
        """Registers a function under its names; with several, it is told which one it makes."""
        def keep(build):
            for index, name in enumerate(names):
                def make(name=name, index=index):
                    p = Work(name, index)
                    build(p, *(() if len(names) == 1 else (index,)))
                    p.extras.update(options)
                    return p
                made[name] = make
            return build
        return keep

    # ------------------------------------------------------------ traps

    @piece("plate-frame")
    def plate_frame(p):
        """The kerb a pressure plate sinks into: 1.6 m square round a 1.4 m opening, 4 cm high."""
        r = p.random
        for side in range(4):
            with p.moved(place(turn=side * 90)):
                x = -.8
                while x < .69:
                    long = min(r.uniform(.34, .56), .7 - x) if x < .4 else .7 - x
                    p.block((x + long / 2, -.01, .755), (long / 2 - .006, .05, .052), "stone", bevel=.012, rough=.008)
                    x += long
        p.block((0, -.045, 0), (.71, .012, .71), "void")

    @piece("pressure-plate")
    def pressure_plate(p):
        """The plate, 1.4 m square and 5 cm thick about its centre: slabs in a bronze frame."""
        for x in (-.34, .34):
            for z in (-.34, .34):
                p.block((x, 0, z), (.325, .024, .325), "stone", bevel=.012, rough=.004)
        for turn in (0, 90, 180, 270):
            with p.moved(place(turn=turn)):
                p.block((0, .003, .682), (.70, .024, .016), "bronze", bevel=.004)
                p.block((.60, .02, .60), (.05, .009, .05), "bronze", turn=45, bevel=.004)
                p.block((.17, .019, 0), (.17, .008, .017), "bronze")
        p.turned((0, .018, 0), [(.15, 0), (.15, .010), (.11, .012), (.09, .006), (0, .006)], "bronze", 16)
        p.turned((0, .022, 0), [(.05, 0), (.03, .012), (0, .014)], "bronze", 10)

    @piece("rock-cradle")
    def rock_cradle(p):
        """What the falling rocks wait on: a timber frame 1.5 m square hung from the roof half a metre above. The origin is where the
        rocks' undersides rest."""
        for s in (-1, 1):
            p.beam((-.78, 0, s * .72), (.78, 0, s * .72), .05, .06, "timber")
            p.beam((s * .72, .01, -.70), (s * .72, .01, .70), .05, .05, "timber")
            for t in (-1, 1):
                p.chain((s * .70, .05, t * .70), (s * .56, .62, t * .56), .085)
                p.block((s * .56, .64, t * .56), (.06, .03, .06), "iron")
                p.block((s * .72, .0, t * .72), (.065, .075, .065), "iron")
        p.beam((0, .16, -.95), (0, .16, .72), .012, .012, "iron")

    @piece("cradle-leaf")
    def cradle_leaf(p):
        """One of its two doors: 0.68 m from the hinge at the origin along +X, its top the origin's height."""
        for i in range(5):
            p.block((.34, -.024, -.54 + i * .27), (.325, .016, .115), "wood", rough=.012, grain=0)
        for x in (.09, .56):
            p.block((x, -.052, 0), (.035, .014, .64), "iron")
        for z in (-.5, .5):
            p.pole((0, -.03, z - .07), (0, -.03, z + .07), .022, "iron", 6)

    @piece("fall-rock-a", "fall-rock-b", "fall-rock-c")
    def fall_rock(p, index):
        """A rock of the fall, a ball of 0.25 m."""
        p.rock((0, 0, 0), (.25, .25, .25), "rock", 2, 9, (.74, .95), .04)

    @piece("blade-mount")
    def blade_mount(p):
        """What a swinging blade hangs from, over the pivot at the origin: an oak beam along the hinge under the roof."""
        p.beam((-1.05, .28, 0), (1.05, .28, 0), .13, .12, "timber", rough=.015)
        for s in (-1, 1):
            p.block((s * .74, .06, 0), (.035, .16, .09), "iron", bevel=.006)
            p.block((s * .74, .41, 0), (.045, .012, .15), "iron")
            for z in (-.145, .145):
                p.block((s * .74, .27, z), (.045, .15, .008), "iron")
            p.turned((s * .74, 0, 0), [(.075, -.05), (.085, -.03), (.085, .03), (.075, .05)], "iron", 10, matrix=Matrix.Rotation(math.pi / 2, 4, "Y"))
            p.beam((s * .98, .20, 0), (s * .98, .56, 0), .09, .07, "timber")

    @piece("swing-blade")
    def swing_blade(p):
        """The whole pendulum about its pivot: two iron arms, a yoke, and a head 2.8 m down that fills 1.4 m along the hinge, 0.4 m
        across the swing and 1.2 m along the arm, as the simulation's box does. Four blades, edged on both sides."""
        p.pole((-.86, 0, 0), (.86, 0, 0), .045, "iron", 8)
        for s in (-1, 1):
            p.beam((s * .62, .03, 0), (s * .50, -2.26, 0), .020, .036, "iron")
            p.beam((s * .56, -.62, 0), (-s * .53, -1.78, 0), .012, .016, "iron")
        p.block((0, -2.27, 0), (.70, .07, .085), "timber", rough=.008)
        for x in (-.66, -.22, .22, .66):
            p.block((x, -2.27, 0), (.030, .08, .095), "iron")
            spine, edge = .024, .002
            profile = [(-2.30, .070), (-2.44, .062), (-2.62, .15), (-2.90, .198), (-3.14, .185), (-3.30, .10), (-3.40, .012)]
            before = []
            for y, z in profile:
                before.append([(x - edge, y, z), (x + edge, y, z), (x + spine, y, z * .55), (x + spine, y, -z * .55), (x + edge, y, -z), (x - edge, y, -z), (x - spine, y, -z * .55), (x - spine, y, z * .55)])
            p.solid(before[::-1], "steel", 1, smooth=False)
            p.block((x, -2.52, 0), (.030, .10, .030), "iron")

    @piece("spike-pit")
    def spike_pit(p):
        """The spike field, 3 m by 2 m, its stakes 0.4 m high as the volume that hurts, inside a kerb of stones. The floor lies on the ground."""
        r = p.random
        p.block((0, .012, 0), (1.50, .02, 1.0), "earth")
        for turn, half, away in ((0, 1.5, 1.0), (180, 1.5, 1.0), (90, 1.0, 1.5), (270, 1.0, 1.5)):
            with p.moved(place(turn=turn)):
                x = -half - (.18 if turn in (0, 180) else 0)
                end = -x
                while x < end - .02:
                    long = r.uniform(.30, .52)
                    if end - x - long < .22:
                        long = end - x
                    p.block((x + long / 2, .045 + r.uniform(-.012, .012), away + .09), (long / 2 - .008, .095, .088), "stone", turn=r.uniform(-2, 2), tilt=r.uniform(-3, 3), bevel=.022, rough=.016)
                    x += long
        for i in range(8):
            for j in range(5):
                x, z = -1.31 + i * .374 + r.uniform(-.07, .07), -.80 + j * .40 + r.uniform(-.07, .07) + (.09 if i % 2 else -.09)
                lean = (r.uniform(-.07, .07), r.uniform(-.07, .07))
                foot, neck = Vector((x, -.02, z)), Vector((x + lean[0] * .55, r.uniform(.19, .25), z + lean[1] * .55))
                tip = foot + (neck - foot) * (.41 / neck.y)
                p.pole(foot, neck, .034, "bark", 5, ends=1.15)
                p.pole(neck, tip, .006, "char" if r.random() < .75 else "bloody", 5, 1.2, ends=5.4)
        # What fell in before.
        p.turned((-.62, .03, .30), [(0, 0), (.055, .012), (.083, .05), (.088, .09), (.066, .135), (0, .158)], "bone", 8, matrix=Matrix.Rotation(.7, 4, "X"))
        for a, b in (((-.45, .05, .12), (-.12, .06, .22)), ((.55, .05, -.32), (.86, .05, -.20)), ((.62, .06, -.42), (.80, .05, -.10))):
            p.pole(a, b, .016, "bone", 5)

    # ------------------------------------------------------------ things that break

    def boards(p, wide, tall, count, paint, trim, iron=None, hurt=0, brace=True, name=""):
        """A panel ``wide`` by ``tall`` (half sizes), 6 cm thick about the origin, its face towards +Z: boards lying, framed on the face."""
        r = p.random
        each = tall * 2 / count
        for i in range(count):
            y = -tall + each * (i + .5)
            broken = hurt and (i + hurt) % 3 == 0
            if not broken:
                p.block((0, y, -.012 + r.uniform(-.003, .003)), (wide - .002, each / 2 - .004, .016), paint, grain=0)
                continue
            split = r.uniform(-.25, .25) * wide
            for s in (-1, 1):
                a, b = (-wide, split - .035) if s < 0 else (split + .035, wide)
                p.block(((a + b) / 2, y - .012, -.012), ((b - a) / 2, each / 2 - .012, .015), paint, roll=s * r.uniform(2, 6), grain=0, rough=.012)
                p.block((split + s * .05, y + r.uniform(-.03, .03), .002), (.055, .008, .006), "split", roll=r.uniform(-25, 25), grain=0)
            p.block((0, y, -.034), (wide * .9, each / 2, .003), "void", grain=0)
        w = .045
        for s in (-1, 1):
            p.block((s * (wide - w), 0, .017), (w, tall, .013), trim, grain=1)
            p.block((0, s * (tall - w), .017), (wide - 2 * w, w, .013), trim, grain=0, roll=0 if not hurt or s < 0 else 1.5)
        if brace:
            long = math.hypot(wide - 2 * w, tall - 2 * w)
            lean = math.degrees(math.atan2(tall - 2 * w, wide - 2 * w))
            p.block((0, 0, .014), (long - .02, .034, .010), trim, roll=-lean, grain=0)
        if iron:
            for s in (-1, 1):
                for t in (-1, 1):
                    p.block((s * (wide - .055), t * (tall - .055), .0275), (.055, .055, .0035), "iron")
                p.block((s * wide * .42, 0, .0285), (.022, tall, .0025), "iron")

    CRATES = {"crate": ("wood", "timber", None, 5), "heavy-crate": ("timber", "timber", True, 4)}
    # Where the six panels stand: (centre, half width, half height, turn, tilt), as the zone's piece table.
    SIDES = [((0, 0, .32), .29, .29, 0, 0), ((0, 0, -.32), .29, .29, 180, 0), ((.32, 0, 0), .33, .29, 90, 0), ((-.32, 0, 0), .33, .29, 270, 0),
             ((0, .32, 0), .33, .33, 0, -90), ((0, -.32, 0), .33, .33, 0, 90)]

    for kind, (paint, trim, iron, count) in CRATES.items():
        def panel(p, wide, tall, tilt=0, turn=0, paint=paint, trim=trim, iron=iron, count=count):
            with p.moved(place(turn=turn, tilt=tilt)):
                boards(p, wide, tall, count, paint, trim, iron)
        # Each panel lies in the axes the zone throws it in.
        piece(f"{kind}-side")(lambda p, panel=panel: panel(p, .29, .29))
        piece(f"{kind}-end")(lambda p, panel=panel: panel(p, .33, .29, turn=90))
        piece(f"{kind}-lid")(lambda p, panel=panel: panel(p, .33, .33, tilt=-90))

        def whole(p, index, paint=paint, trim=trim, iron=iron, count=count):
            for k, (c, wide, tall, turn, tilt) in enumerate(SIDES):
                if k == 5:
                    # Nobody sees what it stands on; it flies off as a lid.
                    p.block((0, -.335, 0), (.33, .015, .33), paint, grain=0)
                    continue
                with p.moved(place(c, turn)):
                    with p.moved(place(tilt=tilt)):
                        boards(p, wide, tall, count, paint, trim, iron, hurt=(k + 1) if index and k != 1 else 0, brace=k != 4)
        piece(kind, f"{kind}-cracked")(whole)

    def barrel(p, hurt, paint, powder):
        """A barrel 0.6 m through and 0.9 m high about its middle."""
        r, staves = p.random, 14
        for i in range(staves):
            a0, a1 = TAU * i / staves + .012, TAU * (i + 1) / staves - .012
            broken = hurt and i in (0, 1, 2, 7, 8)
            if broken:
                top = r.uniform(-.12, .16)
                p.stave(.27, .292, a0, a1, -.45, top, paint, 2, tip=r.uniform(-.05, .05))
                if i in (1, 8):
                    p.stave(.275, .30, a0 + .06, a1 - .10, top + .10, .45, paint, 2, spread=.05, tip=-.03)
            else:
                p.stave(.27, .295 + r.uniform(-.003, .003), a0, a1, -.45, .45, paint, 3)
        for y, radius in ((-.37, .270), (-.20, .291), (.20, .291), (.37, .270)):
            loose = hurt and y == .20
            with p.moved(place((.012 if loose else 0, y - (.03 if loose else 0), .02 if loose else 0), tilt=5 if loose else 0)):
                p.turned((0, 0, 0), [(radius - .012, -.022), (radius + .006, -.022), (radius + .006, .022), (radius - .012, .022)], "iron", staves, soft=False, open=True)
        for s in (-1, 1):
            p.turned((0, s * .415, 0), [(.258, -.012), (.258, .012)], paint, staves)
        if hurt:
            p.turned((0, 0, 0), [(.262, -.40), (.262, .40)], "void", 10)
        if powder:
            # A cloth over the bung, its fuse, and a painted flame on the belly.
            p.turned((0, .43, 0), [(.075, 0), (.06, .018), (.02, .03), (0, .03)], "canvas", 8)
            p.rope([(0, .45, 0), (.05, .49, .03), (.12, .455, .09)], .009)

    for kind, paint, powder in (("barrel", "wood", False), ("powder-barrel", "red", True)):
        piece(kind, f"{kind}-cracked")(lambda p, index, paint=paint, powder=powder: barrel(p, index, paint, powder))

        def stave_piece(p, paint=paint):
            """A sixth of the barrel about its own middle, 0.27 m from the barrel's: three staves held by what is left of the hoops."""
            with p.moved(place((0, 0, -.27))):
                for i in range(3):
                    a0, a1 = (-.5 + i / 3) * TAU / 6 + .01, (-.5 + (i + 1) / 3) * TAU / 6 - .01
                    p.stave(.268, .294, a0, a1, -.40 + (i % 2) * .03, .40 - (i == 1) * .05, paint, 3, tip=(-.03, .05, .02)[i])
                for y in (-.33, .22):
                    p.solid([[(rad * math.sin(a), y + dy, rad * math.cos(a)) for rad, dy in ((.286, -.02), (.299, -.02), (.299, .02), (.286, .02))] for a in (-.50, -.17, .17, .50)], "iron", smooth=False)
        piece(f"{kind}-stave")(stave_piece)

        def lid(p, paint=paint):
            """A barrel's head, 0.44 m across."""
            for i, half in enumerate((.115, .195, .218, .218, .195, .115)):
                p.block((0, 0, -.185 + i * .074), (half, .014 + (i % 2) * .002, .034), paint, grain=0)
            p.block((0, .022, 0), (.03, .010, .185), paint, grain=2)
        piece(f"{kind}-lid")(lid)

    @piece("fence-post")
    def fence_post(p):
        """The post of a fence that breaks: 12 cm square and 1 m high about its middle."""
        p.solid([[(x * w, y, z * w) for x, z in ((-1, -1), (1, -1), (1, 1), (-1, 1))] for y, w in ((-.5, .058), (.44, .056), (.5, .036))], "timber", smooth=False)
        for y in (-.25, 0, .25):
            p.pole((0, y, -.066), (0, y, .066), .013, "wood", 5)

    @piece("fence-rail")
    def fence_rail(p):
        """Its rail: 1.84 m long, 10 cm high and 6 cm thick about its middle."""
        rings = []
        for x, h, d in ((-.92, .032, .018), (-.80, .046, .028), (0, .050, .030), (.80, .046, .028), (.92, .032, .018)):
            rings.append([(x, y * h + .004 * math.sin(x * 5), z * d) for y, z in ((-1, -1), (1, -.8), (1, .8), (-1, 1))])
        p.solid(rings, "wood", smooth=False)

    def fence(p, hurt):
        r = p.random
        for x in (-1, 1):
            with p.moved(place((x, 0, 0), tilt=4 * hurt * x)):
                p.solid([[(a * w, y, b * w) for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1))] for y, w in ((-.62, .058), (.44, .056), (.5, .036))], "timber", smooth=False)
                for y in (-.25, 0, .25):
                    p.pole((0, y, -.066), (0, y, .066), .013, "wood", 5)
        for i, y in enumerate((-.25, 0, .25)):
            if hurt and i == 1:
                for s in (-1, 1):
                    p.block((s * .52, y - .05, .01), (.44, .046, .026), "wood", roll=s * 9, rough=.012)
                    p.block((s * .07, y - .10, .02), (.07, .010, .008), "split", roll=s * 24)
                continue
            p.block((0, y, 0), (.95, .048, .028), "wood", roll=(2.5 if hurt and i == 2 else r.uniform(-.6, .6)), rough=.010)
    piece("fence", "fence-cracked")(fence)

    @piece("boulder")
    def boulder(p):
        """The loose boulder, a ball of 0.7 m about its middle."""
        p.rock((0, 0, 0), (.70, .70, .70), "rock", 3, 16, (.84, .97), .025)

    # ------------------------------------------------------------ the practice yard: one unit is the target's height

    @piece("target-roundel")
    def roundel(p):
        """Straw behind painted canvas on the target's breast; its face lies 0.168 in front, where the game puts the marks."""
        face = Matrix.Translation(Vector((0, 0, 0))) @ Matrix.Rotation(math.pi / 2, 4, "X")
        def disc(profile, paint, sides=18):
            p.turned((0, .63, .146), profile, paint, sides, 1, face)
        disc([(.104, -.012), (.113, 0), (.112, .012), (.106, .017)], "straw")
        for r0, r1, z, paint in ((.107, .082, .0180, "cream"), (.082, .060, .0190, "red"), (.060, .044, .0200, "cream"), (.044, 0, .0212, "red")):
            disc([(r0, z - .004), (r0, z), (r1, z + .0006)] if r1 else [(r0, z - .004), (r0, z), (0, z)], paint)
        for i in range(8):
            a = TAU * i / 8
            p.pole((.108 * math.sin(a), .63 + .108 * math.cos(a), .148), (.112 * math.sin(a + .06), .63 + .112 * math.cos(a + .06), .166), .004, "rope", 4)

    @piece("target-armour")
    def armour(p):
        """What the guarded target wears over the straw: a kettle hat, a breastplate in two halves, lames on the shoulders."""
        p.turned((0, .80, 0), [(.128, .02), (.134, .06), (.126, .11), (.092, .155), (.04, .178), (0, .182)], "steel", 14, 1)
        p.turned((0, .80, 0), [(.130, .035), (.196, .008), (.200, .014), (.132, .052)], "steel", 14, 1.12, open=True)
        p.turned((0, .80, 0), [(.137, .050), (.139, .058), (.137, .066)], "leather", 14)
        p.block((0, .89, .118), (.010, .085, .008), "steel", tilt=-20, shade=1.15)
        rings = []
        for y, wide, deep in ((.482, .150, .118), (.52, .134, .112), (.58, .142, .128), (.65, .150, .136), (.72, .138, .118), (.752, .092, .080)):
            rings.append([(wide * math.sin(a), y, deep * math.cos(a) * (1.06 if abs(math.sin(a)) < .2 and math.cos(a) > 0 else 1)) for a in [TAU * (i + .5) / 16 for i in range(16)]])
        p.solid(rings, "steel", 1)
        p.turned((0, .515, 0), [(.148, -.012), (.154, 0), (.148, .012)], "leather", 16, squash=(1, .86))
        p.block((0, .515, .128), (.018, .014, .006), "bronze")
        for s in (-1, 1):
            for i, (y, size) in enumerate(((.735, 1), (.705, .92), (.678, .84))):
                p.turned((s * (.182 + i * .012), y, 0), [(.082 * size, -.030), (.078 * size, 0), (.050 * size, .032), (0, .042)], "steel", 10, 1.0 + .05 * i, Matrix.Rotation(-s * .55, 4, "Y"), squash=(1, 1.05))
            p.block((s * .075, .748, .0), (.020, .008, .112), "leather")
            for y in (.56, .69):
                p.turned((s * .118, y, .088), [(.006, 0), (0, .006)], "bronze", 5, matrix=Matrix.Rotation(math.pi / 2, 4, "X"))
            p.solid([[(s * x, y, z) for x, z in ((.02, .124), (.125, .098), (.125, .086), (.02, .112))] for y in (.40, .50)], "steel", .92, smooth=False)

    # ------------------------------------------------------------ the merchant's handcart

    WHEEL = .38

    @piece("handcart", hands=[.34, .74, -1.42], axle=[.62, WHEEL, .05], wheel=WHEEL)
    def handcart(p):
        """The bed and its wares, over the ground under it; the merchant walks 1.45 m behind with a hand on each shaft."""
        for s in (-1, 1):
            p.beam((s * .34, .74, -1.44), (s * .36, .615, -.62), .023, .023, "timber")
            p.beam((s * .36, .615, -.64), (s * .36, .60, .64), .036, .036, "timber")
            p.pole((s * .34, .741, -1.46), (s * .341, .722, -1.26), .028, "leather", 7)
            p.beam((s * .50, .565, -.60), (s * .50, .565, .62), .022, .022, "timber")
            for z in (-.58, .05, .60):
                p.block((s * .52, .78, z), (.022, .19, .026), "timber", roll=-s * 5)
            for y in (.735, .865):
                p.block((s * (.515 + (y - .7) * .1), y, .02), (.012, .050, .63), "wood", rough=.006)
            p.beam((s * .40, .56, -.50), (s * .40, .03, -.62), .024, .024, "timber")
        for i in range(7):
            p.block((0, .652, -.55 + i * .185), (.53, .014, .086), "wood", rough=.006)
        for y in (.735, .865):
            p.block((0, y, .625), (.52, .050, .012), "wood", rough=.006)
        p.pole((-.60, WHEEL, .05), (.60, WHEEL, .05), .028, "iron", 7)
        for s in (-1, 1):
            p.block((s * .36, .48, .05), (.030, .10, .050), "timber")
        # Wares: a crate, sacks, a cask, bolts of cloth, a kettle that swings from the rail.
        with p.moved(place((-.24, .86, .30), 14)):
            for x in (-1, 1):
                for i in range(3):
                    p.block((x * .20, -.13 + i * .13, 0), (.012, .055, .22), "wood")
                    p.block((0, -.13 + i * .13, x * .21), (.19, .055, .012), "wood")
            p.block((0, .195, 0), (.225, .014, .235), "wood")
        for c, size, turn in (((.27, .84, .06), (.20, .19, .17), 20), ((.22, .82, -.36), (.18, .16, .18), 70)):
            p.rock(c, size, "burlap", 2, 3, (.80, .95), .06, turn)
            p.turned((c[0], c[1] + size[1] - .03, c[2]), [(.055, 0), (.030, .05), (.060, .10), (.035, .11), (0, .10)], "burlap", 7)
        with p.moved(place((-.25, .80, -.30), 90)):
            with p.moved(place(roll=90)):
                for i in range(8):
                    p.stave(.10, .118, TAU * i / 8, TAU * (i + 1) / 8, -.17, .17, "wood", 1, .0)
                for y in (-.12, .12):
                    p.turned((0, y, 0), [(.116, -.014), (.122, -.014), (.122, .014), (.116, .014)], "iron", 8, open=True)
        for x, z, paint in ((.30, .42, "red"), (.17, .47, "blue"), (.40, .40, "cream")):
            p.pole((x, .70, z), (x + .02, 1.08, z + .02), .055, paint, 8)
        p.turned((-.60, .50, .30), [(0, 0), (.07, .01), (.085, .06), (.07, .11), (.055, .12)], "iron", 8)
        p.pole((-.60, .60, .30), (-.555, .80, .30), .006, "iron", 4)

    @piece("cart-wheel")
    def cart_wheel(p):
        """Its wheel about the hub, the axle along X: eight spokes, ash felloes, an iron tyre 0.76 m across."""
        flat = Matrix.Rotation(math.pi / 2, 4, "Y")
        p.turned((0, 0, 0), [(WHEEL - .062, -.026), (WHEEL - .010, -.026), (WHEEL - .010, .026), (WHEEL - .062, .026), (WHEEL - .062, -.026)], "timber", 20, matrix=flat, soft=False, open=True)
        p.turned((0, 0, 0), [(WHEEL - .012, -.029), (WHEEL, -.029), (WHEEL, .029), (WHEEL - .012, .029), (WHEEL - .012, -.029)], "iron", 20, matrix=flat, soft=False, open=True)
        p.turned((0, 0, 0), [(.030, -.080), (.045, -.075), (.060, -.03), (.060, .03), (.045, .075), (.030, .080)], "timber", 10, matrix=flat)
        for s in (-1, 1):
            p.turned((s * .055, 0, 0), [(.057, -.010), (.057, .010)], "iron", 10, matrix=flat)
        for i in range(8):
            a = TAU * i / 8
            d = Vector((0, math.cos(a), math.sin(a)))
            p.pole(d * .05, d * (WHEEL - .05), .017, "wood", 5)

    # ------------------------------------------------------------ the mill hoist: 2 m square, 8 m high from its foot

    @piece("mill-hoist")
    def mill_hoist(p):
        r, top = p.random, 8.0
        for x in (-1, 1):
            for z in (-1, 1):
                p.beam((x * .90, 0, z * .90), (x * .90, top - .08, z * .90), .095, .095, "timber")
        for side in range(4):
            with p.moved(place(turn=side * 90)):
                for k in range(6):
                    y = .12 + k * 1.52
                    p.beam((-.82, y, .925), (.82, y, .925), .07, .075, "timber")
                    if k < 5:
                        a = -1 if (k + side) % 2 else 1
                        p.beam((-.80 * a, y + .10, .955), (.80 * a, y + 1.42, .955), .036, .060, "timber")
                        for i in range(7):
                            p.block((-.72 + i * .24, y + .76, .885), (.113, .70, .018), "wood", shade=r.uniform(.72, 1.05), grain=1)
        for i in range(8):
            p.block((-.875 + i * .25, top - .035, 0), (.119, .035, 1.0), "wood", rough=.004, grain=2)
        for s in (-1, 1):
            p.block((s * .985, top - .05, 0), (.018, .052, 1.0), "iron", grain=2)
            p.block((0, top - .05, s * .985), (1.0, .052, .018), "iron", grain=0)
            for t in (-1, 1):
                p.turned((s * .80, top, t * .80), [(.05, 0), (.05, .012), (0, .016)], "iron", 8)

    # ------------------------------------------------------------ loads set down

    @piece("load-crate")
    def load_crate(p):
        """A slatted crate of apples, 0.46 m wide."""
        for x in (-1, 1):
            for z in (-1, 1):
                p.block((x * .205, .15, z * .155), (.020, .15, .020), "timber")
            for i in range(3):
                p.block((x * .222, .05 + i * .095, 0), (.008, .038, .170), "wood")
                p.block((0, .05 + i * .095, x * .172), (.225, .038, .008), "wood")
        p.block((0, .012, 0), (.21, .012, .16), "wood")
        r = p.random
        for i in range(12):
            p.turned((-.15 + (i % 4) * .10 + r.uniform(-.012, .012), .235 + r.uniform(-.01, .03) + (.045 if i in (5, 6) else 0), -.10 + (i // 4) * .10), [(0, 0), (.038, .012), (.046, .038), (.034, .068), (0, .070)], "apple", 7, r.uniform(.8, 1.2))

    def sack(p, c, size, turn=0):
        p.rock((c[0], c[1] + size[1], c[2]), size, "burlap", 2, 4, (.80, .95), .05, turn)
        top = c[1] + size[1] * 2 - .035
        p.turned((c[0], top, c[2]), [(.062, 0), (.030, .055), (.075, .115), (.050, .120), (0, .10)], "burlap", 8)
        p.turned((c[0], top + .055, c[2]), [(.036, -.012), (.040, 0), (.036, .012)], "rope", 7)

    @piece("load-sack")
    def load_sack(p):
        sack(p, (0, 0, 0), (.21, .21, .17), 8)

    @piece("load-firewood")
    def load_firewood(p):
        """Split logs tied twice, 0.6 m long."""
        for i, (y, z) in enumerate(((.06, -.13), (.06, 0), (.06, .13), (.165, -.07), (.165, .07), (.26, 0))):
            p.pole((-.30 - .01 * (i % 3), y, z), (.29 + .012 * (i % 2), y + .004, z), .060, "bark", 7, cap="split")
        for x in (-.16, .16):
            loop = [(x, .315, 0), (x, .20, .135), (x, .05, .195), (x, -.002, .10), (x, -.002, -.10), (x, .05, -.195), (x, .20, -.135), (x, .315, 0)]
            p.rope(loop, .010)

    @piece("load-hay")
    def load_hay(p):
        p.rock((0, .20, 0), (.34, .20, .24), "straw", 3, 5, (.82, .96), .10, 0, smooth=False)
        r = p.random
        for _ in range(26):
            a, y = r.uniform(0, TAU), r.uniform(.06, .36)
            c = Vector((.30 * math.sin(a), y, .20 * math.cos(a)))
            p.block(c, (.085, .004, .007), "straw", turn=math.degrees(a) + r.uniform(-60, 60), roll=r.uniform(-50, 50), shade=r.uniform(.9, 1.3))
        p.rope([(-.05, .41, 0), (-.05, .28, .22), (-.05, .02, .22), (-.05, .0, 0), (-.05, .02, -.22), (-.05, .28, -.22), (-.05, .41, 0)], .012)

    @piece("load-basket")
    def load_basket(p):
        """A wicker basket of turnips, half a metre across."""
        p.turned((0, 0, 0), [(.17, 0), (.195, .06), (.225, .15), (.245, .24), (.225, .24), (.205, .15), (0, .13)], "wicker", 16, squash=(1, .82))
        for y, rad in ((.02, .182), (.13, .222), (.245, .245)):
            p.turned((0, y, 0), [(rad, -.012), (rad + .012, 0), (rad, .012)], "wicker", 16, 1.15, squash=(1, .82), open=True)
        for s in (-1, 1):
            p.rope([(s * .235, .24, -.07), (s * .265, .31, -.045), (s * .27, .325, 0), (s * .265, .31, .045), (s * .235, .24, .07)], .013, "wicker")
        r = p.random
        for i in range(9):
            a = TAU * i / 8
            rad = 0 if i == 8 else .125
            p.turned((rad * math.sin(a), .165 + (.05 if i == 8 else 0), rad * math.cos(a) * .82), [(0, 0), (.040, .020), (.052, .050), (.034, .078), (0, .082)], "cream" if i % 3 else "apple", 7, r.uniform(.85, 1.1))

    @piece("load-jug")
    def load_jug(p):
        p.turned((0, 0, 0), [(.085, 0), (.13, .05), (.162, .15), (.150, .24), (.095, .315), (.055, .345), (.052, .40), (.068, .425), (.048, .425), (0, .40)], "clay", 14)
        p.turned((0, .335, 0), [(.045, .07), (.050, .115), (0, .12)], "wood", 8)
        p.rope([(.05, .395, 0), (.115, .40, 0), (.150, .35, 0), (.140, .26, 0)], .017, "clay")

    # ------------------------------------------------------------ what mages raise

    ICE = 6

    def crystal(p, index, paint, hurt=False):
        """One upright of an Ice Wall, 0.6 m wide and deep and up to 3 m high from its foot: the wall is eight of them side by side."""
        r = p.random
        height = (2.98, 2.74, 2.93, 2.60)[index]
        sides = (6, 5, 7, 6)[index]
        corners = [TAU * (i + .5 + r.uniform(-.24, .24)) / sides for i in range(sides)]

        def ring(y, wide, slant=0):
            points = []
            for a in corners:
                x, z = wide * math.sin(a) * 1.10, wide * math.cos(a) * 1.06
                points.append((max(-.33, min(.33, x)), min(3.0, y + slant * (x + z * .6)), max(-.298, min(.298, z))))
            return points
        lean = (-.9, .8, 1.1, -.6)[index]
        p.solid([ring(-.25, .33), ring(.55, .325), ring(1.6, .31), ring(height - .42, .292, lean * .5), ring(height - .20, .235, lean * .8)], paint, 1, smooth=False)
        for k in range(4):
            a, out = TAU * (k + r.random() * .6) / 4, .22
            foot = Vector((out * math.sin(a), -.1, out * math.cos(a) * .8))
            tip = foot + Vector((math.sin(a) * .06, r.uniform(.5, 1.25), math.cos(a) * .035))
            tip.z = max(-.29, min(.29, tip.z))
            way = tip - foot
            side = way.cross(Vector((math.cos(a), .2, -math.sin(a)))).normalized()
            other = way.cross(side).normalized()
            base = [foot + (side * math.cos(TAU * i / 5) + other * math.sin(TAU * i / 5)) * .085 for i in range(5)]
            neck = [foot + way * .72 + (side * math.cos(TAU * i / 5) + other * math.sin(TAU * i / 5)) * .058 for i in range(5)]
            point = [tip + (side * math.cos(TAU * i / 5) + other * math.sin(TAU * i / 5)) * .004 for i in range(5)]
            p.solid([[tuple(q) for q in row] for row in (base, neck, point)], paint, 1.05, smooth=False)

    for index, letter in enumerate("abcd"):
        for state, paint in (("", "ice"), ("-cracked", "crackedice")):
            def ice(index=index, letter=letter, state=state, paint=paint):
                p = Work(f"ice-{letter}{state}", 0)
                p.random.seed(f"ice/{index}")
                crystal(p, index, paint)
                return p
            made[f"ice-{letter}{state}"] = ice

    @piece("ice-shard-a", "ice-shard-b", "ice-shard-c")
    def ice_shard(p, index):
        """A splinter of it, about its middle."""
        size = ((.10, .30, .08), (.16, .20, .11), (.07, .17, .06))[index]
        r = p.random
        turns = sorted(r.uniform(0, TAU) for _ in range(5))
        turns = [TAU * i / 5 + .5 * math.sin(t) for i, t in enumerate(turns)]
        rows = []
        for y, w in ((-1, .22), (-.45, .95), (.35, .80), (1, .10)):
            rows.append([(size[0] * w * math.sin(a), size[1] * y + .05 * math.sin(a + index), size[2] * w * math.cos(a)) for a in turns])
        p.solid(rows, "crackedice", 1.1, smooth=False)

    def pillar(p, hurt):
        """The Earth Pillar, 1.8 m square and 3.6 m high from its foot: packed soil in beds, stones and roots in it, turf on top."""
        r = p.random
        r.seed("pillar")
        n = 20
        rows = []
        levels = [-.25, .02, .30, .62, .70, 1.05, 1.38, 1.46, 1.85, 2.18, 2.26, 2.62, 2.95, 3.03, 3.34, 3.54]
        for k, y in enumerate(levels):
            ledge = .10 if k % 3 == 1 else 0
            size = .885 - ledge - (.05 if k == len(levels) - 1 else 0) - (.06 if hurt and k in (5, 6, 9) else 0)
            row = []
            for i in range(n):
                a = TAU * (i + .5) / n
                s, c = math.sin(a), math.cos(a)
                # Between a square and a ring.
                reach = size / max(abs(s), abs(c)) ** .78
                reach *= 1 - r.uniform(0, .13) - (.10 * math.sin(a * 3 + k * .7) ** 2)
                if hurt and any(lo <= k <= hi and a0 <= a <= a1 for lo, hi, a0, a1 in ((3, 5, .2, 1.4), (8, 10, 2.4, 3.8), (11, 13, 4.3, 5.6), (5, 7, 5.2, 6.2))):
                    # A piece has gone out of it.
                    reach *= .70
                row.append((max(-.9, min(.9, s * reach)), y + r.uniform(-.03, .03) * (0 < k < len(levels) - 1), max(-.9, min(.9, c * reach))))
            rows.append(row)
        p.solid(rows, "earth", 1)
        for stone in range(26):
            side, along, y = r.randrange(4), r.uniform(-.66, .66), r.uniform(.15, 3.2)
            size = r.uniform(.22, .36) if stone < 8 else r.uniform(.07, .17)
            with p.moved(place(turn=side * 90)):
                p.rock((along, y, .84 - size * .52), (size, size * r.uniform(.55, .85), size * .7), "rock", 2 if stone < 8 else 1, 7, (.68, .95), .03)
        for k in range(9):
            side, along, y = r.randrange(4), r.uniform(-.75, .75), r.uniform(2.4, 3.4)
            with p.moved(place(turn=side * 90)):
                points = [(along + r.uniform(-.1, .1) * j, y - j * r.uniform(.12, .24), .872 + (.02 if j % 2 else 0)) for j in range(4)]
                p.rope(points, .016, "bark", 4)
        # Turf, torn at the edge.
        rim = [(max(-.9, min(.9, x * 1.02)), 3.50 + r.uniform(-.09, .02), max(-.9, min(.9, z * 1.02))) for x, _, z in rows[-1]]
        crown = [(x * .93, 3.585 + r.uniform(-.015, .012), z * .93) for x, _, z in rim]
        middle = [(x * .35, 3.59, z * .35) for x, _, z in rim]
        p.solid([rim, crown, middle], "turf", 1)
        for _ in range(22):
            x, z = r.uniform(-.78, .78), r.uniform(-.78, .78)
            p.block((x, 3.55, z), (.030, .045, .003), "turf", turn=r.uniform(0, 180), roll=r.uniform(-14, 14), shade=r.uniform(1.0, 1.5))
    piece("earth-pillar", "earth-pillar-cracked")(pillar)

    @piece("earth-collar")
    def earth_collar(p):
        """The ground it broke out of: clods and torn turf in a ring, up to 0.25 m high and 1.35 m from the middle; nothing collides with it."""
        r = p.random
        ring = []
        for out, y in ((1.42, -.08), (1.24, .05), (1.06, .16), (.90, .20)):
            row = []
            for i in range(28):
                a = TAU * i / 28
                near = max(abs(math.sin(a)), abs(math.cos(a))) ** .8
                far = (out / (1 if out > 1.2 else near)) * (1 + r.uniform(-.05, .05))
                row.append((far * math.sin(a), y + r.uniform(-.045, .045) * (y > 0), far * math.cos(a)))
            ring.append(row)
        p.solid(ring, "earth", 1, close=False)
        for i in range(26):
            a = TAU * i / 26 + r.uniform(-.08, .08)
            near = max(abs(math.sin(a)), abs(math.cos(a)))
            out = .95 / near ** .8 + r.uniform(0, .22)
            size = r.uniform(.09, .20)
            p.rock((out * math.sin(a), .06 + size * .3, out * math.cos(a)), (size, size * .72, size * .8), "earth" if i % 4 else "rock", 1, 4, (.72, .95), .06)
        for i in range(11):
            a = TAU * (i + .4) / 11
            out = 1.10 + r.uniform(0, .14)
            p.block((out * math.sin(a), .13, out * math.cos(a)), (.17, .022, .11), "turf", turn=math.degrees(-a) + r.uniform(-20, 20), tilt=r.uniform(-34, -14), rough=.03)

    @piece("earth-clod-a", "earth-clod-b", "earth-clod-c")
    def earth_clod(p, index):
        size = ((.20, .15, .17), (.13, .11, .14), (.17, .12, .12))[index]
        p.rock((0, 0, 0), size, "earth" if index < 2 else "rock", 2, 6, (.68, .92), .06)
        if index == 0:
            p.rock((0, .085, 0), (.17, .07, .145), "turf", 2, 5, (.75, .95), .05)

    # ------------------------------------------------------------ the quarry

    GAUGE = .9

    @piece("rail-a", "rail-b", "rail-c")
    def rail(p, index):
        """0.9 m of cart line along Z over the ground: two rails 0.9 m apart and the sleeper under them."""
        r = p.random
        for s in (-1, 1):
            p.block((s * GAUGE / 2, .125, 0), (.026, .045, .452), "iron", shade=1)
            p.block((s * GAUGE / 2, .164, 0), (.036, .010, .452), "worniron", shade=1)
            p.block((s * GAUGE / 2, .086, 0), (.055, .006, .452), "iron", shade=.9)
        turn = (1.5, -2.5, 4)[index]
        if index == 2:
            # A rotted one, half of it gone.
            p.block((-.32, .02, .02), (.40, .062, .10), "bark", turn=turn, rough=.03)
            p.block((.30, .005, .05), (.24, .05, .08), "bark", turn=9, roll=6, rough=.035)
        else:
            p.block((0, .025, 0), (.76, .058, .098), "bark" if index else "timber", turn=turn, rough=.016)
        for s in (-1, 1):
            for t in (-1, 1):
                p.block((s * GAUGE / 2 + t * .06, .092, .02), (.012, .012, .016), "iron", turn=turn)
        for _ in range(9):
            size = r.uniform(.035, .075)
            p.rock((r.uniform(-.62, .62), .0, r.choice((-1, 1)) * r.uniform(.16, .43)), (size, size * .6, size * .8), "rock", 1, 4, (.7, .95), .03)

    @piece("mine-cart")
    def mine_cart(p):
        """A loaded tub on the line, 1.6 m along Z, 1.1 m wide and 1.38 m high; its wheels stand on the rails."""
        def ring(y, x, z):
            return [(-x, y, -z), (x, y, -z), (x, y, z), (-x, y, z)]
        p.solid([ring(.50, .36, .62), ring(.62, .43, .70), ring(1.30, .53, .79)], "timber", smooth=False)
        for z in (-1, 1):
            for y in (.72, .92, 1.12):
                p.block((0, y, z * (.725 + (y - .72) * .13)), (.46 + (y - .72) * .15, .095, .016), "wood", tilt=z * 7)
        for x in (-1, 1):
            for y in (.72, .92, 1.12):
                p.block((x * (.452 + (y - .72) * .147), y, 0), (.016, .095, .71 + (y - .72) * .13), "wood", roll=-x * 8)
            for z in (-.66, 0, .66):
                p.beam((x * .425, .56, z), (x * .548, 1.31, z * 1.10), .034, .010, "iron")
            p.beam((x * .545, 1.335, -.80), (x * .545, 1.335, .80), .022, .028, "iron")
            p.beam((-.545, 1.335, x * .80), (.545, 1.335, x * .80), .022, .028, "iron")
            p.beam((x * .30, .47, -.80), (x * .30, .47, .80), .055, .055, "timber")
            p.turned((0, .47, x * .84), [(.055, -.02), (.055, .02)], "iron", 8, matrix=Matrix.Rotation(math.pi / 2, 4, "X"))
            p.pole((-.50, .40, x * .50), (.50, .40, x * .50), .030, "iron", 7)
            for z in (-.50, .50):
                p.turned((x * GAUGE / 2, .40, z), [(.235, -.035), (.235, .035)], "iron", 14, matrix=Matrix.Rotation(math.pi / 2, 4, "Y"), soft=False)
                p.turned((x * (GAUGE / 2 - .045), .40, z), [(.268, -.012), (.268, .012)], "worniron", 14, matrix=Matrix.Rotation(math.pi / 2, 4, "Y"), soft=False)
                p.turned((x * (GAUGE / 2 + .04), .40, z), [(.07, -.02), (.05, .02), (0, .02)] if x > 0 else [(0, -.02), (.05, -.02), (.07, .02)], "iron", 8, matrix=Matrix.Rotation(math.pi / 2, 4, "Y"))
        r = p.random
        p.block((0, 1.18, 0), (.50, .05, .74), "earth")
        for i in range(17):
            size = r.uniform(.13, .22)
            x, z = r.uniform(-.34, .34), r.uniform(-.58, .58)
            p.rock((x, 1.25 + .10 * (1 - abs(x) / .5) * (1 - abs(z) / .8), z), (size, size * .75, size * .9), "ore" if i % 3 == 0 else "rock", 1, 6, (.68, .95), .04)

    @piece("windlass")
    def windlass(p):
        """A hand winch over an old shaft, 2 m square: a planked collar round the dark, two trestles 1.7 m high along Z, the drum with its
        rope, cranks at both ends and a bucket at the shaft's mouth."""
        p.block((0, .02, 0), (.78, .02, .78), "void")
        for turn in (0, 90, 180, 270):
            with p.moved(place(turn=turn)):
                p.beam((-1.02, .11, .90), (1.02, .11, .90), .10, .11, "timber")
                p.beam((-.92, .29, .88), (.92, .29, .88), .085, .08, "timber")
        for z in (-1.2, 1.2):
            p.beam((-.52, 0, z), (-.05, 1.58, z), .065, .065, "timber")
            p.beam((.52, 0, z), (.05, 1.58, z), .065, .065, "timber")
            p.beam((-.36, .62, z), (.36, .62, z), .040, .055, "timber")
            p.block((0, 1.52, z), (.13, .14, .072), "timber")
            p.block((0, 1.52, z * 1.065), (.10, .10, .012), "iron")
            out = z * 1.13
            p.beam((0, 1.52, z), (0, 1.52, out + math.copysign(.10, z)), .024, .024, "iron")
            s = math.copysign(1, z)
            p.beam((0, 1.52, out + .08 * s), (.30 * s, 1.30, out + .08 * s), .018, .024, "iron")
            p.pole((.30 * s, 1.30, out + .06 * s), (.30 * s, 1.30, out + .34 * s), .026, "wood", 7)
        p.pole((0, 1.52, -1.14), (0, 1.52, 1.14), .13, "timber", 10)
        turns = 11
        for k in range(turns):
            z = -.28 + k * .052
            p.turned((0, 1.52, z), [(.150, -.026), (.172, 0), (.150, .026)], "rope", 10, matrix=Matrix.Rotation(math.pi / 2, 4, "X"))
        p.rope([(.16, 1.52, .20), (.16, .78, .20)], .022)
        with p.moved(place((.16, .40, .20))):
            for i in range(9):
                p.stave(.155, .175, TAU * i / 9 + .01, TAU * (i + 1) / 9 - .01, -.16, .20, "wood", 1, 0)
            for y in (-.10, .13):
                p.turned((0, y, 0), [(.176, -.016), (.182, -.016), (.182, .016), (.176, .016)], "iron", 9, open=True)
            p.turned((0, -.12, 0), [(.16, -.02), (.16, .02)], "wood", 9)
            p.rope([(-.17, .18, 0), (-.10, .33, 0), (0, .39, 0), (.10, .33, 0), (.17, .18, 0)], .010, "iron")
        for k, (x, z, turn) in enumerate(((1.28, .3, 20), (-1.25, -.5, 100), (1.2, -.75, 60))):
            p.rock((x, .06, z), (.17, .13, .14), "rock", 1, 6, (.7, .95), .04, turn)

    REACH, TIP = 6.80, 7.5

    @piece("derrick", tip=[0, TIP, REACH])
    def derrick(p):
        """The quarry's crane: a mast 8.5 m high, its boom from a metre up to 7.5 m high and 6.8 m out along +Z, stays, a hand winch at its
        foot, and a cut block in slings over the floor."""
        p.pole((0, -.3, 0), (0, 4.4, 0), .20, "logwood", 10, ends=1.08)
        p.pole((0, 4.35, 0), (0, 8.5, 0), .165, "logwood", 10, ends=1.12)
        for y in (.9, 4.38, 8.2):
            p.turned((0, y, 0), [(.215, -.05), (.225, 0), (.215, .05)], "iron", 12)
        heel, tip = Vector((0, 1.0, .22)), Vector((0, TIP, REACH))
        middle = heel.lerp(tip, .52)
        p.pole(heel, middle, .155, "logwood", 9, ends=.92)
        p.pole(middle, tip, .150, "logwood", 9, ends=1.0)
        way = (tip - heel).normalized()
        for t in (.02, .5, .985):
            c = heel.lerp(tip, t)
            p.pole(c - way * .06, c + way * .06, .172, "iron", 10)
        for turn in (0, 120, 240):
            with p.moved(place(turn=turn + 60)):
                p.beam((0, .10, .1), (0, .10, 1.65), .11, .11, "timber")
                p.beam((0, .16, 1.50), (0, 1.75, .16), .075, .075, "timber")
                p.rock((.12, .24, 1.45), (.24, .18, .22), "cutstone", 1, 6, (.7, .95), .03)
        # Stays: two lines to the boom's tip, two back to the wall behind.
        for s in (-1, 1):
            p.rope([(s * .05, 8.35, 0), (s * .05, 8.05, 2.4), (s * .05, 7.75, 4.8), (s * .05, TIP + .08, REACH)], .024)
            p.rope([(s * .05, 8.35, 0), (s * 1.0, 8.42, -2.2), (s * 1.9, 8.85, -4.45)], .024)
            p.block((s * 1.9, 8.85, -4.47), (.07, .07, .03), "iron")
        # The hand winch on the mast and its fall.
        p.pole((-.42, 1.28, -.34), (.42, 1.28, -.34), .10, "timber", 9)
        for s in (-1, 1):
            p.beam((s * .36, .92, -.10), (s * .36, 1.42, -.40), .035, .05, "timber")
            p.beam((s * .47, 1.28, -.34), (s * .47, 1.02, -.52 + .1 * s), .016, .02, "iron")
            p.pole((s * .47, 1.02, -.52 + .1 * s), (s * .68, 1.02, -.52 + .1 * s), .022, "wood", 6)
        for k in range(8):
            p.turned((-.16 + k * .045, 1.28, -.34), [(.108, -.022), (.128, 0), (.108, .022)], "rope", 9, matrix=Matrix.Rotation(math.pi / 2, 4, "Y"))
        p.rope([(0, 1.38, -.36), (0, 8.15, -.19)], .018)
        p.rope([(0, 8.15, .17), (0, TIP - .10, REACH - .1)], .018)
        p.turned((0, TIP - .18, REACH), [(.10, -.04), (.07, 0), (.10, .04)], "iron", 10, matrix=Matrix.Rotation(math.pi / 2, 4, "Y"))
        p.rope([(0, TIP - .2, REACH + .09), (0, 2.35, REACH)], .022)
        p.block((0, 2.28, REACH), (.05, .10, .035), "iron")
        block = (0, 1.10, REACH)
        with p.moved(place(block, 17)):
            p.block((0, 0, 0), (.50, .40, .35), "cutstone", bevel=.018, rough=.018, chips=2)
            for x in (-.26, .26):
                p.rope([(0, 1.12, 0), (x, .42, .37), (x, -.42, .37), (x, -.42, -.37), (x, .42, -.37), (0, 1.12, 0)], .016)

    @piece("cut-block-a", "cut-block-b", "cut-block-c")
    def cut_block(p, index):
        """A block as the masons leave it, 1.3 m long and 0.9 m wide and high, on the ground; the wedge holes of its split show."""
        p.block((0, .45, 0), (.65, .45, .45), "cutstone", bevel=.024, rough=.03, chips=3)
        for i in range(7):
            p.block((-.51 + i * .17, .86, .445), (.018, .055, .012), "cutdark")
        if index == 1:
            for i in range(6):
                p.block((-.40 + i * .16, .894, .10), (.022, .010, .028), "cutdark")
        if index == 2:
            for i, x in enumerate((-.3, .02, .33)):
                p.block((x, .93, -.12), (.017, .055, .017), "worniron", tilt=(-6, 4, 9)[i])

    @piece("spoil-heap")
    def spoil_heap(p):
        """What the carts tipped: a long mound of broken rock 9.4 m by 6.2 m and 2 m high along X, its foot sunk."""
        r = p.random
        n, rows = 26, []
        for k, (y, f) in enumerate(((-.5, 1.0), (.05, .93), (.55, .76), (1.05, .59), (1.5, .42), (1.80, .26), (1.96, .12))):
            row = []
            for i in range(n):
                a = TAU * i / n
                wobble = 1 + .09 * math.sin(a * 3 + 1) + .05 * math.sin(a * 7 + k)
                row.append((4.6 * f * wobble * math.sin(a), y + r.uniform(-.07, .07) * (k > 0), 3.0 * f * wobble * math.cos(a)))
            rows.append(row)
        p.solid(rows, "spoil", 1)
        for i in range(120):
            a, f = r.uniform(0, TAU), math.sqrt(r.uniform(.02, 1.05))
            y = max(0, 1.98 * (1 - (f / .99) ** 1.25))
            size = r.uniform(.12, .42) * (.7 + .5 * f)
            p.rock((4.5 * f * math.sin(a), y + size * .10, 2.95 * f * math.cos(a)), (size, size * .62, size * .8), "rock" if i % 5 else "cutstone", 1, 6, (.66, .95), .04)

    # ------------------------------------------------------------ camps

    def tent(p, index):
        """A ridge tent over the zone's own: 3 m wide and deep and 2.2 m high, its ridge along Z, its door towards +Z."""
        r = p.random
        half, high, deep = 1.49, 2.17, 1.47
        ridge = lambda v: high - .05 * math.sin(math.pi * v)
        for s in (-1, 1):
            def slope(u, v, s=s):
                sag = .055 * math.sin(math.pi * u) * (.4 + .6 * abs(math.sin(math.pi * v * 2)))
                return (s * (half * u - sag * .8 * (1 - u)), ridge(v) * (1 - u) - sag, -deep + 2 * deep * v)
            p.cloth((lambda u, v: slope(1 - u, v)) if s < 0 else slope, 5, 6, "canvas", .022, r.uniform(.90, 1.02))
            # A dyed hem along the ground, where the weather and the boots are.
            def hem(u, v, s=s):
                x, y, z = slope(.80 + .19 * u, v)
                return (x + s * .012, y + .012, z)
            p.cloth((lambda u, v: hem(1 - u, v)) if s < 0 else hem, 1, 6, "redcloth" if index == 0 else "burlap", .012, 1)
        # Closed behind, a flap thrown back in front, the dark inside.
        p.cloth(lambda u, v: ((half - 2 * half * u) * (1 - v), high * v, -deep + .02 - .03 * math.sin(math.pi * u) * (1 - v)), 4, 3, "canvas", .02, .86)
        p.cloth(lambda u, v: ((-half + 2 * half * u) * (1 - v), high * v * .985, deep - .30), 2, 2, "void", .008, 1)
        p.cloth(lambda u, v: ((-half + half * .80 * u) * (1 - v), high * v, deep - .02 - .03 * math.sin(5 * u) * (1 - v)), 3, 3, "canvas", .02, .95)
        p.cloth(lambda u, v: ((half - half * .52 * u * (1 - v * .3)) * (1 - v) + .02 * u, high * v, deep - .01 + .18 * u * (1 - v)), 3, 3, "canvas", .02, 1.0)
        for z in (-deep - .02, deep + .02):
            p.pole((0, 0, z), (0, high + .22, z), .040, "logwood", 6)
        p.pole((0, high - .02, -deep - .12), (0, high - .02, deep + .16), .034, "logwood", 6)
        for s in (-1, 1):
            for z in (-1.30, 0, 1.30):
                low = (s * (half + .28), .02, z * 1.08)
                p.rope([(s * half * .60, high * .41, z), low], .009)
                p.pole((low[0] - s * .02, .13, low[2]), (low[0] + s * .05, -.10, low[2]), .018, "wood", 5)
        if index == 0:
            p.cloth(lambda u, v: (.03 + .52 * u, high + .20 - .34 * v * (1 - .55 * u) - .05 * u, deep + .03 + .04 * math.sin(4 * u)), 3, 1, "redcloth", .008, 1.1)
        else:
            for k, (u, v) in enumerate(((.45, .3), (.6, .72))):
                x, y, z = half * u + .03, high * (1 - u) + .03, -deep + 2 * deep * v
                p.block((x, y, z), (.17, .010, .15), "burlap", roll=math.degrees(math.atan2(high, half)))
            p.rock((-1.25, .13, 1.72), (.22, .15, .15), "burlap", 2, 3, (.82, .96), .05, 30)
            p.pole((.75, .10, 1.62), (1.35, .10, 1.74), .11, "blue", 9)
            for t in (.2, .8):
                p.pole((.75 + .6 * t - .012, .10, 1.62 + .12 * t), (.75 + .6 * t + .012, .10, 1.625 + .12 * t), .116, "leather", 9)
    piece("tent", "tent-worn")(tent)

    @piece("campfire", flame=[0, .16, 0])
    def campfire(p):
        """Stones round ash and embers, burnt logs across; 1.2 m wide and no higher than a foot steps over."""
        r = p.random
        for i in range(11):
            a = TAU * i / 11 + r.uniform(-.09, .09)
            size = r.uniform(.10, .145)
            p.rock((.52 * math.sin(a), .045, .52 * math.cos(a)), (size, size * .72, size * .85), "stone" if i % 3 else "sooty", 2, 6, (.7, .95), .03)
        p.turned((0, -.01, 0), [(.46, 0), (.34, .035), (.16, .055), (0, .06)], "ash", 12, 1)
        for i in range(7):
            a = TAU * i / 7 + r.uniform(-.2, .2)
            out = r.uniform(.33, .44)
            p.pole((out * math.sin(a), .055, out * math.cos(a)), (.05 * math.sin(a), .17 + .02 * (i % 3), .05 * math.cos(a)), .043, "char", 7, cap="ember" if i % 2 else "char")
        for i in range(15):
            a, out = r.uniform(0, TAU), r.uniform(.03, .25)
            size = r.uniform(.022, .045)
            p.rock((out * math.sin(a), .060, out * math.cos(a)), (size, size * .7, size), "ember", 1, 4, (.7, .95), .04)

    @piece("mine-entrance")
    def mine_entrance(p):
        """An old adit's mouth, 6 m wide and 4.2 m high, its rock behind it at -Z: a first frame at 0.2 m, a second at 0.95 m, lagging
        boards over them, raking props, and the two boards that once nailed it shut."""
        r = p.random
        w, h, d = 3.0, 4.2, .5
        p.block((0, h * .45, -.10), (w * .74, h * .45, .30), "void")
        # The first set inside the mouth, further and further into the dark.
        for k, z in enumerate((.18, .02)):
            shrink = 1 - .07 * k
            for s in (-1, 1):
                p.beam((s * w * .66 * shrink, 0, z + .03), (s * w * .62 * shrink, h * .80 * shrink, z + .03), .12, .11, "timber", shade=.42 - .16 * k)
            p.beam((-w * .70 * shrink, h * .80 * shrink, z + .03), (w * .70 * shrink, h * .80 * shrink, z + .03), .10, .12, "timber", shade=.40 - .15 * k)
        for s in (-1, 1):
            p.pole((s * w * .80, -.2, d * .4), (s * w * .765, h - .35, d * .4), .265, "logwood", 10, ends=1.04)
            p.pole((s * w * .715, -.2, d + .45), (s * w * .69, h * .82, d + .45), .165, "logwood", 9, ends=1.05)
            p.pole((s * (w + .5), -.05, d + .80), (s * w * .74, h * .60, d + .47), .092, "logwood", 7)
            for i in range(4):
                size = (.62, .44, .36, .28)[i]
                p.rock((s * (w + .42 - i * .10), size * .32, d * .5 + (0, .55, -.1, .72)[i]), (size, size * .72, size * .85), "rock", 2, 8, (.66, .93), .035)
        p.pole((-w * .97, h - .22, d * .4), (w * .97, h - .22, d * .4), .285, "logwood", 10, ends=.95)
        p.pole((-w * .84, h * .87, d + .45), (w * .84, h * .87, d + .45), .175, "logwood", 9, ends=.95)
        p.beam((-w * .76, h * .725, d * .42), (w * .76, h * .725, d * .42), .10, .11, "timber")
        for i in range(5):
            y = h * .87 + .22 + i * .15
            p.block((0, y, d * .62 - i * .03), (w * (.90 - .035 * i), .072, .035), "wood", roll=r.uniform(-.7, .7), tilt=-28, rough=.012)
        for s in (-1, 1):
            for y in (h - .22, h * .72):
                p.block((s * w * .775, y, d * .4 + .29), (.10, .16, .012), "iron")
        p.beam((-w * .62, h * .55, d + .66), (w * .62, h * .62, d + .66), .022, .105, "wood", rough=.012)
        p.beam((-w * .62, h * .12, d + .68), (w * .05, h * .35, d + .70), .022, .100, "wood", rough=.016)
        for x, y in ((-w * .60, h * .553), (w * .60, h * .617), (-w * .60, h * .127)):
            for dx in (-.05, .05):
                p.turned((x + dx, y, d + .69), [(.016, 0), (0, .012)], "iron", 6, matrix=Matrix.Rotation(math.pi / 2, 4, "X"))
        # A dead lantern on a nail.
        p.pole((w * .715, h * .60, d + .62), (w * .715, h * .60, d + .80), .012, "iron", 5)
        p.turned((w * .715, h * .60 - .34, d + .77), [(.075, 0), (.080, .02), (.060, .05), (.060, .20), (.085, .22), (.03, .29), (0, .30)], "iron", 8)

    # ------------------------------------------------------------ the raiders' stockade

    @piece("palisade-a", "palisade-b")
    def palisade(p, index):
        """2.4 m of stockade along X: four sharpened trunks 0.6 m through, 3 m high to the shoulder, tied by two rails."""
        r = p.random
        for i in range(4):
            x = -.9 + i * .6
            high = 2.78 + r.uniform(0, .40)
            lean = r.uniform(-.012, .012)
            p.pole((x, -.5, 0), (x + lean, high, 0), .296, "logwood", 9, r.uniform(.82, 1.08), ends=1.0)
            p.pole((x + lean, high - .002, 0), (x + lean * 1.2 + r.uniform(-.03, .03), high + .56, 0), .010, "split", 9, 1, ends=28.5)
        for y in (.92, 2.3):
            for z in (-1, 1):
                p.pole((-1.2, y + r.uniform(-.03, .03), z * .315), (1.2, y + r.uniform(-.03, .03), z * .315), .060, "logwood", 6)
            for x in (-.6, .6):
                p.turned((x, y, 0), [(.085, -.40), (.085, .40)], "rope", 6, matrix=Matrix.Rotation(math.pi / 2, 4, "X") @ Matrix.Diagonal((.6, 1.1, 1, 1)))

    @piece("gate-post")
    def gate_post(p):
        """A gate's post: a trunk 0.8 m through, 4 m high and sharpened above, bound with iron."""
        p.pole((0, -.5, 0), (0, 4.0, 0), .39, "logwood", 11, ends=1.02)
        p.pole((0, 3.995, 0), (0, 4.70, 0), .012, "split", 11, ends=32)
        for y in (.5, 1.8, 3.45):
            p.turned((0, y, 0), [(.400, -.075), (.414, -.06), (.414, .06), (.400, .075)], "iron", 11, soft=False)

    @piece("gate-beam", lantern=[0, 2.95, 0])
    def gate_beam(p):
        """What lies across two posts 5.2 m apart: a beam at 3.65 m, a lantern on a chain, a red cloth on either side."""
        p.pole((-2.85, 3.65, 0), (2.85, 3.62, 0), .215, "logwood", 9, ends=.95)
        for s in (-1, 1):
            p.turned((s * 2.6, 3.64, 0), [(.24, -.10), (.24, .10)], "rope", 10, matrix=Matrix.Rotation(math.pi / 2, 4, "Y"))
            p.cloth(lambda u, v: (s * 1.55 - .36 + .72 * u, 3.52 - v * (1.15 + .20 * math.sin(math.pi * u)), .225 + .03 * math.sin(5 * u + v * 3)), 3, 4, "redcloth", .014, 1)
            p.rope([(s * 1.55 - .40, 3.52, .225), (s * 1.55 + .40, 3.52, .225)], .02, "wood")
        p.chain((0, 3.42, 0), (0, 3.18, 0), .06, .009)
        p.turned((0, 2.76, 0), [(.12, 0), (.13, .03), (.10, .05)], "iron", 8)
        p.turned((0, 2.81, 0), [(.085, 0), (.095, .12), (.085, .24)], "glow", 8)
        p.turned((0, 3.05, 0), [(.15, 0), (.10, .07), (.03, .12), (0, .13)], "iron", 8)
        for i in range(4):
            a = TAU * (i + .5) / 4
            p.pole((.105 * math.sin(a), 2.79, .105 * math.cos(a)), (.105 * math.sin(a), 3.07, .105 * math.cos(a)), .008, "iron", 4)

    # ------------------------------------------------------------ farm and shore

    @piece("crop-ridge")
    def crop_ridge(p):
        """2.09 m of a ridged field row along X, 0.56 m wide and 0.14 m high: soil, clods and weeds."""
        r, rows = p.random, []
        steps = 6
        for k in range(steps + 1):
            x = -1.045 + 2.09 * k / steps
            wave = 0 if k in (0, steps) else r.uniform(-.018, .018)
            rows.append([(x, -.08, -.30), (x, .03, -.25 + wave), (x, .13 + wave, -.10), (x, .14 + wave, .08), (x, .04, .25 + wave), (x, -.08, .30)])
        p.solid(rows, "soil", 1)
        for _ in range(9):
            size = r.uniform(.03, .06)
            p.rock((r.uniform(-1, 1), .06, r.choice((-1, 1)) * r.uniform(.14, .27)), (size, size * .7, size), "soil", 1, 4, (.7, .95), .06, shade=r.uniform(.8, 1.3))

    @piece("dock-a", "dock-b")
    def dock(p, index):
        """2 m of jetty along X, 1.8 m wide, its deck 0.39 m over the ground the zone gives it; piles go down 1.5 m."""
        r = p.random
        for i in range(8):
            wide = r.uniform(.112, .120)
            p.block((-.875 + i * .25, .345 + r.uniform(-.006, .006), r.uniform(-.03, .03)), (wide, .040, .90), "greywood", turn=r.uniform(-.8, .8), rough=.010, grain=2)
        for z in (-.62, 0, .62):
            p.beam((-1.0, .245, z), (1.0, .245, z), .055, .060, "timber")
        x = (-.55, .55)[index]
        for z in (-.80, .80):
            p.pole((x, -1.5, z), (x, .80 + r.uniform(-.06, .08), z), .105, "logwood", 8, cap="split")
            p.turned((x, .62, z), [(.112, -.05), (.122, 0), (.112, .05)], "rope", 9)
        p.beam((x, .12, -.95), (x, .12, .95), .06, .075, "timber")

    @piece("loading-dock")
    def loading_dock(p):
        """The mill's loading dock, 3 m square and 1.5 m high: coursed stone under an oak deck."""
        r = p.random
        p.block((0, .69, 0), (1.47, .69, 1.47), "ashlar", grain=1)
        for x in (-1, 1):
            for z in (-1, 1):
                for k in range(3):
                    p.block((x * (1.40 - .02 * (k % 2)), .23 + k * .46, z * (1.40 - .02 * ((k + 1) % 2))), (.105, .222, .105), "stone", bevel=.02, rough=.008)
        for i in range(12):
            p.block((-1.375 + i * .25, 1.452, 0), (.119, .046, 1.50), "greywood", rough=.008, grain=2)
        for s in (-1, 1):
            p.beam((-1.50, 1.36, s * 1.44), (1.50, 1.36, s * 1.44), .06, .055, "timber")

    def ramp(p, wide, high, long, paint):
        """A ramp rising towards +Z in its box: a stone wedge under a plank way."""
        lean = math.atan2(high, 2 * long)
        way = math.hypot(high, 2 * long)
        w = wide - .02
        p.solid([[(-w, -.2, -long), (-w, -.02, -long), (-w, high - .05, long), (-w, -.2, long)], [(w, -.2, -long), (w, -.02, -long), (w, high - .05, long), (w, -.2, long)]], "ashlar", 1, smooth=False)
        count = max(2, round(way / .24))
        with p.moved(place((0, high / 2 + .018, 0), tilt=math.degrees(lean) * -1)):
            if paint == "stone":
                for i in range(count):
                    for s in (-1, 1):
                        p.block((s * wide * .47, 0, -way / 2 + way * (i + .5) / count), (wide * .46, .035, way / count / 2 - .008), "stone", bevel=.012, rough=.008)
            else:
                for i in range(count):
                    p.block((0, 0, -way / 2 + way * (i + .5) / count), (wide * .94, .030, way / count / 2 - .006), "greywood", rough=.008, grain=0)
                    if i % 2:
                        p.block((0, .034, -way / 2 + way * (i + .5) / count), (wide * .80, .008, .022), "timber", grain=0)
                for s in (-1, 1):
                    p.beam((s * (wide - .035), .02, -way / 2), (s * (wide - .035), .02, way / 2), .035, .055, "timber")
    piece("ramp-cart")(lambda p: ramp(p, 1.0, 1.5, 2.5, "wood"))
    piece("ramp-chute")(lambda p: ramp(p, 1.0, 1.5, .43, "stone"))
    piece("ramp-jetty")(lambda p: ramp(p, 1.0, .4, .5, "wood"))

    @piece("headstone-a", "headstone-b", "headstone-c")
    def headstone(p, index):
        """A grave: a dressed stone 0.6 m wide, 0.2 m thick and 1 m high, and the mound before it."""
        r = p.random
        half, top = .29, (.72, .80, .74)[index]
        arc = []
        for k in range(9):
            a = math.pi * k / 8
            if index == 1:
                arc.append((half * math.cos(a) * (1 if k in (0, 8) else .80), top + .20 * math.sin(a) ** .7))
            else:
                arc.append((half * math.cos(a), top + (.27 if index == 0 else .22) * math.sin(a)))
        outline = [(-half - .01, -.3), (half + .01, -.3)] + arc
        with p.moved(place(tilt=(2, -3, 5)[index], roll=(1.5, -2, 3)[index])):
            p.solid([[(x * s, (y if y < 0 else y * s ** .5), z) for x, y in outline] for z, s in ((-.085, .955), (-.068, 1), (.068, 1), (.085, .955))], "stone", 1.05, smooth=False)
            p.solid([[(x * .74, .20 + (y - .20) * .84 if y > 0 else .16, z) for x, y in outline] for z in (.080, .0885)], "stone", .82, smooth=False)
            if index != 1:
                p.block((0, .62, .092), (.022, .16, .006), "stone", shade=1.1)
                p.block((0, .67, .092), (.095, .022, .006), "stone", shade=1.1)
            else:
                for y in (.44, .54, .64):
                    p.block((0, y, .092), (.13, .012, .004), "stone", shade=.6)
        rows = []
        for y, f in ((-.10, 1), (.05, .90), (.12, .62), (.145, .25)):
            rows.append([(.33 * f * math.sin(a) * (1 + .05 * math.sin(4 * a)), y, .72 + .58 * f * math.cos(a)) for a in [TAU * i / 14 for i in range(14)]])
        p.solid(rows, "turf" if index else "soil", .9)

    # ------------------------------------------------------------ boards and stones of the simulation's own lengths

    @piece("board-a", "board-b", unit=[1.0, .125, .05])
    def board(p, index):
        """A sawn board to be stretched: the game scales it to half extents of its own, so it fills a cube of one either way."""
        r = p.random
        rings = []
        for x in (-1, -.985, -.4, .3, .985, 1):
            nip = .92 if abs(x) == 1 else 1
            rings.append([(x, y * .125 * nip * (1 - r.uniform(0, .05)), z * .05 * nip) for y, z in ((-1, -1), (1, -1), (1, 1), (-1, 1))])
        p.solid(rings, "wood" if index else "greywood", 1, smooth=False)
        for x in (-.93, .93):
            for y in (-.06, .06):
                p.turned((x, y, .046), [(.013, 0), (.010, .0035), (0, .004)], "iron", 5, matrix=Matrix.Rotation(math.pi / 2, 4, "X"))

    @piece("seal-stone", unit=[1.0, 1.0, .2])
    def seal_stone(p):
        """A vault's seal, carved with the shrine's wave; stretched to its doorway like the boards."""
        p.block((0, 0, 0), (1, 1, .17), "stone", bevel=.03)
        for s in (-1, 1):
            face = Matrix.Rotation(-s * math.pi / 2, 4, "X")
            p.turned((0, .1, s * .165), [(.62, 0), (.60, .03), (.52, .03), (.50, .01), (.40, .01), (.38, .03), (.31, .03), (.29, .01), (0, .01)] if s > 0 else [(.62, 0), (.60, .03), (.52, .03), (.50, .01), (0, .01)], "stone", 20, 1.1, face)
            for x in (-.82, .82):
                p.block((x, 0, s * .175), (.055, .92, .022), "stone", shade=1.12)

    # ------------------------------------------------------------ watchtowers

    @piece("tower-wall", "tower-wall-slit")
    def tower_wall(p, index):
        """2 m of a tower's face, 2 m high, its face at Z = 0 towards +Z: coursed blocks, 0.25 m thick behind."""
        if not index:
            p.block((0, 1, -.125), (1, 1, .125), "ashlar", grain=1)
            return
        for x in (-.57, .57):
            p.block((x, 1, -.125), (.43, 1, .125), "ashlar", grain=1)
        p.block((0, .22, -.125), (.14, .22, .125), "ashlar", grain=1)
        p.block((0, 1.80, -.125), (.14, .20, .125), "ashlar", grain=1)
        p.block((0, 1, -.20), (.15, .62, .02), "void")
        p.block((0, .47, .01), (.26, .055, .06), "stone", bevel=.012)
        p.block((0, 1.62, .01), (.28, .08, .05), "stone", bevel=.012)

    @piece("tower-band")
    def tower_band(p):
        """2 m of moulding along a tower's face, its middle at the origin: the plinth, the string course and the cornice."""
        for x in (-.5, .5):
            p.block((x, 0, .02), (.497, .14, .10), "stone", bevel=.03, rough=.006)

    @piece("tower-merlon")
    def tower_merlon(p):
        """One tooth of the battlements, 0.84 m wide and deep, 0.9 m high from its foot."""
        p.block((0, .40, 0), (.42, .40, .42), "ashlar", grain=1)
        p.block((0, .85, 0), (.45, .055, .45), "stone", bevel=.02)

    @piece("tower-deck")
    def tower_deck(p):
        """2 m square of a tower's top, its walked face the origin's height."""
        r = p.random
        for i in range(3):
            for j in range(3):
                p.block((-.667 + i * .667, -.06, -.667 + j * .667), (.329, .06, .329), "stone", bevel=.012, rough=.005, shade=r.uniform(.8, 1.05))

    @piece("tower-door")
    def tower_door(p):
        """A tower's door, 3.2 m wide and 4 m high on the ground, its back at Z = 0: a shut double leaf in a dressed frame."""
        for s in (-1, 1):
            for k in range(6):
                p.block((s * 1.82, .36 + k * .70, .09), (.28 - .04 * (k % 2), .345, .11), "stone", bevel=.018, rough=.006)
            for i in range(6):
                p.block((s * (.135 + i * .262), 2.0, .075), (.127, 2.0, .035), "timber", grain=1)
            for y in (.7, 2.0, 3.3):
                p.block((s * .80, y, .118), (.76, .055, .010), "iron")
                for i in range(5):
                    p.turned((s * (.20 + i * .30), y, .126), [(.028, 0), (.018, .014), (0, .018)], "iron", 6, matrix=Matrix.Rotation(-math.pi / 2, 4, "X") @ Matrix.Rotation(math.pi, 4, "X"))
            p.rope([(s * .16, 1.85, .14), (s * .11, 1.72, .17), (s * .16, 1.62, .175), (s * .21, 1.72, .17), (s * .16, 1.85, .14)], .014, "iron")
        for k in range(7):
            p.block((-1.80 + k * .60, 4.24, .09), (.295, .24, .12 + (.03 if k == 3 else 0)), "stone", bevel=.018, rough=.005)

    @piece("turret-storey")
    def turret_storey(p):
        """2 m of a round corner turret, 1 m in radius: the game widens it."""
        p.turned((0, 0, 0), [(.995, 0), (.995, 2.0)], "ashlarround", 16, 1)

    @piece("turret-roof")
    def turret_roof(p):
        """Its corbel and its slates: from 1 m in radius at the foot to 1.32 m under the eaves, a cone 4 m high in all."""
        p.turned((0, 0, 0), [(1.0, 0), (1.10, .10), (1.28, .22), (1.30, .40), (1.10, .40)], "stone", 16, 1)
        for i in range(8):
            t, s = i / 8, (i + 1) / 8
            r0, r1 = 1.36 * (1 - t) + .02, 1.36 * (1 - s) + .02
            y0, y1 = .40 + 3.6 * t, .40 + 3.6 * s
            p.turned((0, 0, 0), [(r0 - .02, y0 - .02), (r0, y0), (r1 + .02, y1)], "slate", 16, 1, soft=False)
        p.turned((0, 3.96, 0), [(.06, 0), (.05, .12), (.10, .18), (.05, .26), (.012, .32), (.010, .85), (0, .86)], "iron", 7)

    @piece("banner")
    def banner(p):
        """A watch's long banner, 1.5 m wide and 3.6 m long, hanging from its rod at the origin, 6 cm before the wall."""
        p.pole((-.85, 0, .10), (.85, 0, .10), .035, "wood", 7)
        for s in (-1, 1):
            p.beam((s * .70, .02, 0), (s * .70, .02, .12), .018, .03, "iron")
        p.cloth(lambda u, v: (-.74 + 1.48 * u, -.03 - v * (3.1 + .50 * (1 - abs(2 * u - 1))), .10 + .05 * math.sin(6 * u + 1) * v), 6, 6, "bluecloth", .014, 1)
        with p.moved(place((0, -1.35, .165))):
            p.block((0, 0, 0), (.20, .20, .012), "cream", roll=45)
            p.block((0, 0, .008), (.12, .12, .010), "bluecloth", roll=45)

    @piece("windmill-sails")
    def windmill_sails(p):
        """A mill's four sails about their hub, turning about Z in front of it: 6.2 m to each tip, laths and canvas on the trailing side."""
        p.pole((0, 0, -.45), (0, 0, .30), .20, "timber", 10)
        p.turned((0, 0, .16), [(.26, -.06), (.26, .06)], "iron", 10, matrix=Matrix.Rotation(math.pi / 2, 4, "X"))
        for arm in range(4):
            with p.moved(place(roll=90 * arm)):
                p.beam((0, .05, .05 + .03 * (arm % 2)), (0, 6.2, .05), .085, .070, "timber")
                for i in range(11):
                    y = 1.35 + i * .46
                    p.block((.55, y, .06), (.60, .022, .018), "wood", grain=0)
                for x in (-.05, .60, 1.13):
                    p.block((x, 3.65, .085), (.020, 2.35, .016), "wood", grain=1)
                p.cloth(lambda u, v: (.06 + 1.06 * u, 1.28 + 4.72 * v, .125 + .055 * math.sin(math.pi * u) * (1 + .4 * math.sin(9 * v))), 3, 8, "canvas", .012, .95)

    @piece("wall-torch", flame=[0, .02, 0])
    def wall_torch(p):
        """A pitched torch in an iron bracket; the wall is 0.3 m behind, the flame's foot the origin."""
        p.pole((0, -.72, -.02), (0, -.10, 0), .034, "timber", 7)
        p.turned((0, -.16, 0), [(.045, 0), (.075, .06), (.080, .15), (.060, .19), (0, .20)], "burlap", 9, .5)
        for y in (-.20, -.08):
            p.turned((0, y, 0), [(.072, -.012), (.084, -.012), (.084, .012), (.072, .012)], "iron", 9, open=True)
        for i in range(4):
            a = TAU * (i + .5) / 4
            p.beam((.080 * math.sin(a), -.22, .080 * math.cos(a)), (.100 * math.sin(a), .06, .100 * math.cos(a)), .010, .008, "iron")
        p.beam((0, -.36, -.30), (0, -.34, -.04), .018, .022, "iron")
        p.beam((0, -.62, -.30), (0, -.40, -.10), .012, .014, "iron")
        p.block((0, -.46, -.295), (.055, .20, .012), "iron")
        p.turned((0, -.36, 0), [(.036, -.02), (.048, -.02), (.048, .02), (.036, .02)], "iron", 8, open=True)

    # ------------------------------------------------------------ thrown

    @piece("bomb", fuse=[0, .30, 0])
    def bomb(p):
        """A black powder ball 0.26 m through on the ground, its fuse alight."""
        p.turned((0, 0, 0), [(0, 0), (.085, .025), (.125, .09), (.128, .15), (.095, .225), (.045, .252), (.045, .275), (0, .275)], "iron", 14)
        p.rope([(0, .27, 0), (.02, .30, .01), (.05, .325, .01)], .010)
        p.turned((.05, .32, .01), [(0, 0), (.018, .012), (.010, .03), (0, .04)], "glow", 6)

    @piece("flask")
    def flask(p):
        """A Rogue's flask of green poison, stoppered."""
        p.turned((0, 0, 0), [(0, 0), (.065, .010), (.088, .06), (.078, .115), (.030, .155), (.026, .20), (.034, .205), (0, .205)], "poison", 12)
        p.turned((0, .19, 0), [(.024, 0), (.028, .045), (0, .05)], "wood", 7)
        p.turned((0, .155, 0), [(.034, -.010), (.038, 0), (.034, .010)], "rope", 8)

    @piece("smoke-bomb")
    def smoke_bomb(p):
        p.turned((0, 0, 0), [(0, 0), (.065, .02), (.098, .07), (.100, .115), (.070, .175), (.030, .195), (0, .195)], "clay", 12, .55)
        p.turned((0, .19, 0), [(.034, 0), (.030, .03), (0, .034)], "canvas", 7)
        for turn in (0, 90):
            with p.moved(place(turn=turn)):
                p.rope([(.0, .19, .0), (.096, .13, 0), (.102, .08, 0), (.055, .012, 0)], .006)

    return made
