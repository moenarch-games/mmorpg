import type { CharacterClassId, CharacterPreview, EquipmentItem } from "./character-selection";

/**
 * Headwear: the class starter outfit's own (asset-tooling #379: its hood, helm, mask or circlet,
 * or none where it has none), a hood, an authored item, or nothing.
 */
export const HAT_OPTIONS = [
  { id: "class", name: "Class headwear", accent: "#9a8c6a" },
  { id: "wayfarer-hood", name: "Wayfarer's Hood", accent: "#b7c6bd" },
  { id: "ranger-cap", name: "Ranger's Cap", accent: "#6f875f" },
  { id: "ironcrest-helm", name: "Ironcrest Helm", accent: "#858e91" },
  { id: "none", name: "No hat", accent: "#5b625f" },
] as const;

export type HatStyle = (typeof HAT_OPTIONS)[number]["id"];

/**
 * Hairstyles (#376, #1373): every stable hairstyle key `mmorpg-core`'s `HairStyle` saves, or none. Which body offers
 * which comes from the shared fit catalogue (`appearanceOptions`, `mmorpg-presentation`'s `units::hair`).
 */
export const HAIR_OPTIONS = [
  { id: "buzzed", name: "Buzzed" },
  { id: "parted", name: "Parted" },
  { id: "long", name: "Long" },
  { id: "bald", name: "Bald" },
  { id: "buns", name: "Buns" },
  { id: "receding", name: "Receding" },
  { id: "swept", name: "Swept" },
  { id: "balding", name: "Balding" },
  { id: "tied", name: "Tied back" },
  { id: "short-coils", name: "Short coils" },
  { id: "rounded-afro", name: "Rounded afro" },
  { id: "cornrows", name: "Cornrows" },
  { id: "box-braids", name: "Box braids" },
  { id: "box-braids-tied", name: "Tied box braids" },
  { id: "loose-curls", name: "Loose curls" },
  { id: "curly-bun", name: "Curly bun" },
] as const;
export type HairStyle = (typeof HAIR_OPTIONS)[number]["id"];

/** Hair colours: the kits' `tint.*` entries. */
export const HAIR_COLOR_OPTIONS = [
  { id: "black", name: "Black", swatch: "#1f1c1a" },
  { id: "brown", name: "Brown", swatch: "#6b4426" },
  { id: "blond", name: "Blond", swatch: "#c9a55e" },
  { id: "grey", name: "Grey", swatch: "#c9c7c2" },
] as const;
export type HairColor = (typeof HAIR_COLOR_OPTIONS)[number]["id"];

/** Facial hair (#1373): `mmorpg-core`'s `FacialHair` keys; only the man's body offers more than clean-shaven. */
export const FACIAL_HAIR_OPTIONS = [
  { id: "clean-shaven", name: "Clean-shaven" },
  { id: "stubble", name: "Stubble" },
  { id: "short-beard", name: "Short beard" },
  { id: "full-beard", name: "Full beard" },
  { id: "long-beard", name: "Long beard" },
  { id: "goatee", name: "Goatee" },
  { id: "moustache", name: "Moustache" },
  { id: "walrus", name: "Walrus moustache" },
] as const;
export type FacialHairStyle = (typeof FACIAL_HAIR_OPTIONS)[number]["id"];
/** The eyebrows', stubble's and beard's colour: `hair` follows the hair colour. */
export type FacialHairColor = HairColor | "hair";

/**
 * Face choices (#411): a `humanoid-appearance.face` feature id of the Ranger bundle (`face`, `eyes`,
 * `nose`, `mouth`) to one of its option ids. A missing feature, or an option the loaded bundle does
 * not offer, shows that feature's default.
 */
export type FaceChoice = Readonly<Record<string, string>>;

/**
 * The skin tone and face detail (#1372, `mmorpg-wasm`'s `face_detail`): the tone in [0, 1], the iris and age keys, each
 * face control's value in [0, 1] (0.5 neutral) and each mark's strength in [0, 1]. A missing value is its default, so
 * `{}` is the authored face; the record holds the canonical look.
 */
