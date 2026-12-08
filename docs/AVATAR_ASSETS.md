# Avatar assets

Players wear garment-library outfits fitted to their generic body. Named residents and humanoid enemies use Ranger appearance presets. The shared presenter keeps units hidden while their imported model loads. The Mirefin Lurker, the Hill Ogre and raised skeletons are the `greyhaven-monsters` kit's models (#1704): each stands on its glTF origin fitted by its body height, draws the level of detail its distance and the graphics preset choose, and plays its own fight clips (a skeleton rises in `Raise` and crumbles in `Death`, the ogre stomps in `Attack_C`).

Both clients consume the same figure and garment bundles. See [Ranger assets](RANGER_ASSETS.md#generic-bodies-and-the-garment-library-1332).

## WebGL 2 review for #1478

Chromium had a posed viewer in the frame that revealed the world. A female Ranger entered with the male figure's index returning HTTP 404. With both figure indexes missing, selection displayed the bundle-fetch command and kept Enter World disabled.

The nine review poses show the parent commit alongside #1478. The player at the meadow and residents by the well wear their imported art in both builds. The moving stag and other animals changed pose and position between captures. Both galleries completed without page errors. [Compare the review shots](reviews/unit-art/greyhaven-before-after.jpg).
