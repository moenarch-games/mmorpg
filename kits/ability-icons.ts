// Draw the action bar's icons (kits/ability-icons.md) from the SVG files in kits/sources/ability-icons:
//   bun kits/ability-icons.ts
// asset-tooling's icon builder makes every size of them. The game keeps the two it shows: 64 px, and 128 px for sharp screens.
import path from "node:path";
import { readFile } from "node:fs/promises";
import { runGameKit } from "asset-tooling/game-kit.ts";
import { buildIconKit } from "asset-tooling/icon-kit.ts";

const SIZES = ["64px", "128px"];

if (import.meta.main) await runGameKit({
  repository: path.join(import.meta.dirname, ".."), name: "ability-icons",
  files: ({ icons }) => ["ability-icons.descriptor.json", ...icons.flatMap((id) => SIZES.map((size) => `${id}-${size}.png`))],
  build: async ({ outDir, log }) => {
    const { bundleDir, descriptor } = await buildIconKit({ setDir: path.join(import.meta.dirname, "sources/ability-icons"), outDir, log });
    return {
      bundleDir, exportRefPath: path.join(outDir, "export.ref.json"), icons: descriptor.icons.map(({ id }) => id),
      lineage: JSON.parse(await readFile(path.join(outDir, "lineage.json"), "utf8")),
    };
  },
});