export type FaceDetail = {
  skinTone?: number; iris?: string; age?: string;
  controls?: Readonly<Record<string, number>>; marks?: Readonly<Record<string, number>>;
};

export type CharacterAppearance = {
  hat: HatStyle; hair: HairStyle; hairColor: HairColor; face: FaceChoice;
  facialHair: FacialHairStyle; facialHairColor: FacialHairColor; detail: FaceDetail;
};

/**
 * Saves from before hair (#376) read with this hair, saves from before faces (#411) with the default face, saves
 * from before facial hair (#1373) clean-shaven with brows in the hair colour and saves from before the face detail
 * (#1372) with the authored skin and face.
 */
const DEFAULT_LOOK = { hair: "parted", hairColor: "brown", face: {}, facialHair: "clean-shaven", facialHairColor: "hair", detail: {} } as const;

export const DEFAULT_CHARACTER_APPEARANCE: CharacterAppearance = { hat: "wayfarer-hood", ...DEFAULT_LOOK };

/** Every class starts in its starter outfit (asset-tooling #379), its own headwear included. */
export function defaultAppearanceForClass(_classId: CharacterClassId): CharacterAppearance {
  return { hat: "class", ...DEFAULT_LOOK };
}
/**
 * Version 2 adds `appearance.face` (#411), version 3 `facialHair` and `facialHairColor` (#1373), version 4 `detail`
 * (#1372); older saves still load, with the default face, clean-shaven and the authored skin and face detail.
 */
const SAVE_SCHEMA_VERSION = 4;
const SAVE_KEY_PREFIX = "mmorpg.preview-character.v1";

export type SavedCharacter = {
  schemaVersion: typeof SAVE_SCHEMA_VERSION;
  characterId: string;
  appearance: CharacterAppearance;
};

export type CharacterStorage = Pick<Storage, "getItem" | "setItem">;

export function rotateYawOffset(yaw: number, x: number, z: number): [number, number] {
  const cos = Math.cos(yaw);
  const sin = Math.sin(yaw);
  return [x * cos + z * sin, -x * sin + z * cos];
}

export function isHatStyle(value: unknown): value is HatStyle {
  return HAT_OPTIONS.some((option) => option.id === value);
}

export function isHairStyle(value: unknown): value is HairStyle {
  return HAIR_OPTIONS.some((option) => option.id === value);
}

export function isHairColor(value: unknown): value is HairColor {
  return HAIR_COLOR_OPTIONS.some((option) => option.id === value);
}

export function isFacialHairStyle(value: unknown): value is FacialHairStyle {
  return FACIAL_HAIR_OPTIONS.some((option) => option.id === value);
}

export function isFacialHairColor(value: unknown): value is FacialHairColor {
  return value === "hair" || isHairColor(value);
}

const FACE_ID = /^[a-z][a-z0-9.-]{0,47}$/;

const DETAIL_KEY = /^[a-zA-Z][a-zA-Z0-9.-]{0,47}$/;

/** A face detail is a small object of a [0, 1] tone, iris and age keys, and maps of keys to values in [0, 1]. */
export function isFaceDetail(value: unknown): value is FaceDetail {
  const unit = (entry: unknown) => typeof entry === "number" && Number.isFinite(entry) && entry >= 0 && entry <= 1;
  const values = (entry: unknown) => entry === undefined || (isRecord(entry) && Object.keys(entry).length <= 32
    && Object.entries(entry).every(([key, number]) => DETAIL_KEY.test(key) && unit(number)));
  const key = (entry: unknown) => entry === undefined || (typeof entry === "string" && DETAIL_KEY.test(entry));
  return isRecord(value) && (value.skinTone === undefined || unit(value.skinTone)) && key(value.iris) && key(value.age)
    && values(value.controls) && values(value.marks);
}

/** A face choice is a small map of bundle feature ids to option ids. */
export function isFaceChoice(value: unknown): value is FaceChoice {
  return isRecord(value) && Object.keys(value).length <= 16
    && Object.entries(value).every(([feature, option]) => FACE_ID.test(feature) && typeof option === "string" && FACE_ID.test(option));
}

