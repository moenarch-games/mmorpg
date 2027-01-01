import * as world from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { EquipmentItem } from "../character-selection";
import type { PhysiqueModel } from "../physique";
import type { LocalCharacters } from "./local-characters";
import type { StartZone } from "./start-zone";

/** The same character bindings are linked into both browser Wasm modules. */
export type PickerBindings = Pick<typeof world,
  "startZones" | "committedZone" | "committedArea" | "committedLevel" | "committedEquipment" | "starterEquipment" | "physiqueModel" | "committedPhysique" | "customizePhysique"
  | "appearanceFromSave" | "faceEditorOptions" | "creatorModel" | "randomAppearance" | "customizeAppearance">;

let picker: PickerBindings = world;

/** Selects WebGPU's already loaded bindings before making the picker interactive. */
export function usePickerBindings(bindings: PickerBindings): void {
  picker = bindings;
}

/** The zones a local world can start in (#2117), the default first; call after the module loaded. */
export function startZones(): StartZone[] {
  return JSON.parse(picker.startZones()) as StartZone[];
}

/** The ID of the start zone a stored local character plays in, or null if it was never played (#2117). */
export function committedZone(characters: LocalCharacters, characterId: string): number | null {
  return picker.committedZone(characters.entries, characterId) ?? null;
}

/** The area id of a stored local character's committed location, or null (#240). */
export function committedArea(characters: LocalCharacters, characterId: string): number | null {
  return picker.committedArea(characters.entries, characterId) ?? null;
}

/** The committed level of a stored local character, or null if it was never played. */
export function committedLevel(characters: LocalCharacters, characterId: string): number | null {
  return picker.committedLevel(characters.entries, characterId) ?? null;
}

/** What a stored local character wears, or null if it was never played. */
export function committedEquipment(characters: LocalCharacters, characterId: string): EquipmentItem[] | null {
  const worn = picker.committedEquipment(characters.entries, characterId);
  return worn === undefined ? null : JSON.parse(worn) as EquipmentItem[];
}

/** What a new character of the class with wire value `classId` enters with; call after the module loaded. */
export function starterEquipment(classId: number): EquipmentItem[] {
  return JSON.parse(picker.starterEquipment(classId)) as EquipmentItem[];
}

/** `mmorpg-core`'s physique layout (#634, #1370): the values and which are cosmetic; call after the module loaded. */
export function physiqueModel(): PhysiqueModel {
  return JSON.parse(picker.physiqueModel()) as PhysiqueModel;
}

/** The committed physique of a stored local character, or null if it was never played. */
export function committedPhysique(characters: LocalCharacters, characterId: string): number[] | null {
  const values = picker.committedPhysique(characters.entries, characterId);
  return values ? Array.from(values) : null;
}

/**
 * Saves `values` to a stored local character under its lease while this tab holds it; rejects
 * while another tab plays it. Resolves false, changing nothing, for a character never stored.
 */
export async function customizePhysique(characters: LocalCharacters, characterId: string, values: readonly number[]): Promise<boolean> {
  const release = await characters.hold(characterId);
  try {
    return picker.customizePhysique(characters.entries, characterId, Uint16Array.from(values), characters.nextZoneEpoch());
  } finally {
    release();
  }
}

/**
 * A character's look (#1371) as the appearance bytes every look call takes: the save's hairstyle, hair colour and face
 * with the fixed-point `physique`, and its facial hair with that hair's own colour (`hair` follows the hair, #1373).
 * Ids the catalogue does not know read as that part's default.
 */
export function appearanceFromSave(hair: string, hairColor: string, face: Readonly<Record<string, string>>, physique: readonly number[],
  facialHair = "clean-shaven", facialHairColor = "hair", detail: FaceDetailSave | null = null): Uint8Array {
  return picker.appearanceFromSave(hair, hairColor, JSON.stringify(face), Uint16Array.from(physique), facialHair,
    facialHairColor === "hair" ? undefined : facialHairColor, detail === null ? undefined : JSON.stringify(detail));
}

/**
 * A saved face detail (#1372, `mmorpg-character-wasm`'s `face_detail`): the skin tone in [0, 1], the iris and age keys, each
 * face control's value in [0, 1] (0.5 neutral) and each mark's strength in [0, 1]. Missing values are their defaults.
 */
