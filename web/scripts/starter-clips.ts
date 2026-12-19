import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { NodeIO } from "@gltf-transform/core";
import { EXTMeshoptCompression, KHRTextureBasisu } from "@gltf-transform/extensions";
import { MeshoptDecoder, MeshoptEncoder } from "meshoptimizer";
import { BASE_FAMILY, clipFamilies, starterFamilies } from "../src/world/units/clip-families";

/** Build animation-only WebGL packs beside the fetched releases. Leave the
 * publisher's index and original GLBs intact for native and WebGPU consumers. */
export async function buildStarterClips(root: string) {
  await Promise.all([MeshoptDecoder.ready, MeshoptEncoder.ready]);
  const io = new NodeIO().registerExtensions([EXTMeshoptCompression, KHRTextureBasisu])
    .registerDependencies({ "meshopt.decoder": MeshoptDecoder, "meshopt.encoder": MeshoptEncoder });
  for (const figure of ["humanoid.body.male", "humanoid.body.female", "humanoid.ranger.male", "humanoid.ranger.female"]) {
    const dir = join(root, figure);
    const index = join(dir, figure.replaceAll(".", "-") + ".index.json");
    if (!existsSync(index)) continue;
    const { families } = clipFamilies(JSON.parse(readFileSync(index, "utf8")));
    const split = starterFamilies(families);
    if (split === families) continue;
    const source = join(dir, families.find(f => f.family === BASE_FAMILY)!.file);
    for (const pack of split.slice(0, 2)) {
      const doc = await io.read(source);
      const names = new Set(pack.clips.map(c => c.name));
      const scene = doc.getRoot();
      for (const animation of scene.listAnimations()) {
        if (!names.delete(animation.getName())) animation.dispose();
      }
      if (names.size) throw Error(`${source} lacks ${[...names].join(", ")}`);
      const used = new Set(scene.listAnimations().flatMap(a => a.listSamplers().flatMap(s => [s.getInput(), s.getOutput()])));
      for (const accessor of scene.listAccessors()) {
        if (!used.has(accessor)) accessor.dispose();
      }
      await io.write(join(dir, pack.file), doc);
    }
  }
}
