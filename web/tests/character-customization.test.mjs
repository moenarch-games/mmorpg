import { describe, expect, test } from "bun:test";
import { PREVIEW_CHARACTER } from "../src/character-selection.ts";
import {
  DEFAULT_CHARACTER_APPEARANCE,
  HAT_OPTIONS,
  equipmentForAppearance,
  loadCharacter,
  rotateYawOffset,
  saveCharacter,
  storageKeyForCharacter,
} from "../src/character-customization.ts";

function memoryStorage() {
  const values = new Map();
  return {
    getItem(key) { return values.get(key) ?? null; },
    setItem(key, value) { values.set(key, value); },
  };
}

describe("character customization prototype", () => {
  test("offers the class outfit's headwear and three MVP hat styles", () => {
    expect(HAT_OPTIONS.map((option) => option.id)).toEqual([
      "class",
      "wayfarer-hood",
      "ranger-cap",
      "ironcrest-helm",
      "none",
    ]);
  });

  test("changes only the head equipment for appearance", () => {
    const equipment = equipmentForAppearance(PREVIEW_CHARACTER, { hat: "ironcrest-helm" });
    expect(equipment[0]).toEqual({ slot: "Head", name: "Ironcrest Helm", accent: "#858e91" });
    expect(equipment.slice(1)).toEqual(PREVIEW_CHARACTER.equipment.slice(1));
  });

  test("rotates attachment offsets with the avatar yaw", () => {
    expect(rotateYawOffset(0, 0.58, 0.04)).toEqual([0.58, 0.04]);

    const quarterTurn = rotateYawOffset(Math.PI / 2, 0.58, 0.04);
    expect(quarterTurn[0]).toBeCloseTo(0.04);
    expect(quarterTurn[1]).toBeCloseTo(-0.58);

    const halfTurn = rotateYawOffset(Math.PI, 0.58, 0.04);
    expect(halfTurn[0]).toBeCloseTo(-0.58);
    expect(halfTurn[1]).toBeCloseTo(-0.04);
  });

  test("round-trips a versioned character save by exact character identity", () => {
    const storage = memoryStorage();
    const appearance = {
      hat: "ranger-cap", hair: "box-braids", hairColor: "grey", face: { face: "face.broad", nose: "nose.long" },
      facialHair: "walrus", facialHairColor: "black",
      detail: { skinTone: 0.8, iris: "green", age: "old", controls: { cheekbones: 0.9 }, marks: { freckles: 0.5 } },
    };
    const saved = saveCharacter(storage, PREVIEW_CHARACTER.id, appearance);
    expect(saved).toEqual({ schemaVersion: 4, characterId: PREVIEW_CHARACTER.id, appearance });
    expect(loadCharacter(storage, PREVIEW_CHARACTER.id)).toEqual(saved);
    expect(() => saveCharacter(storage, PREVIEW_CHARACTER.id, { ...appearance, facialHair: "mutton-chops" })).toThrow("facial hair is invalid");
  });

  test("returns null when no saved character exists", () => {
    expect(loadCharacter(memoryStorage(), PREVIEW_CHARACTER.id)).toBeNull();
    expect(DEFAULT_CHARACTER_APPEARANCE).toEqual({
      hat: "wayfarer-hood", hair: "parted", hairColor: "brown", face: {}, facialHair: "clean-shaven", facialHairColor: "hair", detail: {},
    });
  });

  test("version 2 saves keep their hair and read clean-shaven (#1373)", () => {
    const storage = memoryStorage();
    storage.setItem(storageKeyForCharacter(PREVIEW_CHARACTER.id), JSON.stringify({
      schemaVersion: 2,
      characterId: PREVIEW_CHARACTER.id,
      appearance: { hat: "none", hair: "long", hairColor: "blond", face: { eyes: "eyes.large" }, facialHair: "walrus" },
    }));
    expect(loadCharacter(storage, PREVIEW_CHARACTER.id)?.appearance).toEqual({
      hat: "none", hair: "long", hairColor: "blond", face: { eyes: "eyes.large" }, facialHair: "clean-shaven", facialHairColor: "hair", detail: {},
    });
  });

  test("version 3 saves keep their facial hair and read the authored face detail (#1372)", () => {
    const storage = memoryStorage();
    const key = storageKeyForCharacter(PREVIEW_CHARACTER.id);
    storage.setItem(key, JSON.stringify({
      schemaVersion: 3,
      characterId: PREVIEW_CHARACTER.id,
      appearance: { hat: "none", hair: "long", hairColor: "blond", face: {}, facialHair: "walrus", facialHairColor: "grey", detail: { iris: "blue" } },
    }));
    expect(loadCharacter(storage, PREVIEW_CHARACTER.id)?.appearance).toEqual({
      hat: "none", hair: "long", hairColor: "blond", face: {}, facialHair: "walrus", facialHairColor: "grey", detail: {},
    });
    // An out-of-range or malformed detail fails closed.
    for (const detail of [{ skinTone: 2 }, { controls: { faceWidth: "wide" } }, { iris: "Blue eyes!" }, []]) {
      storage.setItem(key, JSON.stringify({
        schemaVersion: 4,
        characterId: PREVIEW_CHARACTER.id,
        appearance: { hat: "none", hair: "long", hairColor: "blond", face: {}, facialHair: "walrus", facialHairColor: "grey", detail },
      }));
      expect(() => loadCharacter(storage, PREVIEW_CHARACTER.id)).toThrow("face detail is invalid");
    }
  });

  test("fails closed for mismatched or malformed saved character data", () => {
    const storage = memoryStorage();
    const key = storageKeyForCharacter(PREVIEW_CHARACTER.id);
    storage.setItem(key, JSON.stringify({
      schemaVersion: 1,
      characterId: "another-character",
      appearance: { hat: "ranger-cap" },
    }));
    expect(() => loadCharacter(storage, PREVIEW_CHARACTER.id)).toThrow("identity does not match");

    storage.setItem(key, JSON.stringify({
      schemaVersion: 1,
      characterId: PREVIEW_CHARACTER.id,
      appearance: { hat: "wizard-hat" },
    }));
    expect(() => loadCharacter(storage, PREVIEW_CHARACTER.id)).toThrow("appearance is invalid");
  });

  test("saves from before hair read with the starter hair", () => {
    const storage = memoryStorage();
    storage.setItem(storageKeyForCharacter(PREVIEW_CHARACTER.id), JSON.stringify({
      schemaVersion: 1,
      characterId: PREVIEW_CHARACTER.id,
      appearance: { hat: "ranger-cap" },
    }));
    expect(loadCharacter(storage, PREVIEW_CHARACTER.id)?.appearance).toEqual({
      hat: "ranger-cap", hair: "parted", hairColor: "brown", face: {}, facialHair: "clean-shaven", facialHairColor: "hair", detail: {},
    });
  });

  test("version 1 saves read with the default face; malformed faces fail closed", () => {
    const storage = memoryStorage();
    const key = storageKeyForCharacter(PREVIEW_CHARACTER.id);
    storage.setItem(key, JSON.stringify({
      schemaVersion: 1,
      characterId: PREVIEW_CHARACTER.id,
      appearance: { hat: "none", hair: "long", hairColor: "black", face: { face: "ignored" } },
    }));
    expect(loadCharacter(storage, PREVIEW_CHARACTER.id)?.appearance.face).toEqual({});

    storage.setItem(key, JSON.stringify({
      schemaVersion: 2,
      characterId: PREVIEW_CHARACTER.id,
      appearance: { hat: "none", hair: "long", hairColor: "black", face: { eyes: 3 } },
    }));
    expect(() => loadCharacter(storage, PREVIEW_CHARACTER.id)).toThrow("face is invalid");
  });
});
