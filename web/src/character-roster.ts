import {
  MAX_CHARACTER_SLOTS,
  PREVIEW_CHARACTER,
  comparableName,
  isCharacterClassId,
  isCharacterSex,
  localCharacterPreview,
  type CharacterPreview,
} from "./character-selection";
import { storageKeyForCharacter } from "./character-customization";
import { pendingPhysiqueKey } from "./physique";
import { bindingProfileKey } from "./settings/binding-profiles";
import { characterEntryKey } from "./world/local-characters";

const ROSTER_SCHEMA_VERSION = 1;
export const ROSTER_KEY = "mmorpg.offline-roster.v1";
const MAX_ROSTER_BYTES = 8192;

export type CharacterRosterStorage = Pick<Storage, "getItem" | "setItem">;

type StoredCharacter = {
  id: string;
  name: string;
  classId: unknown;
  sex: unknown;
  /** Its start zone (#2117); characters stored before it could be chosen have none. */
  start?: unknown;
};

function record(value: unknown, keys: readonly string[], optional: readonly string[] = []): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new Error("Local character roster is invalid.");
  }
  const result = value as Record<string, unknown>;
  if (Object.keys(result).some((key) => !keys.includes(key) && !optional.includes(key)) || keys.some((key) => !Object.hasOwn(result, key))) {
    throw new Error("Local character roster has missing or unsupported fields.");
  }
  return result;
}

function decodeStoredCharacter(value: unknown): CharacterPreview {
  const stored = record(value, ["id", "name", "classId", "sex"], ["start"]) as StoredCharacter;
  if (typeof stored.id !== "string" || typeof stored.name !== "string" ||
      !isCharacterClassId(stored.classId) || !isCharacterSex(stored.sex) ||
      (stored.start !== undefined && (typeof stored.start !== "string" || !/^[a-z][a-z-]{0,31}$/.test(stored.start)))) {
    throw new Error("Local character roster contains an invalid character.");
  }
  return localCharacterPreview(stored.id, stored.name, stored.classId, stored.sex, stored.start);
}

export function loadCreatedCharacters(storage: CharacterRosterStorage): CharacterPreview[] {
  const raw = storage.getItem(ROSTER_KEY);
  if (raw === null) {
    return [];
  }
  if (raw.length > MAX_ROSTER_BYTES || new TextEncoder().encode(raw).byteLength > MAX_ROSTER_BYTES) {
    throw new Error("Local character roster is too large.");
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    throw new Error("Local character roster is not valid JSON.");
  }
  const envelope = record(parsed, ["schemaVersion", "characters"]);
  if (envelope.schemaVersion !== ROSTER_SCHEMA_VERSION || !Array.isArray(envelope.characters)) {
    throw new Error("Unsupported local character roster schema.");
  }
  if (envelope.characters.length > MAX_CHARACTER_SLOTS - 1) {
    throw new Error("Local character roster exceeds the available slots.");
  }

  const characters = envelope.characters.map(decodeStoredCharacter);
  const ids = new Set<string>([PREVIEW_CHARACTER.id]);
  const names = new Set<string>([comparableName(PREVIEW_CHARACTER.name)]);
  for (const character of characters) {
    const name = comparableName(character.name);
    if (ids.has(character.id) || names.has(name)) {
      throw new Error("Local character roster contains duplicate identity.");
    }
    ids.add(character.id);
    names.add(name);
  }
  return characters;
}

const SELECTED_KEY = "mmorpg.selected-character.v1";

/** The character the player last chose or made in this browser, which the page opens on. */
export function selectedCharacterId(storage: Pick<Storage, "getItem">): string | null {
  return storage.getItem(SELECTED_KEY);
}

export function rememberSelectedCharacter(storage: Pick<Storage, "setItem">, id: string): void {
  storage.setItem(SELECTED_KEY, id);
}

export function saveCreatedCharacters(
  storage: CharacterRosterStorage,
  characters: readonly CharacterPreview[],
): void {
  if (characters.length > MAX_CHARACTER_SLOTS - 1) {
    throw new Error("Local character roster exceeds the available slots.");
  }
  const ids = new Set<string>();
  const names = new Set<string>();
  const stored = characters.map((character) => {
    const validated = localCharacterPreview(character.id, character.name, character.classId, character.sex, character.start);
    const name = comparableName(validated.name);
    if (ids.has(validated.id) || names.has(name)) {
      throw new Error("Local character roster contains duplicate identity.");
    }
    ids.add(validated.id);
    names.add(name);
    return {
      id: validated.id,
      name: validated.name,
      classId: validated.classId,
      sex: validated.sex,
      ...(validated.start === undefined ? {} : { start: validated.start }),
    };
  });
  const raw = JSON.stringify({ schemaVersion: ROSTER_SCHEMA_VERSION, characters: stored });
  if (new TextEncoder().encode(raw).byteLength > MAX_ROSTER_BYTES) {
    throw new Error("Local character roster is too large.");
  }
  storage.setItem(ROSTER_KEY, raw);
}

/**
 * True while a stored character entry, an appearance save, a pending physique or a key-binding profile still exists for `characterId`.
 * Such an identity must not be reissued to a new character, even when the roster
 * entry itself was lost or reset. Unreadable storage retains nothing.
 */
export function hasRetainedCharacterSaves(storage: CharacterRosterStorage, characterId: string): boolean {
  try {
    return storage.getItem(characterEntryKey(characterId)) !== null ||
      storage.getItem(storageKeyForCharacter(characterId)) !== null ||
      storage.getItem(pendingPhysiqueKey(characterId)) !== null ||
      storage.getItem(bindingProfileKey(characterId)) !== null;
  } catch {
    return false;
  }
}

/**
 * Combines the roster another tab may have written with this tab's in-memory view.
 * Stored characters come first in stored order; in-memory local characters that are
 * absent from storage are kept after them, so neither side's characters are dropped.
 */
export function mergeStoredRoster(
  inMemory: readonly CharacterPreview[],
  stored: readonly CharacterPreview[],
): CharacterPreview[] {
  const storedIds = new Set(stored.map((character) => character.id));
  return [
    PREVIEW_CHARACTER,
    ...stored,
    ...inMemory.filter((character) => character.id !== PREVIEW_CHARACTER.id && !storedIds.has(character.id)),
  ];
}
