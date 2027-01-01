// Build the spell effect meshes (#726, #771, #775, kits/spell-effects.md) from the scripted recipe kits/recipes/spell_effects.py:
//   ASSET_TOOLING_BLENDER=<blender> bun kits/spell-effects.ts [--textures half]
// Each entry is one external.blender.script@1 run, imported through scene.import.gltf@2. The spell-effects-descriptor-v1
// attachment lists each entry's clip, alignment, intended scale, school tint, triangles and bounds. <directory> becomes the
// object-store root; the bundle is exported to <directory>/bundle and packed to <directory>/spell.effects.tar.
import path from "node:path";
import { mkdir } from "node:fs/promises";
import type { Document } from "asset-tooling/gltf.ts";
import { GLTF_RESOURCES_BUNDLE_PROFILE } from "asset-tooling/asset-bundle.ts";
import { storeAssetObject } from "asset-tooling/asset-store.ts";
import { blenderScriptSpec } from "asset-tooling/blender-script-spec.ts";
import { readKitRecipe, runGameKit } from "asset-tooling/game-kit.ts";
import { canonicalJson } from "asset-tooling/canonical.ts";
import { buildKitPart, byKey, exportKitBundle, triangles, type KitPart } from "asset-tooling/kit-bundle.ts";

/** What the kit may cost: materials, megabytes of textures on the graphics card and of download, and what one entry may. */
export const BUDGET = { materials: 9, textureMemoryMB: 1, downloadMB: 1 };
const RECIPES = path.join(import.meta.dirname, "recipes");

export const SPELL_EFFECTS = [
  "bolt-fire", "bolt-shadow", "bolt-holy", "bolt-nature",
  "impact-fire", "impact-shadow", "impact-holy", "impact-nature", "impact-frost",
  "arrow", "crossbow-bolt", "throwing-knife",
  "frost-nova", "beam-segment", "heal-motes",
  "blink-out", "blink-in", "grapple-rope", "grapple-hook",
  "roots-hold-loop", "roots-hold-end", "frost-hold-loop", "frost-hold-end", "ice-slip-scrape",
  "flask-splash", "chemical-ignite",
] as const;
export type SpellEffect = (typeof SPELL_EFFECTS)[number];
export const SPELL_KEY_PREFIX = "spell.effects";
export const SPELL_VARIANT = "default";
/** One rolling release (Atlas Decision 7.1.5), never numbered. */
export const SPELL_RELEASE = "spell-effects";
export const SPELL_TAR_NAME = "spell.effects.tar";
export const SPELL_DESCRIPTOR_SCHEMA = "spell-effects-descriptor-v1";
export const SPELL_DESCRIPTOR_ATTACHMENT = "spell-effects-descriptor";
export const SPELL_MATERIALS = ["shot", "spell-alchemy", "spell-energy", "spell-fel", "spell-fire", "spell-frost", "spell-holy", "spell-nature", "spell-shadow"] as const;
/** The ceiling for every entry, so a spell costs next to nothing to draw. */
export const SPELL_TRIANGLE_BUDGET = 240;
/** Each animated entry's one clip: `Loop` repeats while the effect lives, `Play` runs once and ends gone. */
export const SPELL_CLIPS: Partial<Record<SpellEffect, { name: "Loop" | "Play"; duration: number }>> = {
  "bolt-fire": { name: "Loop", duration: 0.4 }, "bolt-shadow": { name: "Loop", duration: 0.6 },
  "bolt-holy": { name: "Loop", duration: 0.5 }, "bolt-nature": { name: "Loop", duration: 0.6 },
  "impact-fire": { name: "Play", duration: 0.35 }, "impact-shadow": { name: "Play", duration: 0.4 },
  "impact-holy": { name: "Play", duration: 0.4 }, "impact-nature": { name: "Play", duration: 0.45 },
  "impact-frost": { name: "Play", duration: 0.35 }, "frost-nova": { name: "Play", duration: 0.5 },
  "beam-segment": { name: "Loop", duration: 0.24 }, "heal-motes": { name: "Play", duration: 0.8 },
  "blink-out": { name: "Play", duration: 0.3 }, "blink-in": { name: "Play", duration: 0.4 },
  "roots-hold-loop": { name: "Loop", duration: 1.2 }, "roots-hold-end": { name: "Play", duration: 0.35 },
  "frost-hold-loop": { name: "Loop", duration: 1 }, "frost-hold-end": { name: "Play", duration: 0.35 },
  "ice-slip-scrape": { name: "Play", duration: 0.6 },
  "flask-splash": { name: "Loop", duration: 1.2 }, "chemical-ignite": { name: "Loop", duration: 0.8 },
};
/** What each entry is for and which school tints it, copied into the descriptor. */
export const SPELL_USE: Record<SpellEffect, { use: string; school: string; tint: string }> = {
  "bolt-fire": { use: "Firebolt", school: "fire", tint: "spell-fire" },
  "bolt-shadow": { use: "Shadow Bolt, Corruption", school: "shadow", tint: "spell-shadow" },
  "bolt-holy": { use: "Smite", school: "holy", tint: "spell-holy" },
  "bolt-nature": { use: "Wrath", school: "nature", tint: "spell-nature" },
  "impact-fire": { use: "a fire spell's hit", school: "fire", tint: "spell-fire" },
  "impact-shadow": { use: "a shadow spell's hit", school: "shadow", tint: "spell-shadow" },
  "impact-holy": { use: "a holy spell's hit", school: "holy", tint: "spell-holy" },
  "impact-nature": { use: "a nature spell's hit", school: "nature", tint: "spell-nature" },
  "impact-frost": { use: "a frost spell's hit", school: "frost", tint: "spell-frost" },
  "arrow": { use: "bow shots", school: "physical", tint: "shot" },
  "crossbow-bolt": { use: "crossbow shots", school: "physical", tint: "shot" },
  "throwing-knife": { use: "thrown knives", school: "physical", tint: "shot" },
  "frost-nova": { use: "Frost Nova", school: "frost", tint: "spell-frost" },
  "beam-segment": { use: "Lightning Beam, Holy Beam", school: "any", tint: "spell-energy" },
  "heal-motes": { use: "Renew, Rejuvenation and heals", school: "any", tint: "spell-energy" },
  "blink-out": { use: "Blink, at the caster as it leaves (Blink_Out, 0.3 s)", school: "any", tint: "spell-energy" },
  "blink-in": { use: "Blink, at the caster as it arrives (Blink_In, 0.4 s)", school: "any", tint: "spell-energy" },
  "grapple-rope": { use: "a grapple's rope from the hand to the hook (Grapple_Throw, released 0.4 s in)", school: "physical", tint: "shot" },
  "grapple-hook": { use: "a grapple's hook, flying and caught on the target", school: "physical", tint: "shot" },
  "roots-hold-loop": { use: "Entangling Roots on a rooted target's feet while it holds", school: "nature", tint: "shot" },
  "roots-hold-end": { use: "Entangling Roots breaking, after roots-hold-loop", school: "nature", tint: "shot" },
  "frost-hold-loop": { use: "Frost Nova's freeze on a rooted target's feet while it holds", school: "frost", tint: "spell-frost" },
  "frost-hold-end": { use: "a freeze breaking, after frost-hold-loop", school: "frost", tint: "spell-frost" },
  "ice-slip-scrape": { use: "feet sliding on ice", school: "frost", tint: "spell-frost" },
  "flask-splash": { use: "the Tinker's thrown flask, its chemical pooled where it shatters (tint it with the tints table)", school: "alchemy", tint: "spell-alchemy" },
  "chemical-ignite": { use: "the volatile pool catching fire, over flask-splash (the same radius)", school: "fire", tint: "spell-fire" },
};
/**
 * #775: the brews a pool is tinted for, as the sRGB colour to set on its tint material: the flask's volatile amber (the
 * authored colour) and a caustic green.
 */
