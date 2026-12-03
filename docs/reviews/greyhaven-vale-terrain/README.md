# Greyhaven Vale hills and farm clearings

![Before and after maps and the change in authoritative terrain height](height-comparison.jpg)

The comparison uses the zone's 4 m ground before and after #1300. Wooded outlines, roads and
rivers come from the regional design. The largest rise is 42 m on the east side of the Greywater.

![Conifers on the rounded hill behind the West Hamlet's open crop fields](west-hamlet-woodland.jpg)

The West Hamlet fields are still open below the Southwood shoulder. The native client's camera
is at `[-142, 10.73, 344]` m, looking toward `[-295, 52.14, 377]` m.

![The Greyhaven keep and palisaded village from the top of the Millbrook Climb](millbrook-looking-back.jpg)

From the top of the Millbrook Climb the keep is visible beneath the western hills. The near rim
and the waterfall face remain distinct. The native camera is at `[59, 13.5, 30]` m, looking at
`[12, 2.5, 26]` m. Both captures use the regenerated nature dressing.

In the built game on Chromium WebGL2, movement commands took a player from the regular Outpost
spawn through the east gate, around the Millbrook hairpin and to the farmyard at `[63.63, 32.81]` m.
The player arrived on the 11 m terrace without jumping or teleporting. Chromium reported no page
errors. The before-and-after ground audit found identical heights at 4,411 sampled road points,
1,893 river points and 2,775 fixed dressing placements. All existing collider, spawn and NPC IDs
and horizontal positions matched. Delving Heights' adoption check confirmed the original source
and refinement bytes and all 2,029 exact-protected samples.

The Eastwater Fen wolf meadow and its northern approach stay open at the foot of the backhill.
The map groups all three wolf posts in the Fen. The eastern shoulder rises gradually enough to
walk. The solo Ranger firing-line and Druid/Ranger co-op tests pass on this ground.

Shared conventions revision `d3f519264c4de4f086d19a1c704de47fba37c5a4`.
