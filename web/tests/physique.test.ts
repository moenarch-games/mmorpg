import { describe, expect, test } from "bun:test";
import { cosmeticPhysique, loadPendingPhysique, neutralPhysique, physiqueLook, savePendingPhysique } from "../src/physique";
import * as THREE from "three";
import { physiqueShape, physiqueSupport, playerStatureScale } from "../src/world/units/quaternius-units";
import { committedPhysique, customizePhysique, physiqueModel } from "../src/world/character-picker";
import { createLocalWorld } from "../src/world/local-world";
import { MemoryStorage, testCharacters } from "./support/local-characters";
import { localZoneModule } from "./support/local-zone-module";

// The picker's cosmetic physique (#634, Atlas 5.1.i1370): the layout is mmorpg-core's, through mmorpg-wasm.
describe("physique picker", () => {
  const model = physiqueModel();
  const at = (values: Readonly<Record<string, number>>) => model.params.map((param) => values[param.key] ?? model.neutral);

  test("the model keeps the eleven-value layout, of which only the four morphs are choices", () => {
    expect(model.params).toHaveLength(11);
    expect(model.params.filter((param) => param.cosmetic).map((param) => param.key))
      .toEqual(["bustFullness", "gluteFullness", "jawWidth", "jawProjection"]);
    expect(model).not.toHaveProperty("presets");
    expect(model).not.toHaveProperty("maxModifierBp");
  });

  test("retired build and height values are never drawn and never change the body's size", () => {
    const legacy = model.params.map(() => model.scale);
    const look = physiqueLook(model, legacy);
    expect(Object.keys(look).sort()).toEqual(["bustFullness", "gluteFullness", "jawProjection", "jawWidth"]);
    expect(cosmeticPhysique(model, legacy)).toEqual(at({ bustFullness: model.scale, gluteFullness: model.scale, jawWidth: model.scale, jawProjection: model.scale }));
    const jaw = physiqueShape(physiqueLook(model, at({ jawWidth: 0 })));
    expect(jaw).toEqual({ build: {}, jaw: { "face.broad": 0, "face.narrow": 1 } });
  });

  test("cosmetic controls need real base targets and interpolate around neutral; retired controls are ignored", () => {
    const mesh = new THREE.Mesh();
    mesh.morphTargetDictionary = { "waist.narrow": 0, "waist.wide": 1, "bust.small": 2, "bust.full": 3 };
    const appearance = { stature: { ofMale: 0.93 }, physique: { variants: ["default"], controls: {
      waistWidth: { min: 0, default: 0.5, max: 1, lower: "waist.narrow", upper: "waist.wide" },
      bustFullness: { min: 0, default: 0.5, max: 1, lower: "bust.small", upper: "bust.full" },
      gluteFullness: { min: 0, default: 0.5, max: 1, lower: "glutes.small", upper: "glutes.full" },
    } } };
    const support = physiqueSupport(appearance, "default", mesh);
    expect(support.supported).toEqual(["bustFullness"]);
    const shape = physiqueShape({ waistWidth: 0.25, bustFullness: 0.875 }, support.controls);
    expect(shape.build).toEqual({ "bust.small": 0, "bust.full": 0.75 });
    expect(physiqueSupport(appearance, "lod2", mesh).supported).toEqual([]);
    expect(physiqueSupport(appearance, "default", new THREE.Group()).supported).toEqual([]);
  });

  test("both player bodies stand at the one player stature", () => {
    expect(playerStatureScale({ stature: { ofMale: 1 } })).toBe(1);
    expect(playerStatureScale({ stature: { ofMale: 0.93 } }) * 0.93).toBeCloseTo(1, 12);
    expect(playerStatureScale({})).toBe(1);
    expect(playerStatureScale({ stature: { ofMale: 0 } })).toBe(1);
  });

  test("confirmed morphs create a new character, then edit and reload its record", async () => {
    const characters = testCharacters();
    const legacy = model.params.map(() => 0);
    const kept = cosmeticPhysique(model, legacy);
    expect(await customizePhysique(characters, "local-1", legacy)).toBe(false);
    const pending = new MemoryStorage();
    savePendingPhysique(pending, "local-1", legacy);
    expect(loadPendingPhysique(pending, model, "local-1")).toEqual(kept);

    const world = createLocalWorld(await localZoneModule(), characters);
    await world.source.join({ id: "local-1", classId: "warden", sex: "female", physique: legacy });
    world.source.leave();
    expect(committedPhysique(characters, "local-1")).toEqual(kept);

    const jaw = at({ jawProjection: model.scale });
    expect(await customizePhysique(characters, "local-1", jaw)).toBe(true);
    expect(committedPhysique(characters, "local-1")).toEqual(jaw);
    expect(neutralPhysique(model)).toEqual(at({}));
  });
});
