// Build the village's furniture, fences, crates, crops and tools (kits/settlement-props.md):
//   ASSET_TOOLING_BLENDER=<blender> bun kits/settlement-props.ts [--textures half]
// asset-tooling tests its fences, crates and furniture on this kit, and the marshal's house takes from its recipe, so what
// defines it is there: scripts/build-settlement-props.ts and adapters/blender/settlement_props.py.
import path from "node:path";
import { runGameKit } from "asset-tooling/game-kit.ts";
import { buildSettlementProps } from "asset-tooling/scripts/build-settlement-props.ts";

/** What the kit may cost: materials, megabytes of textures on the graphics card and of download, and what one entry may. */
export const BUDGET = { materials: 20, textureMemoryMB: 4, downloadMB: 6.5 };

if (import.meta.main) await runGameKit({ repository: path.join(import.meta.dirname, ".."), name: "settlement.props", budget: BUDGET, build: buildSettlementProps });
