import { expect, test } from "bun:test";
import * as THREE from "three";
import { presentationAssets } from "../src/world/presentation-assets";
import { QuaterniusUnits, type LoadedAsset } from "../src/world/units/quaternius-units";

/** The page's units over a Ranger whose residents' library looks load as `looks` says, and which downloads they caused. */
function units(looks: () => Promise<boolean>): { models: QuaterniusUnits; loaded: string[] } {
  const loaded: string[] = [];
  const asset = {
    clips: new Map([["Idle", 1]]), floor: 0, height: 1.8, centre: [0, 0],
    instantiate: () => ({ model: new THREE.Group(), standIn: false, pose: () => {}, dispose: () => {} }),
    loadResidentLooks: () => { loaded.push("looks"); return looks(); },
    loadResidents: async () => { loaded.push("presets"); },
  } as unknown as LoadedAsset;
  return { models: new QuaterniusUnits(() => "Idle", [["Ranger", asset]]), loaded };
}

test("residents dressed from the garment library never download their Ranger presets", async () => {
  const { models, loaded } = units(async () => true);
  expect(await models.preloadResidents()).toBe(true);
  expect(await models.preloadResidents()).toBe(true);
  expect(loaded).toEqual(["looks"]);
});

test("without their library looks the presets still dress them, so nobody stays hidden", async () => {
  for (const looks of [async () => false, async () => { throw new TypeError("Failed to fetch"); }]) {
    const { models, loaded } = units(looks);
    expect(await models.preloadResidents()).toBe(true);
    expect(loaded).toEqual(["looks", "presets"]);
    expect(models.residentsLoaded()).toBe(true);
  }
});

test("the page knows every resident and humanoid enemy to load ahead", () => {
  const { residents } = presentationAssets();
  expect(residents.map(({ key }) => key).sort()).toEqual([
    "enemy.marauder", "enemy.redbrand.bandit", "enemy.redbrand.brute", "enemy.redbrand.crossbowman", "enemy.redbrand.deserter",
    "enemy.redbrand.garrick", "enemy.redbrand.thorn", "resident.farmer", "resident.guard", "resident.healer", "resident.innkeeper",
    "resident.marshal", "resident.tanner", "resident.villager", "resident.villager.woman",
  ]);
  expect(residents.filter(({ female }) => female).map(({ key }) => key).sort()).toEqual(["resident.tanner", "resident.villager.woman"]);
  expect(residents.find(({ key }) => key === "enemy.redbrand.brute")?.loadout).toBe("sword-and-shield.redbrand");
  expect(residents.find(({ key }) => key === "resident.farmer")?.loadout).toBeUndefined();
});
