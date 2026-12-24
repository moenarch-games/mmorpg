# Creatures with their whole glTF material (#1962)

`monsters.jpg` shows the Hill Ogre and a Mirefin Lurker of the `greyhaven-monsters` release at the shipped game camera at noon, cropped from 1440×900. From left to right: native before, native after, WebGPU before, WebGPU after, WebGL 2 (three.js, which this change leaves as it was). Before, native and WebGPU drew the base colour alone; now the normal and roughness maps give the ogre's shoulders and the lurker's wet skin the relief and sheen three.js already drew. The browsers are a few animation frames past the native shot.

`masked-fixture.jpg` is a check, not art: the Hill Ogre with its atlas swapped for stripes of alpha 0.24 under a `MASK` cutoff of 0.5, and an occlusion map that is black over half the atlas. Native, WebGPU and WebGL 2 cut and darken it alike. No released creature has a masked material or an occlusion map yet.

How to capture them again is in [NATIVE_CLIENT.md](../../NATIVE_CLIENT.md) under "Creature material evidence".