export type FaceDetailSave = {
  skinTone?: number; iris?: string; age?: string;
  controls?: Readonly<Record<string, number>>; marks?: Readonly<Record<string, number>>;
};

/** One face editor option (#1372): a stable key and the descriptor's label (marks also their overlay group). */
export type FaceEditorOption = { id: string; label: string; group?: string };
/**
 * What a player body's face offers the editor (#1372, `units::face::editor_options`, shared with the native editor of
 * #1374): its controls, the skin tone's stops, irises, ages, marks and authored presets. A capability it lacks is absent.
 */
export type FaceEditorOptions = {
  controls: FaceEditorOption[];
  skinTone: { stops: { id: string; label: string; factor: number[] }[]; default: number } | null;
  irises: FaceEditorOption[]; ages: FaceEditorOption[]; marks: FaceEditorOption[];
  presets: { id: string; label: string; controls: Record<string, number>; features: Record<string, string> | null }[];
};

/** The face editor's options of a body's `humanoid-appearance`; call after the module loaded. */
export function faceEditorOptions(appearance: unknown): FaceEditorOptions {
  return JSON.parse(picker.faceEditorOptions(JSON.stringify(appearance))) as FaceEditorOptions;
}

/**
 * What a player body draws for a saved face detail (#1372, `units::face`, as the native client draws it): control and
 * age morph weights, the painted skin's age, the complexion overlays over the head material, the skin tone and the iris.
 * `appearance` is the body's `humanoid-appearance` JSON text.
 */
export type FaceDetailLook = {
  morphs: Record<string, number>; ageSkin: string;
  overlays: { material: string; weight: number }[]; overlayMaterial: string | null; neutral: number | null;
  tone: { factor: [number, number, number]; materials: string[] } | null;
  iris: { material: string; option: string } | null;
};
export function faceLook(appearance: string, detail: FaceDetailSave): FaceDetailLook {
  return JSON.parse(world.faceLook(appearance, JSON.stringify(detail))) as FaceDetailLook;
}

/** How the preview frames a creator group (#1374): the whole figure, head and shoulders (#1528) or a close-up of the head. */
export type CreatorFraming = "full-body" | "portrait" | "face";
/** One creation step (#1528, `creator::CreationStep`): its rail label, heading, hint, groups and framing. */
export type CreationStepCard = {
  id: string; label: string; title: string; hint: string; groups: string[]; framing: CreatorFraming; optional: boolean;
};
/**
 * The creator's shared layout (#1374, `mmorpg_client_model::creator::layout`, the native editor's too): the six groups
 * in order with their headings, hints and framing, and the group id of each part, face feature and descriptor control
 * group.
 */
export type CreatorModel = {
  groups: { id: string; label: string; hint: string; framing: CreatorFraming }[];
  steps: CreationStepCard[];
  /** How far each framing has moved the camera from the whole figure (0) to the face (1). */
  framings: Record<CreatorFraming, number>;
  parts: Record<string, string>; features: Record<string, string>; controlGroups: Record<string, string>;
};
export function creatorModel(): CreatorModel {
  return JSON.parse(picker.creatorModel()) as CreatorModel;
}

/** A random look in the page's save shape (#1374, the shared `units::creator::random_look`). */
export type RandomLook = {
  hair: string; hairColor: string; face: Record<string, string>; facialHair: string; facialHairColor: string;
  detail: FaceDetailSave; physique: number[];
};
/** A random look for the player body `body` (`humanoid.body.female`) from its `humanoid-appearance` `descriptor`. */
export function randomAppearance(body: string, descriptor: unknown, seed: number): RandomLook {
  return JSON.parse(picker.randomAppearance(body, JSON.stringify(descriptor), seed >>> 0)) as RandomLook;
}

/**
 * Saves the look `look` (appearance bytes) to a stored local character under its lease while this tab holds it (#1371);
 * rejects while another tab plays it. Resolves false, changing nothing, for a character never stored.
 */
export async function customizeAppearance(characters: LocalCharacters, characterId: string, look: Uint8Array): Promise<boolean> {
  const release = await characters.hold(characterId);
  try {
    return picker.customizeAppearance(characters.entries, characterId, look, characters.nextZoneEpoch());
  } finally {
    release();
  }
}
