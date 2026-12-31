# Walk-in building presentation

Both clients use `mmorpg-presentation::buildings::WalkIn` for entry transforms,
door animation, roof hiding and interior camera distance. The inn and Marshal's
house use the same room volumes as cottages. Their floor plans and ceiling
heights define the room. Generated wall and furniture boxes from
`structures::walk_in_parts` retract the camera in each building's local frame.
Both keep outdoor daylight and their existing lights.

## Barrowdown mausoleum

East of Cobb’s diggings, the mausoleum faces west at X 438 m, Z 586 m.
Enter through the open porch. The sarcophagus, columns, lintel and walls are
solid. Both clients draw the body and detachable roof from the same
`monuments.kit` release. The roof remains solid when hidden.

Add another placement to [kit-rooms.json](../content/greyhaven/authoring/kit-rooms.json).
Give it a unique collider ID, an absolute position in centimetres and a
quarter turn about +Y. Run `python3 content/greyhaven/authoring/collision.py`
against the fetched bundles. Its `kit_rooms()` pass emits the descriptor
excerpt and placements for both clients and a separate collision file for the
zone. Review the floor height and approach on the chosen terrain. New room
types also need a matching building spec and both entries in the client bundle
list. The generated mesh bounds keep scenery relief and scatter clear.

The room volume, including its vertical bounds, decides whether the roof hides;
the porch and stepped footprint do not. Both entries retain the same transform,
and no door or synthetic door ID is required. The shared camera boom clips its
sight line against the actual authored wall, column and furnishing boxes, leaving
0.3 m clearance. It preserves ordinary orbit heading, pitch and user zoom, pulls
in immediately when required to avoid showing an obstructing wall, and eases back
out at the normal zoom rate. Reduced motion restores distance immediately.
Selective wall fading is a later improvement, as approved in Atlas 6.3.i714.

The Greyhaven inn and Marshal's home have authoritative closed roof meshes in `mmorpg-core`
(IDs 148 and 199). Each is generated from its bundle's drawn roof and ceiling boards (#683,
`content/greyhaven/authoring/collision.py`, [STATIC_COLLISION.md](STATIC_COLLISION.md)): one
hull that follows the pitched outer roof out to its eaves and extends down to the ceiling
boards; the enclosed attic is not traversable. These static shapes
remain solid even when `WalkIn` hides the roof and ceiling for the indoor camera. Entering
and leaving still requires the open doorway, and jumping or mantling cannot use the
cutaway as a hole. The cutaway is limited to feet below the actual ceiling, so a
character above the roof cannot make it disappear. The zone content hash and recovery
include both meshes.

An interior presenter also supplies sky occlusion / exposure (`lighting`) and a
steady warm 1,800 lm lamp above the room centre (`light`). Only an enclosed room
that no daylight reaches (the mausoleum) darkens the scene as a cave does. A
walk-in cottage or farmhouse leaves the world's light, exposure and grade alone
(#1878): its roof is cut away for the camera and its doorway and windows stand
open, so stepping in or out changes nothing but its lamp. The browser building
collection composes these with scenery lights; the native world uses the same
building collection as its camera and draws. New placements must enter that
shared collection so their transforms, room, camera and lighting stay together.

The walk-in cottages (#843, #847) and farmhouses (#886) are bundle-less specs
(`Spec::cottage`) over `greyhaven_vale::cottages`: the room is the whole footprint inside
the kit's walls (a farmhouse's hall and chamber both), the camera's obstacles are the bounds
of the kit's walls, corner posts, hearth and partition up to the eaves and the furniture's
boxes (`Plan::boxes`), and `outpost_kit::cottage_roofs` hides the roof, verge, gable and
chimney modules while the viewer stands inside. Their authoritative walls, gables, roof and
chimney are the kit's own collision, generated from its art (#683,
[static collision](STATIC_COLLISION.md)); a farmhouse's leave both its front doorway and its
partition's doorway free.

The Rust building tests use the generated release descriptor, including a
rotated room. The world traversal test approaches from Cobb’s side, crosses
the threshold, stops at the sarcophagus and walks out again.
