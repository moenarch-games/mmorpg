import { describe, expect, test } from "bun:test";
import { lightingTables } from "../src/world/lighting";
import { presentationAssets } from "../src/world/presentation-assets";
import { artworkOf } from "../src/world/units/ability-presentation";

// #1573: the asset names and sun shadows the browser used to type out arrive from `mmorpg-presentation` unchanged.
describe("shared presentation assets", () => {
  test("bundle paths and keys are the ones the browser loaded before", () => {
    const assets = presentationAssets();
    expect(assets.strikeEffectsBundle).toBe("effects/strike.effects");
    expect(assets.spellEffectsBundle).toBe("effects/spell.effects");
    expect(assets.terrainBundle).toBe("scenery/greyhaven.terrain");
    expect(assets.terrainKey).toBe("greyhaven.terrain");
    expect(assets.innBundle).toBe("greyhaven.inn");
    expect(assets.marshalHouseBundle).toBe("greyhaven.marshal-house");
    expect(assets.cragKitBundle).toBe("scenery/crag.kit");
    expect(assets.wildlifeBundle).toBe("scenery/greyhaven.wildlife");
    expect(assets.figures).toEqual({
      male: "humanoid.ranger.male", female: "humanoid.ranger.female", bodyMale: "humanoid.body.male", bodyFemale: "humanoid.body.female",
    });
    expect(Object.fromEntries(assets.wildEntries)).toEqual({
      Wolf: "greyhaven.wild.wolf", Rat: "greyhaven.wild.rat", Boar: "greyhaven.wild.boar", Bear: "greyhaven.wild.bear",
      Spider: "greyhaven.wild.spider", Lurker: "greyhaven.wild.marsh-lurker", Lynx: "greyhaven.wild.lynx",
      Adder: "greyhaven.wild.marsh-adder", Bat: "greyhaven.wild.cave-bat", Crayfish: "greyhaven.wild.river-crayfish",
      Stag: "greyhaven.wild.stag", Badger: "greyhaven.wild.badger", Ram: "greyhaven.wild.highland-ram", Toad: "greyhaven.wild.bog-toad",
      // The monsters kit's (#1704).
      Mirefin: "greyhaven.monster.mirefin-lurker", Ogre: "greyhaven.monster.hill-ogre", Skeleton: "greyhaven.monster.skeleton",
    });
    expect(Object.fromEntries(assets.entryBundles)).toMatchObject({
      Wolf: "scenery/greyhaven.wildlife", Ogre: "characters/greyhaven.monsters", Skeleton: "characters/greyhaven.monsters",
    });
    expect(assets.lodVariants).toEqual(["default", "lod1", "lod2", "lod3"]);
    expect(Object.fromEntries(assets.fitHeightsCm)).toEqual({ Mirefin: 160, Ogre: 280, Skeleton: 160 });
    expect(assets.abilityIconsBundle).toBe("interface/ability-icons");
    expect(assets.maxImpactEffects).toBe(32);
    expect(artworkOf(1)?.highDpi).toEndWith("/assets/warden-icons/warden-1-512.png");
  });

  test("the browser keeps three sun cascades over the native range", () => {
    const tables = lightingTables();
    expect(tables.emissiveNits).toBe(80);
    expect(tables.sunShadows).toEqual({
      numCascades: 3, minDistance: 0.2, firstCascadeFarBound: 12, maxDistance: 160, overlapProportion: 0.2, depthBias: 0.02, normalBias: 1.8,
    });
    expect(tables.cascadeUpdateIntervals).toEqual([1, 2, 2]);
    expect(tables.minCasterTexels).toBe(2);
  });
});