export const SPELL_TINTS: Partial<Record<SpellEffect, Record<string, string>>> = { "flask-splash": { volatile: "#ff9929", caustic: "#9ef24d" } };
/** A material's base colour as an sRGB hex string, the colour a game would replace to recolour the entry. */
function srgbHex(document: Document, name: string) {
  const material = document.getRoot().listMaterials().find((candidate) => candidate.getName() === name);
  if (!material) throw new Error(`no material ${name}`);
  const toSrgb = (c: number) => c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055;
  return `#${material.getBaseColorFactor().slice(0, 3).map((c) => Math.round(toSrgb(c) * 255).toString(16).padStart(2, "0")).join("")}`;
}

export const spellKey = (entry: SpellEffect) => `${SPELL_KEY_PREFIX}.${entry}`;

export function createSpellSpec({ entry, scriptSha256, blenderVersion }: { entry: SpellEffect; scriptSha256: string; blenderVersion: string }) {
  return blenderScriptSpec({
    assetId: spellKey(entry), inputs: { script: { path: "spell_effects.py", sha256: scriptSha256 } },
    blenderVersion, arguments: { schemaVersion: 1, entry }, output: "spell.glb",
  });
}

type Built = KitPart & { entry: SpellEffect };

export async function buildSpellEffects({ outDir, log = () => {} }: { outDir: string; log?: (line: string) => void }) {
  const root = path.resolve(outDir);
  await mkdir(root, { recursive: true });
  const source = await readKitRecipe(RECIPES, "spell_effects.py");
  const built: Built[] = [];
  for (const entry of SPELL_EFFECTS) {
    log(`generate ${entry}`);
    built.push({ entry, ...await buildKitPart(root, {
      workspace: path.join(root, "effects", entry), files: { "spell_effects.py": source.bytes },
      spec: createSpellSpec({ entry, scriptSha256: source.sha256, blenderVersion: source.blenderVersion }),
    }) });
  }

  log("measure the descriptor");
  const assets = built.map(({ entry, document, observations }) => {
    const expected = SPELL_CLIPS[entry];
    const animations = document.getRoot().listAnimations();
    if (!expected && animations.length) throw new Error(`${entry} is static but has a clip`);
    let clip = null;
    if (expected) {
      const animation = animations.find((candidate) => candidate.getName() === expected.name);
      if (!animation) throw new Error(`${entry} has no ${expected.name} clip`);
      const duration = Math.max(...animation.listSamplers().map((sampler) => sampler.getInput()!.getMax([0])[0]!));
      if (Math.abs(duration - expected.duration) > 1e-4) throw new Error(`${entry}: ${expected.name} lasts ${duration} s, not ${expected.duration} s`);
      clip = { ...expected, loop: expected.name === "Loop" };
    }
    const { use, school, tint } = SPELL_USE[entry];
    return {
      key: spellKey(entry), role: entry, use, school, align: observations.align, clip, intendedScale: 1,
      tint: { material: tint, colour: srgbHex(document, tint) },
      ...(observations.radius ? { radius: observations.radius } : {}),
      ...(observations.tileLength ? { tileLength: observations.tileLength } : {}),
      ...(observations.length ? { length: observations.length } : {}),
      ...(SPELL_TINTS[entry] ? { tints: SPELL_TINTS[entry] } : {}),
      triangles: triangles(document), bounds: observations.clipBounds,
      materials: [...new Set(document.getRoot().listMaterials().map((material) => material.getName()))].sort(),
    };
  }).sort(byKey);
  const descriptor = {
    schema: SPELL_DESCRIPTOR_SCHEMA, units: "metre", up: "+Y", handedness: "right", reference: "mmorpg's projectile and Frost Nova scale",
    origins: {
      tip: "the projectile's tip, +Z forward; the body and tail trail back along -Z",
      hit: "the hit point; the burst is roughly round, its holy column and flame tongues rise along +Y",
      ground: "the caster's or target's feet on the ground, +Y up",
      beam: "the beam's start; one segment runs from z = 0 to z = tileLength, and both ends share a cross-section, so scale it along Z or lay copies end to end",
      path: "the start of a move on the ground, +Y up and +Z along the move; the effect runs to z = length, so scale Z by the move's distance / length",
    },
    bounds: "Each entry's bounds hold every frame of its clip.",
    playback: "Loop clips repeat while the projectile, beam or hold lives; Play clips run once from the hit or cast and end with zero scale or zero area, so remove the instance when they end. A *-hold-loop entry is followed by its *-hold-end entry when the hold breaks: the end starts from the loop's first pose. Shots, the grapple rope and the hook are static: the game spins a knife itself.",
    tinting: "Colour and opacity come from COLOR_0 (RGBA) times the material colour; spell vertex colours stay at or below white, so set a material's base and emissive colour to recolour. tint names each entry's main material and its authored sRGB colour; tints, where given, names the colours to set for each variant of the entry.",
    assets,
  };
  const descriptorAsset = (await storeAssetObject(root, { bytes: Buffer.from(`${canonicalJson(descriptor)}\n`), kind: SPELL_DESCRIPTOR_ATTACHMENT, mediaType: "application/json" })).asset;

  const selections = built.map((part, index) => ({ key: spellKey(part.entry), variant: SPELL_VARIANT, ...(index === 0 ? { attachments: [{ name: SPELL_DESCRIPTOR_ATTACHMENT }] } : {}) }));
  const packed = await exportKitBundle(root, {
    tarName: SPELL_TAR_NAME, log,
    invocation: { parameters: { profile: GLTF_RESOURCES_BUNDLE_PROFILE, assets: selections }, inputs: { assets: built.map((part) => part.asset), attachments: [descriptorAsset] } },
  });
  return {
    ...packed, descriptor,
    documents: Object.fromEntries(built.map((part) => [part.entry, part.document])) as Record<SpellEffect, Document>,
    lineage: {
      recipe: { script: "kits/recipes/spell_effects.py", sha256: source.sha256, blenderVersion: source.blenderVersion },
      release: SPELL_RELEASE, effects: Object.fromEntries(built.map((part) => [part.entry, part.asset])), descriptor: descriptorAsset,
    },
  };
}

if (import.meta.main) await runGameKit({ repository: path.join(import.meta.dirname, ".."), name: "spell.effects", budget: BUDGET, build: buildSpellEffects });
