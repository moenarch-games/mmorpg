# Greyhaven ground (#1598): the owner's brook reference

`brook-style.png` is the owner's style reference for the Greyhaven Brook through the Outpost
(owner decision on candidate 2, 2026-12-05,
[#1598](https://github.com/moenarch-games/mmorpg/issues/1598#issuecomment-7445512076)):

- a narrow brook between dry-stone retaining walls, with stone steps down to the water and fenced
  paths on both banks;
- a timber footbridge on stone abutments;
- houses on stone plinths close to the water;
- small cascades and riffles over boulders.

Candidate 3 (`content/greyhaven/authoring/terrain-candidates/greyhaven-ground-3.json`,
[docs/TERRAIN_CANDIDATE.md](../../TERRAIN_CANDIDATE.md)) builds the brook after it from
asset-tooling's `greyhaven-masonry` kit. Its pose `water-brook-reference`
(`greyhaven-ground-poses.json`) frames the brook at the reference's angle. The review pack, with
shots and surveys, stays outside the repository.

Candidate 4 (`greyhaven-ground-4.json`, owner decisions of 2026-12-06) keeps that style but
moves the brook to run from west to east through the Outpost:

- a gentle meander from the western mill along the plaza's south side;
- one bridge, the Outpost bridge, where the South Road crosses;
- one stair spot, a flight down from each bank with stepping stones between;
- out through the east palisade into a limestone sink at the Millbrook cliff's foot.

Its pose `water-brook-east` frames the new reach at the reference's angle.

The owner approved candidate 4 as built on 2026-12-06, the mill race included
([#1598](https://github.com/moenarch-games/mmorpg/issues/1598#issuecomment-7462305185)). It is
adopted as the refinement `greyhaven-ground-4` (`content/greyhaven/terrain-refinements/`,
[Adopted refinements](../../TERRAIN_CANDIDATE.md#adopted-refinements)): its ground, and its world
files (the course, moves, spawns, evidence and the masonry with its collision), are content.