export function hatOption(style: HatStyle) {
  const option = HAT_OPTIONS.find((candidate) => candidate.id === style);
  if (!option) throw new Error(`Unknown hat style: ${style}`);
  return option;
}

export function equipmentForAppearance(
  character: CharacterPreview,
  appearance: CharacterAppearance,
): EquipmentItem[] {
  const hat = hatOption(appearance.hat);
  return character.equipment.map((item) =>
    item.slot === "Head" ? { slot: "Head", name: hat.name, accent: hat.accent } : { ...item },
  );
}

export function storageKeyForCharacter(characterId: string): string {
  if (!characterId) throw new Error("Character ID is required for local save storage");
  return `${SAVE_KEY_PREFIX}.${characterId}`;
}

export function saveCharacter(
  storage: CharacterStorage,
  characterId: string,
  appearance: CharacterAppearance,
): SavedCharacter {
  hatOption(appearance.hat);
  if (!isHairStyle(appearance.hair) || !isHairColor(appearance.hairColor)) {
    throw new Error("Character hair is invalid");
  }
  if (!isFaceChoice(appearance.face)) {
    throw new Error("Character face is invalid");
  }
  if (!isFacialHairStyle(appearance.facialHair) || !isFacialHairColor(appearance.facialHairColor)) {
    throw new Error("Character facial hair is invalid");
  }
  if (!isFaceDetail(appearance.detail)) {
    throw new Error("Character face detail is invalid");
  }
  const saved: SavedCharacter = {
    schemaVersion: SAVE_SCHEMA_VERSION,
    characterId,
    appearance: { ...appearance, face: { ...appearance.face }, detail: copyDetail(appearance.detail) },
  };
  storage.setItem(storageKeyForCharacter(characterId), JSON.stringify(saved));
  return saved;
}

export function loadCharacter(storage: CharacterStorage, characterId: string): SavedCharacter | null {
  const raw = storage.getItem(storageKeyForCharacter(characterId));
  if (raw === null) return null;

  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    throw new Error("Saved character is not valid JSON");
  }

  if (!isRecord(value) || ![1, 2, 3, SAVE_SCHEMA_VERSION].includes(value.schemaVersion as number)) {
    throw new Error("Unsupported saved character schema");
  }
  if (value.characterId !== characterId) {
    throw new Error("Saved character identity does not match the selected character");
  }
  if (!isRecord(value.appearance) || !isHatStyle(value.appearance.hat)) {
    throw new Error("Saved character appearance is invalid");
  }
  const { hair = DEFAULT_LOOK.hair, hairColor = DEFAULT_LOOK.hairColor } = value.appearance;
  if (!isHairStyle(hair) || !isHairColor(hairColor)) {
    throw new Error("Saved character hair is invalid");
  }
  const face = value.schemaVersion === 1 ? DEFAULT_LOOK.face : value.appearance.face;
  if (!isFaceChoice(face)) {
    throw new Error("Saved character face is invalid");
  }
  const { facialHair = DEFAULT_LOOK.facialHair, facialHairColor = DEFAULT_LOOK.facialHairColor } =
    (value.schemaVersion === 3 || value.schemaVersion === SAVE_SCHEMA_VERSION ? value.appearance : {}) as Record<string, unknown>;
  if (!isFacialHairStyle(facialHair) || !isFacialHairColor(facialHairColor)) {
    throw new Error("Saved character facial hair is invalid");
  }
  const { detail = DEFAULT_LOOK.detail } = (value.schemaVersion === SAVE_SCHEMA_VERSION ? value.appearance : {}) as Record<string, unknown>;
  if (!isFaceDetail(detail)) {
    throw new Error("Saved character face detail is invalid");
  }

  return {
    schemaVersion: SAVE_SCHEMA_VERSION,
    characterId,
    appearance: { hat: value.appearance.hat, hair, hairColor, face: { ...face }, facialHair, facialHairColor, detail: copyDetail(detail) },
  };
}

/** A face detail's own copy. */
function copyDetail(detail: FaceDetail): FaceDetail {
  return {
    ...detail,
    ...(detail.controls ? { controls: { ...detail.controls } } : {}),
    ...(detail.marks ? { marks: { ...detail.marks } } : {}),
  };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
