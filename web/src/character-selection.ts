export type EquipmentItem = {
  slot: string;
  name: string;
};

export type CharacterClassId = "warden" | "ranger" | "arcanist" | "necromancer" | "rogue" | "cleric" | "druid";
export type CharacterSex = "male" | "female";

export type CharacterClassDefinition = {
  id: CharacterClassId;
  name: string;
  summary: string;
};

export const CHARACTER_CLASSES: readonly CharacterClassDefinition[] = [
  {
    id: "warden",
    name: "Warden",
    summary: "Armored frontline fighter",
  },
  {
    id: "ranger",
    name: "Ranger",
    summary: "Mobile ranged scout",
  },
  {
    id: "arcanist",
    name: "Arcanist",
    summary: "Arcane ranged spellcaster",
  },
  {
    id: "necromancer",
    name: "Necromancer",
    summary: "Shadow caster who drains life",
  },
  {
    id: "rogue",
    name: "Rogue",
    summary: "Dagger fighter who poisons and stuns",
  },
  {
    id: "cleric",
    name: "Cleric",
    summary: "Holy caster who heals and shields allies",
  },
  {
    id: "druid",
    name: "Druid",
    summary: "Nature caster who roots foes and heals allies",
  },
];

export const MAX_CHARACTER_SLOTS = 8;

export type CharacterPreview = {
  id: string;
  name: string;
  race: string;
  sex: CharacterSex;
  classId: CharacterClassId;
  className: string;
  level: number;
  /** The items a Battle Royale loadout chose; other characters wear what their record holds. */
  equipment?: readonly EquipmentItem[];
  /** The start zone (`?start=` name) it was made for (#2117); once played, its record says where it is. */
  start?: string;
};

export type CharacterCreationDraft = {
  name: string;
  sex: CharacterSex;
  classId: CharacterClassId;
  start?: string;
};

export function isCharacterClassId(value: unknown): value is CharacterClassId {
  return CHARACTER_CLASSES.some((candidate) => candidate.id === value);
}

export function isCharacterSex(value: unknown): value is CharacterSex {
  return value === "male" || value === "female";
}

export function characterClass(classId: CharacterClassId): CharacterClassDefinition {
  const definition = CHARACTER_CLASSES.find((candidate) => candidate.id === classId);
  if (!definition) {
    throw new Error(`Unknown character class: ${classId}`);
  }
  return definition;
}

/**
 * The local character-name policy (#1245), the same as `mmorpg-client-model`'s `character_name.rs`:
 * the roster loads before the wasm module, so the rule is kept here too and both check
 * `fixtures/character-names.json` (`tests/character-names.test.ts`).
 */
export function normalizeCharacterName(value: string): string {
  const normalized = value.trim().replace(/\s+/g, " ");
  const length = Array.from(normalized).length;
  if (length < 2 || length > CHARACTER_NAME_MAX_LENGTH) {
    throw new Error("Character name must be between 2 and 24 characters.");
  }
  if (!CHARACTER_NAME_PATTERN.test(normalized)) {
    throw new Error("Character name may contain letters, spaces, apostrophes, and hyphens.");
  }
  return normalized;
}

export const CHARACTER_NAME_MAX_LENGTH = 24;
const CHARACTER_NAME_PATTERN = /^\p{Alphabetic}[\p{Alphabetic}\p{M} '\u2019-]*$/u;

/**
 * Whether `value` can still grow into a name the policy accepts (#1331, the on-screen keyboard): empty, or a letter
 * first and only letters, marks, spaces, apostrophes and hyphens after it, within the length limit.
 */
export function isCharacterNamePrefix(value: string): boolean {
  return value === "" || (Array.from(value).length <= CHARACTER_NAME_MAX_LENGTH && CHARACTER_NAME_PATTERN.test(value));
}

/** The form two names are compared in: NFKC, then lowercase. */
export function comparableName(value: string): string {
  return value.normalize("NFKC").toLowerCase();
}

/** Upper bound on local ID numbers, so retired identities cannot make allocation unbounded. */
export const MAX_LOCAL_CHARACTER_ID = 1024;

/**
 * Allocates the lowest free local ID that is neither in the roster nor retired.
 * An ID is retired while any per-character save still references it, so a new
 * character never inherits a former character's checkpoint or appearance.
 */
function nextLocalCharacterId(
  existing: readonly CharacterPreview[],
  isRetired: (id: string) => boolean,
): string {
  const ids = new Set(existing.map((character) => character.id));
  for (let slot = 1; slot <= MAX_LOCAL_CHARACTER_ID; slot += 1) {
    const candidate = `local-${slot}`;
    if (!ids.has(candidate) && !isRetired(candidate)) {
      return candidate;
    }
  }
  throw new Error("No local character slot is available.");
}

export function localCharacterPreview(
  id: string,
  name: string,
  classId: CharacterClassId,
  sex: CharacterSex,
  start?: string,
): CharacterPreview {
  if (!/^local-[1-9][0-9]*$/.test(id)) {
    throw new Error("Local character ID is invalid.");
  }
  const normalizedName = normalizeCharacterName(name);
  const definition = characterClass(classId);
  return {
    id,
    name: normalizedName,
    race: "Human",
    sex,
    classId,
    className: definition.name,
    level: 1,
    ...(start === undefined ? {} : { start }),
  };
}

export function createCharacterPreview(
  draft: CharacterCreationDraft,
  existing: readonly CharacterPreview[],
  isRetired: (id: string) => boolean = () => false,
): CharacterPreview {
  if (existing.length >= MAX_CHARACTER_SLOTS) {
    throw new Error(`All ${MAX_CHARACTER_SLOTS} character slots are full.`);
  }
  const name = normalizeCharacterName(draft.name);
  if (existing.some((candidate) => comparableName(candidate.name) === comparableName(name))) {
    throw new Error("A character with that name already exists in this local roster.");
  }
  return localCharacterPreview(nextLocalCharacterId(existing, isRetired), name, draft.classId, draft.sex, draft.start);
}

/** The ID a drafted character's preview has until it is created. */
export const DRAFT_CHARACTER_ID = "draft";

export function draftCharacterPreview(draft: CharacterCreationDraft): CharacterPreview {
  const definition = characterClass(draft.classId);
  const rawName = draft.name.trim().replace(/\s+/g, " ");
  return {
    id: DRAFT_CHARACTER_ID,
    name: rawName || "New character",
    race: "Human",
    sex: draft.sex,
    classId: draft.classId,
    className: definition.name,
    level: 1,
    ...(draft.start === undefined ? {} : { start: draft.start }),
  };
}

export const PREVIEW_CHARACTER: CharacterPreview = {
  id: "aelric-stormward",
  name: "Aelric Stormward",
  race: "Human",
  sex: "male",
  classId: "warden",
  className: "Warden",
  level: 18,
};
