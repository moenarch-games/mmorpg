import { wolfCoat } from "./wolf-coat";
import { FightRig, type FightLines } from "./fight-rig";
import * as THREE from "three";
import { KTX2Loader } from "three/examples/jsm/loaders/KTX2Loader.js";
import { MeshoptDecoder } from "three/examples/jsm/libs/meshopt_decoder.module.js";
import type { ThreeSceneRenderer } from "@moritzbrantner/three-d-renderer";
import { GLTFLoader, type GLTF } from "three/examples/jsm/loaders/GLTFLoader.js";
import { LitMaterial } from "@moritzbrantner/three-lighting";
import { clone as cloneSkinned } from "three/examples/jsm/utils/SkeletonUtils.js";
import { mergeUnitMeshes, releaseUnit, type MergedUnit } from "./merged-unit";
import { attachLevels, FigureLevels, loadLevels, type FigureChain } from "./figure-lods";
import { holdWhileHidden } from "../held-matrices";
import type { EntityRef } from "../../entity-ref";
import { loadGraph } from "../../load-graph/load-graph";
import {
  bodyLodChain, carriedPlacements, clearArmPose, declaredChains, equipmentTables, figureAppearance, figureScale, garmentShell, loadoutAttachments,
  offhandArmPose, offhandSocket, onBodySurface, seatPlace, surfaceJoints, varyPreset,
} from "../wasm-runtime";
import { faceEditorOptions, faceLook, randomAppearance, type FaceDetailLook, type FaceDetailSave, type FaceEditorOptions, type RandomLook } from "../character-picker";
import { garmentLitMaterial, isGarmentMaterial, Wardrobe } from "./garment-wardrobe";
import { ChainSway, declareChains } from "./chain-sway";
import {
  bundleEntry, entryFile, EQUIPMENT, equipmentIndex, equipmentSource, equipmentUrl, itemBounds, itemFrame, loadGripped, measureItem,
  releaseJson, releaseUrl, type DownloadEntry, type EquipmentSource,
} from "./equipment-models";
import type { FigureKeys } from "../../generated/mmorpg-wasm/mmorpg_wasm.js";
import { bundleUrl, presentationAssets } from "../presentation-assets";
import { fetchJson, retriedLoader, retrying } from "./retried-loads";
import { BASE_FAMILY, clipFamilies, FamilyClips, starterFamilies } from "./clip-families";
import { PLACE, type ChoreCarry, type ClassOutfit, type ClipLayer, type Hair as PresentedHair, type HeldPlacement, type ImportedModelKind, type ImportedRequest, type LayerMask, type Loadout as CarriedLoadout } from "../unit-presenter";

type QuaterniusKind = ImportedModelKind;
/**
 * What a model carries: a Warden's sword and shield (#156), a Ranger's bow and quiver (#244), the
 * Rogue's dagger, a caster's staff (asset-tooling #375), the Arcanist's staff and tome or the
 * Cleric's mace (#379), a guard's sword, or nothing.
 */
type Loadout = CarriedLoadout | null;
/**
 * The viewer's headwear (#374): the class outfit's own (#379), an authored item on the
 * `head.armor` socket, the bundle's own hood, or none. Units without a viewer style keep the
 * bundle's default look.
 */
export type Headwear = "class" | "wayfarer-hood" | "ranger-cap" | "ironcrest-helm" | "none";
/** A drawn hair (#376, #1373): a hairstyle key (or bald) in a colour, with facial hair in its own colour. */
export type Hair = PresentedHair;
/** One body's fit of a hair piece (`units::hair::Fit`): its kit and the entry variant drawn on that body. */
type HairFit = { kit: "hair" | "body" | "textured"; variant: string };
/** The shared fit catalogue (#1373, `units::hair`) as `mmorpg-wasm`'s equipment tables carry it. */
type HairCatalogue = {
  /** Per hairstyle key its kit entry (null for bald) and each body's fit. */
  hair: Readonly<Record<string, { entry: string | null; male: HairFit | null; female: HairFit | null }>>;
  /** Each body's default hairstyle key: what a style it lacks shows. */
  defaults: Readonly<Record<"male" | "female", string>>;
  /** Per facial hair key: `stubble`, a hair kit beard entry or null (clean-shaven). */
  facialHair: Readonly<Record<string, string | null>>;
  /** Per colour key its kits' tint id. */
  colours: Readonly<Record<string, string>>;
  texturedKit: string;
  texturedDescriptor: string;
};
/**
 * What a figure wears besides its loadout, as the shared presentation dresses it (`imported::dress`,
 * `Hat::attachments`, `HairStyle`, the crossbow's bolt, the chores and the signal horn, #1059): the
 * table the native client dresses from too.
 */
type EquipmentTables = {
  /** Per headwear choice but `none`, its items on their sockets. */
  headwear: Readonly<Record<Exclude<Headwear, "none">, readonly { key: string; socket: string }[]>>;
  /** Headwear residents wear through their presets: the farmer's straw hat (#418). */
  residentHeadwear: readonly { key: string; socket: string }[];
  /** The figure the headwear is fitted to; the others go without it. */
  headwearFigure: string;
  /** Per Ranger figure hairstyle (#376), its `humanoid-appearance` entry, fetched in the tintable `hairVariant`. */
  hair: Readonly<Record<string, string>>;
  hairVariant: string;
  /** The player bodies' fit catalogue (#1373). */
  hairCatalogue: HairCatalogue;
  /** The socket a hairstyle rides (`imported::HAIR_SOCKET`). */
  hairSocket: string;
  crossbow: { key: string; leftJoint: string };
  /** The arrow standing in for the crossbow's bolt, scaled by `scale`, and its rest in the groove (#607). */
  bolt: { key: string; handSocket: string; scale: number; groove: { translation: [number, number, number]; rotation: [number, number, number, number] } };
  /** Every chore item on its socket (#904, `units::chores`). */
  chores: readonly ChoreCarry[];
  /** The Redbrand signaler's horn (#952, `units::signal::HORN`). */
  signalHorn: ChoreCarry;
  /** The bow's nock joint and the axis it draws along (`imported::BOW_NOCK_JOINT`, `BOW_DRAW_AXIS`, #556). */
  bow: { nockJoint: string; drawAxis: [number, number, number] };
  /** The throwables a dagger carrier (`carriers`, by loadout) holds hidden on `socket` for its throws (#611). */
  throwables: { socket: string; items: readonly string[]; carriers: readonly string[] };
  /** The sockets whose items hang loose and swing (`sway::HANGING_SOCKETS`, Atlas 6.6.39). */
  hangingSockets: readonly string[];
  /** The upper body's root joint (`imported::UPPER_BODY_ROOT`): spine, arms and head move under it. */
  upperBodyRoot: string;
  /** The bundle outfit whose plates an equipped drop wears (`imported::DROP_ARMOR_OUTFIT`, #379). */
  dropArmorOutfit: string;
  classTrim: Record<string, [number, number, number]>;
};

let equipment: EquipmentTables | null = null;

/** The shared equipment tables, read from the module once; needs the module loaded. */
function equipmentOf(): EquipmentTables {
  equipment ??= JSON.parse(equipmentTables()) as EquipmentTables;
  return equipment;
}

/** The authored items `headwear` wears; `none` wears nothing. */
function headwearItems(headwear: Headwear): readonly { key: string; socket: string }[] {
  return headwear === "none" ? [] : equipmentOf().headwear[headwear];
}
/**
 * How the viewer's Ranger is dressed: carried items, headwear and hair. Units without a viewer
 * look (`headwear` and `hair` null) keep the bundle's default: the hood up, no hair.
 */
type Dress = {
  fight?: boolean;
  loadout: Loadout; headwear: Headwear | null; hair: Hair | null; face: FaceChoice | null; resident: string | null;
  /** The Ranger figure a resident is drawn on (`imported::Figure`, #493). */
  figure: string | null;
  /** A varied resident's look seed (asset-tooling #380), once that look has loaded. */
  variety: number | null;
  /** A player's class starter outfit (#379), once its preset has loaded. */
  outfit: ClassOutfit | null;
  /** The viewer's physique (#633), by slider key in [0, 1]; null keeps the bundle's average body. */
  physique: PhysiqueLook | null;
  /** A player's skin tone and face detail (#1372); null keeps the authored face. */
  detail: FaceDetailSave | null;
  /** The load a player carries in both arms (#1077), hung on its chest socket; null for empty arms and residents. */
  load: ChoreCarry | null;
  /**
   * A player or resident dressed from the garment library on a generic body (#1332, #1646): its body and the class
   * whose starter outfit it wears (empty: unclassed) or the resident's outfit (`Resident::key`) with its equipped
   * armour drops, once the body and every garment have loaded;
   * null keeps the Ranger figure.
   */
  garments?: { sex: "male" | "female"; classId: string; drops: readonly number[] } | null;
  /** A monster's drawn level of detail (#1704), once that level has loaded; 0 its finest. */
  level?: number;
};
/** Cosmetic physique morphs (#633, #1370) by canonical key, normalized to [0, 1] with 0.5 neutral. */
export type PhysiqueLook = Readonly<Record<string, number>>;
/** What a figure can draw for the editor: its headwear, hairstyle keys and facial hair keys (#1373), and the knight. */
export type PlayerAppearanceOptions = {
  headwear: readonly Headwear[]; hair: readonly string[]; facialHair: readonly string[]; knight: boolean;
  /** A player body's face detail options (#1372, the shared `units::face::editor_options`); null for a Ranger figure. */
  face: FaceEditorOptions | null;
  /** A random look within what this player body offers (#1374, the shared `units::creator::random_look`); null for a Ranger figure. */
  random: ((seed: number) => RandomLook) | null;
};
type ShapeControl = { min: number; max: number; default: number; lower: string; upper: string };
type PhysiqueSupport = { controls: Readonly<Record<string, ShapeControl>>; supported: readonly string[]; stature: number };

/**
 * The bounded local cosmetic morphs a player still chooses (Atlas 5.1.i1370, `mmorpg-core`'s
 * `PhysiqueParam::COSMETIC`): bust and glute fullness from the descriptor's controls, jaw width on
 * the face keys and jaw projection. Build, height and proportion controls are retired and never drawn.
 */
const COSMETIC_MORPHS: ReadonlySet<string> = new Set(["bustFullness", "gluteFullness", "jawWidth", "jawProjection"]);

/**
 * The extra root scale that draws a player body at the one ordinary player stature (#1370): one over its
 * descriptor's `stature.ofMale`, so the woman's body stands as tall as the man's instead of her NPC stature
 * (0.93 of his). Sockets, held items and the rig follow the uniform scale. NPCs never take it.
 */
export function playerStatureScale(appearance: unknown): number {
  const ofMale = (appearance as { stature?: { ofMale?: unknown } } | null)?.stature?.ofMale;
  return typeof ofMale === "number" && Number.isFinite(ofMale) && ofMale > 0 ? 1 / ofMale : 1;
}

/** Read only cosmetic controls whose declared targets really exist on the loaded base/LOD. */
export function physiqueSupport(appearance: unknown, variant: string, model: THREE.Object3D): PhysiqueSupport {
  const value = appearance as { physique?: { variants?: string[]; controls?: Record<string, ShapeControl> } };
  const targets = new Set<string>();
  model.traverse((child) => {
    if (child instanceof THREE.Mesh) {
      for (const name of Object.keys(child.morphTargetDictionary ?? {})) { targets.add(name); }
    }
  });
  const controls = Object.fromEntries(Object.entries(value.physique?.controls ?? {}).filter(([key, control]) =>
    COSMETIC_MORPHS.has(key) && value.physique?.variants?.includes(variant) && control.min === 0 && control.default === 0.5 &&
    control.max === 1 && targets.has(control.lower) && targets.has(control.upper)));
  const supported = Object.keys(controls);
  if (targets.has("face.broad") && targets.has("face.narrow")) { supported.push("jawWidth"); }
  return { controls, supported, stature: playerStatureScale(appearance) };
}

/**
 * Continuous weights for the loaded base's cosmetic morphs (#635, #1370). Jaw width retains the
 * existing face keys; each cosmetic control names its actual lower/upper keys. No value changes
 * the body's size: capsule, reach, stature and stats never read this result.
 */
export function physiqueShape(physique: PhysiqueLook, controls: Readonly<Record<string, ShapeControl>> = {}):
  { build: Record<string, number>; jaw: Record<string, number> } {
  const signed = (key: string) => Math.max(-1, Math.min(1, ((physique[key] ?? 0.5) - 0.5) * 2));
  const jaw = signed("jawWidth");
  const build: Record<string, number> = {};
  for (const [key, control] of Object.entries(controls)) {
    if (!COSMETIC_MORPHS.has(key)) { continue; }
    const value = signed(key);
    build[control.lower] = Math.max(0, -value);
    build[control.upper] = Math.max(0, value);
  }
  return { build, jaw: { "face.broad": Math.max(0, jaw), "face.narrow": Math.max(0, -jaw) } };
}

/**
 * Shapes a dressed player `model` (after its face and worn items) by its cosmetic `physique`. Set
 * once when the look is built or edited, and baked into the merged meshes.
 */
function applyPhysique(model: THREE.Object3D, physique: PhysiqueLook, support: PhysiqueSupport): void {
  const { build, jaw } = physiqueShape(physique, support.controls);
  model.traverse((child) => {
    if (!(child instanceof THREE.Mesh) || !child.morphTargetInfluences || !child.morphTargetDictionary) { return; }
    const influences = child.morphTargetInfluences;
    for (const [target, weight] of Object.entries(build)) {
      const index = child.morphTargetDictionary[target];
      if (index !== undefined) { influences[index] = weight; }
    }
    // The jaw composes with the chosen face option, which set these keys already.
    for (const [target, weight] of Object.entries(jaw)) {
      const index = child.morphTargetDictionary[target];
      if (index !== undefined) { influences[index] = Math.min(1, influences[index]! + weight); }
    }
  });
}
/** The viewer's face (#411): a `humanoid-appearance.face` feature id to one of its option ids. */
export type FaceChoice = Readonly<Record<string, string>>;
/** One face feature the bundle offers (#411), with its options' morph-target weights. */
export type FaceFeature = {
  id: string; label: string; default: string;
  options: readonly { id: string; label: string; morphs: Readonly<Record<string, number>> }[];
};
/** The face morphs of the loaded Ranger entry: the nodes carrying them and the features. */
type FaceLook = { nodes: readonly string[]; features: readonly FaceFeature[] };
const dressKey = (dress: Dress) => JSON.stringify(dress);
/**
 * Figures kept for units that left the drawn ones, the longest gone dropped first. Walking about Greyhaven, twelve serve
 * nearly every return and, in a crowd of 48 players, three in four; each holds about 2 MiB of geometry.
 */
const KEPT_FIGURES = 12;
/** The rest (idle) clip a model is measured in, from the shared presenter's clip table. */
export type RestClip = (kind: QuaterniusKind) => string;

/** A model that finished loading: its kind, clip lengths and `humanoid-clips` descriptor JSON (Ranger only, #500). */
export type LoadedModel = [QuaterniusKind, [string, number][], string | null];

/**
 * Animated imported units as real three.js skinned meshes drawn through the renderer's
 * imported-roots path, all loaded with plain three.js (asset-tooling Atlas 7.1.1, #244): `GLTFLoader`
 * for the Ranger humanoid bundle's glTF entries (Atlas 6.3.7) and the wildlife release's beasts
 * (#889), `SkeletonUtils.clone` per unit, `AnimationMixer` for clips and ordinary parenting
 * under the bundle's `humanoid-sockets` joints for carried equipment. Each model
 * loads on first use and is instantiated per unit once ready. Clip choice and clock come from the shared presenter (#184).
 * Presentation only.
 */
/**
 * A beast's or monster's scene at `variant` (`imported::Kind::entry_key`, `Kind::bundle`): the `greyhaven-wildlife`
 * release's beasts (#889) and the `greyhaven-monsters` kit's monsters with their levels of detail (#1704), which
 * `scripts/fetch-bundles.sh` places in `web/public/`.
 */
const animalUrl = (kind: Exclude<QuaterniusKind, "Ranger">, variant = "default") => {
  const { wildlifeBundle, wildEntries, entryBundles } = presentationAssets();
  const bundle = entryBundles.get(kind) ?? wildlifeBundle;
  return new URL(`${bundleUrl(bundle)}scenes/${wildEntries.get(kind)}/${variant}.gltf`, window.location.href).href;
};
/**
 * The Ranger figures (`imported::Figure`, `male` and `female`): male and female local player bodies, plus each
 * resident's declared base (#493, #635). Only the male catalog currently has class outfits. The generic bodies in
 * underwear on the one humanoid rig (`bodyMale`, `bodyFemale`; #1332, `imported::Figure::body`): the same joints,
 * clips and sockets as the Ranger figures, dressed from the garment library ({@link Wardrobe}).
 * `scripts/fetch-bundles.sh` places each bundle in `web/public/characters/<character>/`. Read once per page.
 */
const figureKeys = (): FigureKeys => presentationAssets().figures;
/** The two Ranger figures. */
const rangerFigureKeys = (): readonly string[] => [figureKeys().male, figureKeys().female];
/** Whether the male hair kit and headwear fit the head of `character`. */
const fitsMaleHead = (character: string): boolean => character === figureKeys().male || character === figureKeys().bodyMale;
// The figures' equipment release (asset-tooling #517), fetched beside them (#866), is read through the one loader of
// its items, equipment-models.ts, which the fresh fighters' drawer shares (#1910).
export { takeItemsMeasured } from "./equipment-models";

/** One drawn model of an asset, posed by weighted, masked clip layers (Atlas 6.6.45). */
type Posable = {
  model: THREE.Object3D; pose(layers: readonly ClipLayer[]): void; dispose(): void;
  /** The last pose played a stand-in for a clip still loading (#898): the same layers pose again once it has. */
  standIn: boolean;
  /** A varied resident's height factor on the collision-height scale (asset-tooling #380). */
  scale?: number;
  /** The rest bounds of a look on another figure than the asset's (#493); the asset's otherwise. */
  bounds?: Pick<Asset, "floor" | "height" | "centre">;
  /** A dressed figure's body chain (#1735): its meshes with levels switch together by it. */
  lodChain?: FigureChain | null;
};

type Asset = {
  /** Clip durations in seconds by name. */
  clips: Map<string, number>;
  /** Clip roles and strike contact times by name, from the bundle's `humanoid-clips` (Ranger only). */
  motions?: ReadonlyMap<string, ClipMotion>;
  /** The bundle's `humanoid-clips` descriptor JSON (Ranger only), for the shared presenter (#500). */
  descriptor?: string;
  instantiate(dress: Dress): Posable;
  /**
   * Loads what every resident and humanoid enemy wears from the garment library (#1646), Ranger only: both bodies, their
   * outfits, whatever their variations may draw and what they carry. False when some of it cannot be had.
   */
  loadResidentLooks?: () => Promise<boolean>;
  /** Loads the residents' presets on the Ranger figures (#418), Ranger only, for a page without their library looks. */
  loadResidents?: () => Promise<void>;
  /**
   * Whether a class starter outfit preset (#379) can be drawn, Ranger only; the first ask starts
   * loading it, and a failed preset stays false (the unit keeps the bundle's default look).
   */
  outfitReady?: (preset: string) => boolean;
  /**
   * Whether a varied resident's own look (`preset` varied by `seed`, asset-tooling #380) can be
   * drawn, Ranger only; the first ask starts building it, and until then (or after it failed) the
   * resident wears the plain preset.
   */
  variedReady?: (preset: string, seed: number, figure: string) => boolean;
  /** The face features the drawn entry supports (#411); null when it carries no face morphs. */
  face?: FaceLook | null;
  playerReady?: (figure: string) => boolean;
  playerOptions?: (figure: string) => PlayerAppearanceOptions | undefined;
  knightReady?: () => boolean;
  /** Whether a player can be dressed from the garment library (#1332); the first ask starts loading it. */
  garmentsReady?: (sex: "male" | "female", classId: string, drops: readonly number[], hat: Headwear | null) => boolean;
  /** Whether the generic body dressing a player look has loaded or cannot (#1459); the first ask starts it. */
  dressSettled?: (sex: "male" | "female", classId: string, loadout: Loadout, hat: Headwear | null, hair: Hair | null) => boolean;
  /** The entries (`<key>.<variant>`) a player look loads: its body, garments, worn items and hair (#1810's load plan). */
  lookEntries?: (sex: "male" | "female", classId: string, loadout: Loadout, hat: Headwear | null, hair: Hair | null) => string[];
  playerFailed?:(figure: string) => boolean;
  playerFace?: (figure: string) => FaceLook | null | undefined;
  physiqueSupport?: (figure: string) => readonly string[];
  /**
   * Whether `figure` and the worn `keys` have loaded (#979), Ranger only; the first ask starts
   * loading them. A look draws once they have, keeping any previous look until then.
   */
  itemsReady?: (figure: string, keys: readonly string[]) => boolean;
  /**
   * Ranger only: settles with the male's `humanoid-clips` descriptor once he and everything the
   * world's Rangers may wear have loaded (#979), for background streaming.
   */
  worldReady?: Promise<string>;
  /** Rest (idle at 0) bounds: lowest point, height and horizontal centre, model space. */
  floor: number;
  height: number;
  centre: [number, number];
};

/** A model loaded by other means than the bundles: its clip lengths, its instances and its rest bounds. */
export type LoadedAsset = Pick<Asset, "clips" | "floor" | "height" | "centre"> & { instantiate(dress: unknown): Posable };

/**
 * Dresses a stand-in figure `model` with an empty holder per item on its `humanoid-sockets` `descriptor`'s sockets,
 * shown as worn or hidden until a placement shows it, as a bundle figure's items are held (#1089). An item with a `size`
 * holds a box that big (metres), centred half its length along +Y from its grip, so its bounds can be measured (#1839).
 */
export function carryStandIns(model: THREE.Object3D, descriptor: unknown,
  items: readonly { key: string; socket: string; shown: boolean; size?: readonly [number, number, number] }[]): void {
  const sockets = socketsOf(descriptor);
  const held = heldOf(model, sockets);
  for (const { key, socket, shown, size } of items) {
    const place = sockets.get(socket);
    if (!place) { throw new Error(`The stand-in has no socket ${socket}.`); }
    const item = new THREE.Group();
    if (size) {
      const box = new THREE.Mesh(new THREE.BoxGeometry(...size));
      box.position.set(0, size[1] / 2, 0);
      item.add(box);
    }
    carryItem(model, held, key, place, item, new THREE.Matrix4(), shown);
  }
}

// These static masks affect only fingers. No imported attack or locomotion track moves a combat joint.
const CLOSED_HANDS: readonly ClipLayer[] = [
  { clip: "Grip_Weapon_R", mask: "fingers_r", weight: 1, time: 0 },
  { clip: "Grip_Weapon_L", mask: "fingers_l", weight: 1, time: 0 },
];

type Instance = {
  fight: FightRig | null;
  kind: QuaterniusKind;
  dress: string;
  root: THREE.Group;
  posable: Posable;
  clip: string;
  time: number;
  /** The layers posed this frame. */
  layers: readonly ClipLayer[];
  /** The unit's own LitMaterials (#600) and their untinted linear base colours. */
  materials: { material: LitMaterial; base: THREE.Color }[];
  /** The colour factor applied to `materials`; undefined until the first pose. */
  tint: readonly [number, number, number] | null | undefined;
  head: THREE.Object3D | null;
  /** The model's bundle-declared sway chains (Atlas 6.6.39), or null with none. */
  chains: ChainSway | null;
  entity: EntityRef;
  /** The unit's own merged meshes and joint palette (#615), freed when it is dropped. */
  merged: MergedUnit;
  /** Its held items, and the joints the frame names (a spell's channel hand), each looked up once (#1089). */
  held: HeldItems | null;
  joints: Map<string, THREE.Object3D | null>;
  /** Its book arm (#1718 slice 2b), resolved when it is created. */
  book: BookArm | null;
  /** Its off-hand arm on a two-handed item (#1718), resolved when it is created. */
  grip: OffhandArm | null;
  /** A dressed figure's levels of detail (#1735); null for any other. */
  lods: FigureLevels | null;
  /** Its upper-body root, resolved when it is created (#1089). */
  spine: THREE.Object3D | null;
  /** The request it was last posed by: a frame asking the same pose poses nothing (#1089). */
  posed: ImportedRequest | null;
};

/** Whether two optional number lists hold the same values. */
function sameValues(a: readonly number[] | null, b: readonly number[] | null): boolean {
  if (a === b) { return true; }
  if (a === null || b === null || a.length !== b.length) { return false; }
  for (let index = 0; index < a.length; index += 1) {
    if (a[index] !== b[index]) { return false; }
  }
  return true;
}

/**
 * Whether `now` asks the pose `was` posed (#1089): the same clip layers, strike aim, loose gear swing, chain drive,
 * bow draw and held items' placements. The root's transform and tint are not part of it.
 */
function samePose(was: ImportedRequest, now: ImportedRequest): boolean {
  if (was.bowDraw !== now.bowDraw || (was.aim ?? 0) !== (now.aim ?? 0) || !sameValues(was.swing, now.swing) || !sameValues(was.chains, now.chains)
    || was.layers.length !== now.layers.length || was.placements.length !== now.placements.length) { return false; }
  for (let index = 0; index < now.layers.length; index += 1) {
    const a = was.layers[index]!;
    const b = now.layers[index]!;
    if (a.clip !== b.clip || a.mask !== b.mask || a.time !== b.time || a.weight !== b.weight) { return false; }
  }
  for (let index = 0; index < now.placements.length; index += 1) {
    const a = was.placements[index]!;
    const b = now.placements[index]!;
    if (a.item !== b.item || a.socket !== b.socket || a.mode !== b.mode || a.place !== b.place) { return false; }
  }
  return true;
}

/** Whether colour factor `tint` is the one applied, `applied` (undefined before any): compared by value. */
function sameTint(applied: readonly number[] | null | undefined, tint: readonly number[] | null): boolean {
  if (applied === undefined) { return false; }
  if (applied === null || tint === null) { return applied === tint; }
  return applied[0] === tint[0] && applied[1] === tint[1] && applied[2] === tint[2];
}

const point = new THREE.Vector3();
const channelPoint = new THREE.Vector3();

/** Rest bounds of a model posed at the start of its idle clip. */
function measure(posable: Posable, idle: string): Pick<Asset, "floor" | "height" | "centre"> {
  posable.pose([{ clip: idle, time: 0, weight: 1, mask: "all" }]);
  const probe = posable.model;
  probe.updateMatrixWorld(true);
  const box = new THREE.Box3();
  probe.traverse((object) => {
    if (!(object instanceof THREE.Mesh)) { return; }
    const position = object.geometry.getAttribute("position");
    for (let i = 0; i < position.count; i++) {
      object.getVertexPosition(i, point);
      box.expandByPoint(point.applyMatrix4(object.matrixWorld));
    }
  });
  if (box.isEmpty()) {
    return { floor: 0, height: 1, centre: [0, 0] };
  }
  return { floor: box.min.y, height: box.max.y - box.min.y, centre: [(box.min.x + box.max.x) / 2, (box.min.z + box.max.z) / 2] };
}

const BEND_AXIS = new THREE.Vector3(1, 0, 0);
const bendModel = new THREE.Matrix4();
const bendParent = new THREE.Quaternion();
const bendParentInverse = new THREE.Quaternion();
const bendTurn = new THREE.Quaternion();
const bendScale = new THREE.Vector3();
const bendPosition = new THREE.Vector3();

/**
 * Bends the posed upper body `aim` radians up (#1315), about its root joint (`spine`, the shared presenter's
 * `UPPER_BODY_ROOT`) and the model's own +X axis (its facing is +Z), as `mmorpg_core::trace` pitches a strike's
 * slash: a strike aims high or low at what it meets.
 */
function bendUpperBody(model: THREE.Object3D, spine: THREE.Object3D | null, aim: number): void {
  const parent = spine?.parent;
  if (aim === 0 || !spine || !parent) { return; }
  model.updateMatrixWorld(true);
  // The spine's parent frame in the model's: the bend about model +X, taken into that frame.
  bendModel.copy(model.matrixWorld).invert().multiply(parent.matrixWorld).decompose(bendPosition, bendParent, bendScale);
  bendTurn.setFromAxisAngle(BEND_AXIS, -aim);
  spine.quaternion.premultiply(bendParentInverse.copy(bendParent).invert().multiply(bendTurn).multiply(bendParent));
}

/** The node names of `model`'s upper body, empty for a model without one. */
function upperBody(model: THREE.Object3D): Set<string> {
  const names = new Set<string>();
  model.getObjectByName(equipmentOf().upperBodyRoot)?.traverse((object) => { names.add(object.name); });
  return names;
}

/** The hand whose finger or thumb `joint` is (`imported::Hand::of_finger`), or null. */
function fingerHand(joint: string): "l" | "r" | null {
  if (!/^(thumb|index|middle|ring|pinky)_/.test(joint)) { return null; }
  return joint.endsWith("_l") ? "l" : joint.endsWith("_r") ? "r" : null;
}

/**
 * Whether a layer with `mask` drives `node` (`imported::Mask::drives`): a `fingers_*` grip layer only
 * its hand's fingers, and no other layer the fingers of a hand a grip owns (`gripped`, asset-tooling #285).
 */
function drives(mask: LayerMask, node: string, upper: ReadonlySet<string>, gripped: string): boolean {
  const hand = fingerHand(node);
  if (mask === "fingers_l" || mask === "fingers_r") { return hand !== null && mask.endsWith(hand); }
  if (hand !== null && gripped.includes(hand)) { return false; }
  return mask === "all" || upper.has(node) === (mask === "upper");
}

/** Per source clip, its masked copies by mask and slot, so each layer drives its own action. */
const variants = new WeakMap<THREE.AnimationClip, Map<string, THREE.AnimationClip>>();

/** The cloth chain tracks `withSecondaryPoses` added, and the joints they turn. */
const secondaryTracks = new WeakSet<THREE.KeyframeTrack>();
const secondaryJoints = new Set<string>();

/**
 * Adds each clip's `secondaryPose` (#500, asset-tooling #416) to it as quaternion tracks of the cloth
 * chain joints (`skirt_*_01`, `cape_01`), so the mixer plays and blends them like the clip's own
 * channels on every outfit that has the chains; {@link ChainSway} swings the chain about that pose (#498).
 */
function withSecondaryPoses(sources: ReadonlyMap<string, THREE.AnimationClip>, descriptor: unknown): void {
  type Entry = { name?: unknown; secondaryPose?: { sampleRate?: unknown; joints?: unknown } };
  const clips = (descriptor as { clips?: unknown } | null)?.clips;
  for (const clip of Array.isArray(clips) ? clips as Entry[] : []) {
    const source = typeof clip.name === "string" ? sources.get(clip.name) : undefined;
    const { sampleRate, joints } = clip.secondaryPose ?? {};
    if (!source || typeof sampleRate !== "number" || sampleRate <= 0 || typeof joints !== "object" || joints === null) { continue; }
    for (const [joint, rotations] of Object.entries(joints as Record<string, unknown>)) {
      if (!Array.isArray(rotations) || rotations.length === 0) { continue; }
      const name = THREE.PropertyBinding.sanitizeNodeName(joint);
      const times = rotations.map((_, frame) => frame / sampleRate);
      const track = new THREE.QuaternionKeyframeTrack(`${name}.quaternion`, times, (rotations as number[][]).flat());
      secondaryTracks.add(track);
      secondaryJoints.add(name);
      source.tracks.push(track);
    }
  }
}

/**
 * `clip` keeping only the tracks `mask` drives, and of the cloth chain tracks only those of the
 * `cloth` joints the model has. A clip in the same mask twice (a restarted strike crossfading from
 * its previous swing) takes a copy per `slot`, since a mixer plays one action per clip.
 */
function variant(clip: THREE.AnimationClip, mask: LayerMask, slot: number, upper: ReadonlySet<string>,
  cloth: ReadonlySet<string>, gripped: string): THREE.AnimationClip {
  const chained = clip.tracks.some((track) => secondaryTracks.has(track));
  if (mask === "all" && slot === 0 && !chained && gripped === "") { return clip; }
  let byKey = variants.get(clip);
  if (!byKey) { variants.set(clip, byKey = new Map()); }
  const key = `${mask}:${slot}:${upper.size}:${[...cloth].join(",")}:${gripped}`;
  let masked = byKey.get(key);
  if (!masked) {
    const tracks = clip.tracks.filter((track) => {
      const node = THREE.PropertyBinding.parseTrackName(track.name).nodeName ?? "";
      return drives(mask, node, upper, gripped) && (!secondaryTracks.has(track) || cloth.has(node));
    });
    masked = new THREE.AnimationClip(`${clip.name}|${key}`, clip.duration, tracks);
    byKey.set(key, masked);
  }
  return masked;
}

/**
 * `model` posed by the shared presenter's clip layers through its own `AnimationMixer`: one action
 * per layer, its tracks masked to the layer's region and weighted, so a joint averages the layers
 * driving it and rests for the remainder, like the native client's CPU skinning.
 */
/**
 * Clips by name: a plain map, or a Ranger figure's families that load on first use (#898), which say whether a clip
 * has loaded or another stands in for it.
 */
type ClipSource = { get(name: string): THREE.AnimationClip | undefined; loaded?(name: string): boolean };

export function mixerPosable(model: THREE.Object3D, sources: ClipSource, dispose?: () => void): Posable {
  const mixer = new THREE.AnimationMixer(model);
  const upper = upperBody(model);
  const cloth = new Set([...secondaryJoints].filter((joint) => model.getObjectByName(joint)).sort());
  const playing = new Map<string, THREE.AnimationAction>();
  const posable: Posable = {
    model,
    standIn: false,
    pose(layers) {
      const used = new Set<string>();
      posable.standIn = false;
      // The hands whose fingers a grip layer owns (`imported::gripped`).
      const gripped = ["l", "r"].filter((hand) => layers.some((layer) => layer.mask === `fingers_${hand}`)).join("");
      for (const layer of layers) {
        const source = sources.get(layer.clip);
        if (!source) { continue; }
        if (sources.loaded && !sources.loaded(layer.clip)) { posable.standIn = true; }
        let slot = 0;
        // Keyed by the clip actually played: a stand-in gives way to its clip once that family loads.
        while (used.has(`${source.name}|${layer.mask}|${gripped}|${slot}`)) { slot += 1; }
        const key = `${source.name}|${layer.mask}|${gripped}|${slot}`;
        used.add(key);
        let action = playing.get(key);
        if (!action) {
          action = mixer.clipAction(variant(source, layer.mask, slot, upper, cloth, gripped)).play();
          playing.set(key, action);
        }
        action.setEffectiveWeight(layer.weight);
        // Hold a one-shot clip on its last frame rather than letting the loop wrap it to 0.
        action.time = Math.min(layer.time, Math.max(0, source.duration - 1e-4));
      }
      for (const [key, action] of playing) {
        if (!used.has(key)) {
          action.stop();
          playing.delete(key);
        }
      }
      mixer.update(0);
    },
    dispose: () => {
      mixer.stopAllAction();
      mixer.uncacheRoot(model);
      dispose?.();
    },
  };
  return posable;
}

async function loadAnimal(loader: GLTFLoader, kind: Exclude<QuaterniusKind, "Ranger">, rest: string, variant = "default"): Promise<Asset> {
  const gltf = await loader.loadAsync(animalUrl(kind, variant));
  if (kind === "Wolf" && variant === "default") wolfCoat(gltf.scene);
  const sources = new Map<string, THREE.AnimationClip>();
  for (const clip of gltf.animations) {
    // Blender prefixes clips with their armature ("AnimalArmature|Walk").
    sources.set(clip.name.split("|").pop() ?? clip.name, clip);
  }
  const instantiate = (): Posable => mixerPosable(cloneSkinned(gltf.scene), sources);
  const clips = new Map([...sources].map(([name, clip]) => [name, clip.duration]));
  // A monster stands on its origin, fitted by its body (#1704): its club or sword reaches past its bounds.
  const fit = presentationAssets().fitHeightsCm.get(kind);
  if (fit !== undefined) { return { clips, instantiate, floor: 0, height: fit / 100, centre: [0, 0] }; }
  const probe = instantiate();
  return { clips, instantiate, ...measure(probe, rest) };
}

/** A humanoid-sockets descriptor socket as a matrix in its joint's frame. */
type Socket = { id: string; joint: string; matrix: THREE.Matrix4 };

// Scratch the arm fits share, reused every pose (#1257).
const swordInverse = new THREE.Matrix4();
const swordJoint = new THREE.Matrix4();
const swordPosition = new THREE.Vector3();
const swordRotation = new THREE.Quaternion();
const swordScale = new THREE.Vector3();

/**
 * A figure's off-hand arm on a two-handed item (#1718): the left arm's parent, upper arm, forearm and hand, the main
 * hand, the pelvis, chest and neck, the item's socket on the main hand and the off hand's socket, and where the off hand
 * holds the item (its `grip.offhand` point at its scale), resolved once per unit.
 */
type OffhandArm = {
  joints: readonly THREE.Object3D[];
  main: THREE.Matrix4;
  socket: THREE.Matrix4;
  point: Float64Array;
};

/** `model`'s off-hand arm for the two-handed item it holds, or null for a figure holding none. */
function offhandArmOf(model: THREE.Object3D, held: HeldItems | null): OffhandArm | null {
  if (!held) { return null; }
  for (const item of held.items) {
    const left = item.offhand ? offhandSocket(item.socket) : null;
    const main = held.sockets.get(item.socket);
    const socket = left === null ? undefined : held.sockets.get(left);
    if (!item.offhand || !main || !socket) { continue; }
    const names = ["upperarm_l", "lowerarm_l", "hand_l", "hand_r", "pelvis", "spine_03", "neck_01"];
    const found = names.map((name) => model.getObjectByName(name));
    const parent = found[0]?.parent;
    if (!parent || found.some((joint) => !joint)) { return null; }
    return {
      joints: [parent, ...found as THREE.Object3D[]], main: main.matrix, socket: socket.matrix,
      point: Float64Array.from(item.offhand),
    };
  }
  return null;
}

const gripFrames = new Float64Array(42);
const gripTrunk = new Float64Array(9);
const gripHeld = new THREE.Matrix4();

/** Writes `matrix`'s translation and rotation as frame `index` of {@link gripFrames}. */
function gripFrame(matrix: THREE.Matrix4, index: number): void {
  matrix.decompose(swordPosition, swordRotation, swordScale);
  swordPosition.toArray(gripFrames, index * 7);
  swordRotation.toArray(gripFrames, index * 7 + 3);
}

/**
 * How firmly the off hand holds this frame (`grip::offhand_weight`): while both hands' `Grip_Staff_*` finger layers
 * grip the shaft, by the lesser of their weights, letting go while the great weapon is drawn or sheathed.
 */
function offhandWeight(layers: readonly ClipLayer[]): number {
  let left = 0;
  let right = 0;
  let moving = 0;
  for (const layer of layers) {
    if (layer.clip === "Grip_Staff_L" && layer.mask === "fingers_l") { left += layer.weight; }
    if (layer.clip === "Grip_Staff_R" && layer.mask === "fingers_r") { right += layer.weight; }
    if (layer.clip === "TwoHand_Draw" || layer.clip === "TwoHand_Sheathe") { moving += layer.weight; }
  }
  return Math.min(1, Math.max(0, Math.min(left, right) * Math.max(0, 1 - moving)));
}

/** The shared two-handed grip fit (#1718) after authored clip mixing: the left arm on the haft. */
function poseOffhand(model: THREE.Object3D, arm: OffhandArm | null, layers: readonly ClipLayer[]): void {
  if (!arm) { return; }
  const weight = offhandWeight(layers);
  if (weight <= 0) { return; }
  model.updateWorldMatrix(true, true);
  swordInverse.copy(model.matrixWorld).invert();
  const [parent, upper, lower, hand, main, pelvis, chest, neck] = arm.joints as [THREE.Object3D, THREE.Object3D,
    THREE.Object3D, THREE.Object3D, THREE.Object3D, THREE.Object3D, THREE.Object3D, THREE.Object3D];
  [parent, upper, lower, hand].forEach((joint, index) => {
    gripFrame(swordJoint.multiplyMatrices(swordInverse, joint.matrixWorld), index);
  });
  gripFrame(gripHeld.multiplyMatrices(swordInverse, main.matrixWorld).multiply(arm.main), 4);
  gripFrame(arm.socket, 5);
  [pelvis, chest, neck].forEach((joint, index) => {
    swordJoint.multiplyMatrices(swordInverse, joint.matrixWorld);
    swordPosition.setFromMatrixPosition(swordJoint).toArray(gripTrunk, index * 3);
  });
  const rotations = offhandArmPose(gripFrames, arm.point, gripTrunk, weight);
  if (rotations.length !== 12) { return; }
  [upper, lower, hand].forEach((joint, index) => {
    joint.quaternion.fromArray(rotations, index * 4);
    joint.updateMatrix();
  });
  model.updateWorldMatrix(true, true);
}

/**
 * A figure's body surface at rest (#1718 slice 2b, `units::surface`): its body joints' positions, its clothes' reach and
 * each body joint's rest matrix in the model's frame, measured once when the unit is created.
 */
type Surface = { joints: Float64Array; shell: Float64Array; rest: Map<string, Float64Array>; contact: Float64Array; diagonal: Float64Array };
const surfaces = new WeakMap<THREE.Object3D, Surface | null>();
const restInverse = new THREE.Matrix4();
const restMatrix = new THREE.Matrix4();
const restPoint = new THREE.Vector3();

/** The vertices of `root`'s meshes in `root`'s frame, at most about `most`, sampled evenly. */
function pointsIn(root: THREE.Object3D, most: number, keep: (mesh: THREE.Mesh, vertex: number) => boolean = () => true): Float64Array {
  root.updateWorldMatrix(true, true);
  restInverse.copy(root.matrixWorld).invert();
  let total = 0;
  root.traverse((object) => {
    if (object instanceof THREE.Mesh) { total += object.geometry.getAttribute("position")?.count ?? 0; }
  });
  const step = Math.max(1, Math.ceil(total / most));
  const points: number[] = [];
  root.traverse((object) => {
    if (!(object instanceof THREE.Mesh)) { return; }
    const position = object.geometry.getAttribute("position");
    if (!position) { return; }
    restMatrix.multiplyMatrices(restInverse, object.matrixWorld);
    for (let vertex = 0; vertex < position.count; vertex += step) {
      if (!keep(object, vertex)) { continue; }
      restPoint.fromBufferAttribute(position, vertex).applyMatrix4(restMatrix);
      points.push(restPoint.x, restPoint.y, restPoint.z);
    }
  });
  return Float64Array.from(points);
}

/** `model`'s body surface measured at rest, before it is first posed; null for a figure without the skeleton's joints. */
function surfaceAtRest(model: THREE.Object3D): Surface | null {
  const known = surfaces.get(model);
  if (known !== undefined) { return known; }
  model.updateWorldMatrix(true, true);
  restInverse.copy(model.matrixWorld).invert();
  const names = surfaceJoints();
  const joints = new Float64Array(names.body.length * 3);
  const rest = new Map<string, Float64Array>();
  for (const [index, name] of names.body.entries()) {
    const joint = model.getObjectByName(name);
    if (!joint) {
      surfaces.set(model, null);
      return null;
    }
    restMatrix.multiplyMatrices(restInverse, joint.matrixWorld);
    rest.set(name, Float64Array.from(restMatrix.elements));
    restPoint.setFromMatrixPosition(restMatrix).toArray(joints, index * 3);
  }
  // The clothes' reach: the vertices the trunk and thighs carry most of, in the bind pose (a skinned vertex is its own).
  const shellJoints = new Set(names.shell);
  const carried = (mesh: THREE.Mesh, vertex: number): boolean => {
    if (!(mesh instanceof THREE.SkinnedMesh)) { return false; }
    const index = mesh.geometry.getAttribute("skinIndex");
    const weight = mesh.geometry.getAttribute("skinWeight");
    if (!index || !weight) { return false; }
    let best = 0;
    let most = -1;
    for (let k = 0; k < 4; k += 1) {
      const w = weight.getComponent(vertex, k);
      if (w > most) { most = w; best = index.getComponent(vertex, k); }
    }
    return shellJoints.has(mesh.skeleton.bones[best]?.name ?? "");
  };
  const contact = pointsIn(model, 12_000, carried);
  // A long item stowed across the back lies from the right hip to the left shoulder.
  const diagonal = new Float64Array(6);
  for (const [index, name] of ["thigh_r", "upperarm_l"].entries()) {
    const joint = model.getObjectByName(name);
    if (joint) { restPoint.setFromMatrixPosition(restMatrix.multiplyMatrices(restInverse, joint.matrixWorld)).toArray(diagonal, index * 3); }
  }
  const surface = { joints, shell: garmentShell(joints, contact), rest, contact, diagonal };
  surfaces.set(model, surface);
  return surface;
}

const seatScratch = new Float64Array(16);
const NO_DIAGONAL = new Float64Array(0);

/**
 * `place` of an item on a body-surface socket (`onBodySurface`) seated on the body's surface at rest (#1718 slice 2b,
 * `surface::seat_shift`), for the item whose vertices are `points` in the place's frame; the place itself off the body.
 */
function seated(surface: Surface | null, place: Place, points: Float64Array, across = false): Place {
  const joint = surface?.rest.get(place.joint.name);
  if (!surface || !joint || points.length === 0) { return place; }
  seatScratch.set(place.matrix.elements);
  const matrix = new THREE.Matrix4().fromArray(seatPlace(seatScratch, joint, points, surface.joints, surface.shell, surface.contact,
    across ? surface.diagonal : NO_DIAGONAL));
  return { joint: place.joint, matrix };
}

/** A held item's vertices in its holder's frame for seating (#1718 slice 2b), sampled once. */
const itemPoints = new WeakMap<HeldItem, Float64Array>();
function pointsOfItem(item: HeldItem, most: number): Float64Array {
  let points = itemPoints.get(item);
  if (!points) { itemPoints.set(item, points = pointsIn(item.holder, most)); }
  return points;
}

/** Seats `held`'s items worn on body-surface sockets (the quiver, the bow on the back) when the unit is created. */
function seatWorn(model: THREE.Object3D, held: HeldItems | null): void {
  if (!held) { return; }
  const surface = surfaceAtRest(model);
  for (const item of held.items) {
    if (!onBodySurface(item.socket)) { continue; }
    item.home = seated(surface, item.home, pointsOfItem(item, 256));
    item.holder.matrix.copy(item.home.matrix);
  }
}

/**
 * A figure's book on its relaxed left hand (#1718 slice 2b): the left arm's parent, upper arm, forearm and hand, its
 * body joints, the book's holder and its vertices in the holder's frame, resolved once per unit.
 */
type BookArm = { joints: readonly THREE.Object3D[]; body: readonly THREE.Object3D[]; holder: THREE.Object3D; points: Float64Array; world: Float64Array };

/** `model`'s book arm, or null for a figure holding no book on its left hand. */
function bookArmOf(model: THREE.Object3D, held: HeldItems | null): BookArm | null {
  const book = held?.items.find((item) => item.socket === "hand_l.shield" && item.item.startsWith("equipment.book."));
  if (!book) { return null; }
  const found = ["upperarm_l", "lowerarm_l", "hand_l"].map((name) => model.getObjectByName(name));
  const body = surfaceJoints().body.map((name) => model.getObjectByName(name));
  const parent = found[0]?.parent;
  if (!parent || found.some((joint) => !joint) || body.some((joint) => !joint)) { return null; }
  const points = pointsIn(book.holder, 48);
  return {
    joints: [parent, ...found as THREE.Object3D[]], body: body as THREE.Object3D[], holder: book.holder, points,
    world: new Float64Array(points.length),
  };
}

const bookFrames = new Float64Array(28);
const bookBody = new Float64Array(21);
const bookHolder = new THREE.Matrix4();

/** How firmly the book rests on the left hand (`surface::book_weight`): its `Grip_Book_L` finger layer. */
function bookWeight(layers: readonly ClipLayer[]): number {
  let weight = 0;
  for (const layer of layers) {
    if (layer.clip === "Grip_Book_L" && layer.mask === "fingers_l") { weight += layer.weight; }
  }
  return Math.min(1, Math.max(0, weight));
}

/** The shared clearing (#1718 slice 2b) after authored clip mixing: the book on the relaxed hand out of the body. */
function poseBook(model: THREE.Object3D, arm: BookArm | null, layers: readonly ClipLayer[]): void {
  const surface = arm ? surfaces.get(model) : null;
  if (!arm || !surface) { return; }
  const weight = bookWeight(layers);
  if (weight <= 0) { return; }
  model.updateWorldMatrix(true, true);
  swordInverse.copy(model.matrixWorld).invert();
  const [parent, upper, lower, hand] = arm.joints as [THREE.Object3D, THREE.Object3D, THREE.Object3D, THREE.Object3D];
  [parent, upper, lower, hand].forEach((joint, index) => {
    swordJoint.multiplyMatrices(swordInverse, joint.matrixWorld);
    swordJoint.decompose(swordPosition, swordRotation, swordScale);
    swordPosition.toArray(bookFrames, index * 7);
    swordRotation.toArray(bookFrames, index * 7 + 3);
  });
  arm.body.forEach((joint, index) => {
    swordJoint.multiplyMatrices(swordInverse, joint.matrixWorld);
    swordPosition.setFromMatrixPosition(swordJoint).toArray(bookBody, index * 3);
  });
  bookHolder.multiplyMatrices(swordInverse, arm.holder.matrixWorld);
  for (let index = 0; index < arm.points.length; index += 3) {
    restPoint.fromArray(arm.points, index).applyMatrix4(bookHolder).toArray(arm.world, index);
  }
  const rotations = clearArmPose(bookFrames, arm.world, bookBody, surface.shell, weight);
  if (rotations.length !== 12) { return; }
  [upper, lower, hand].forEach((joint, index) => {
    joint.quaternion.fromArray(rotations, index * 4);
    joint.updateMatrix();
  });
  model.updateWorldMatrix(true, true);
}

function socketsOf(descriptor: unknown): Map<string, Socket> {
  const sockets = new Map<string, Socket>();
  const list = (descriptor as { sockets?: unknown[] } | null)?.sockets;
  if (!Array.isArray(list)) {
    throw new Error("The Ranger bundle's humanoid-sockets descriptor has no sockets.");
  }
  for (const entry of list as { id: string; joint: string; translation: number[]; rotation: number[] }[]) {
    const [x = 0, y = 0, z = 0] = entry.translation;
    const [qx = 0, qy = 0, qz = 0, qw = 1] = entry.rotation;
    const matrix = new THREE.Matrix4().compose(new THREE.Vector3(x, y, z), new THREE.Quaternion(qx, qy, qz, qw), new THREE.Vector3(1, 1, 1));
    sockets.set(entry.id, { id: entry.id, joint: entry.joint, matrix });
  }
  return sockets;
}

/**
 * A clip's `humanoid-clips` motion data: its semantic role and the contact time of a strike. A bow clip's draw reaches
 * each unit through the unit frame (#1089).
 */
export type ClipMotion = { role: string | null; contactSeconds: number | null };

/** Reads the `humanoid-clips-v1` attachment by clip name. */
export function clipMotionsOf(descriptor: unknown): Map<string, ClipMotion> {
  const value = descriptor as { schema?: unknown; clips?: unknown } | null;
  if (value?.schema !== "humanoid-clips-v1" || !Array.isArray(value.clips)) {
    throw new Error("The Ranger bundle's humanoid-clips attachment is not humanoid-clips-v1.");
  }
  type Entry = { name: string; role?: string; contact?: { seconds?: number } };
  return new Map((value.clips as Entry[]).map((clip) =>
    [clip.name, { role: clip.role ?? null, contactSeconds: typeof clip.contact?.seconds === "number" ? clip.contact.seconds : null }]));
}

/** A bundle item on a figure socket. */
type SocketItem = { key: string; socket: string };

/** `items` held at `scale` about their grips (1: as authored). */
function heldAt(items: readonly SocketItem[], scale: number): readonly (SocketItem & { scale?: number })[] {
  return scale === 1 ? items : items.map((item) => ({ ...item, scale }));
}

let loadoutTable: Readonly<Record<string, readonly SocketItem[]>> | null = null;

/**
 * Which bundle items go to which sockets, per shared loadout name: `Loadout::attachments` (#1012),
 * the native client's table too, read from the module once; needs the module loaded.
 */
function loadoutTableOf(): Readonly<Record<string, readonly SocketItem[]>> {
  loadoutTable ??= loadoutAttachments();
  return loadoutTable;
}

const carriedPlacementsByChoice = new Map<string, readonly HeldPlacement[]>();
const NOTHING_PLACED: readonly HeldPlacement[] = [];

/**
 * Where `loadout`'s items ride with the weapon drawn, sheathed or unknown (null) and the bow in hand or not
 * (`imported::placements`, #1089), for a figure the shared presenter does not pose: the picker's. Read from the module
 * once per choice, so a frame asking the same choice asks the same pose.
 */
export function carriedItems(loadout: CarriedLoadout | null, weaponDrawn: boolean | null, bowInHand = false): readonly HeldPlacement[] {
  if (!loadout) { return NOTHING_PLACED; }
  const choice = `${loadout}|${weaponDrawn}|${bowInHand}`;
  let placed = carriedPlacementsByChoice.get(choice);
  if (!placed) {
    placed = JSON.parse(carriedPlacements(loadout, weaponDrawn ?? undefined, bowInHand)) as HeldPlacement[];
    carriedPlacementsByChoice.set(choice, placed);
  }
  return placed;
}

let holdersOfThrowables: ReadonlySet<string> | null = null;

/** The items a dagger carrier holds on the throwables' socket (#611): beside one the right hand carries each throwable. */
function throwableHolders(): ReadonlySet<string> {
  const { socket, carriers } = equipmentOf().throwables;
  holdersOfThrowables ??= new Set(carriers.flatMap((carrier) => loadoutItems(carrier)).filter((at) => at.socket === socket).map((at) => at.key));
  return holdersOfThrowables;
}

let mainHandKeys: ReadonlySet<string> | null = null;

/** The items some loadout holds in the main hand on a socket a two-handed hold uses (#1718, `grip::offhand_socket`). */
function mainHandItems(): ReadonlySet<string> {
  mainHandKeys ??= new Set(Object.values(loadoutTableOf()).flat().filter((at) => offhandSocket(at.socket) !== null).map((at) => at.key));
  return mainHandKeys;
}

/** The socket items `loadout` wears ([`loadoutTableOf`]); nothing for no loadout. */
function loadoutItems(loadout: Loadout): readonly SocketItem[] {
  if (!loadout) { return []; }
  const items = loadoutTableOf()[loadout];
  if (!items) { throw new Error(`The shared presentation has no loadout ${loadout}.`); }
  return items;
}

/** `socket` × scale(`scale`) × `gripInverse`: an item held by its grip, scaled about the grip. */
function gripPlace(socket: THREE.Matrix4, scale: number, gripInverse: THREE.Matrix4): THREE.Matrix4 {
  const place = new THREE.Matrix4().copy(socket);
  if (scale !== 1) { place.multiply(new THREE.Matrix4().makeScale(scale, scale, scale)); }
  return place.multiply(gripInverse);
}

/**
 * An item placed by its `grip` frame, as 3d-lab's attach did: holder = socket × grip⁻¹. `scale` (about the grip)
 * undoes a player body's stature lift (#1370), so a held item keeps its world size on every body.
 */
function attachItem(model: THREE.Object3D, item: THREE.Object3D, gripInverse: THREE.Matrix4, socket: Socket, scale = 1): THREE.Group {
  const joint = model.getObjectByName(socket.joint);
  if (!joint) {
    throw new Error(`The Ranger has no joint ${socket.joint}.`);
  }
  const holder = new THREE.Group();
  holder.matrix.copy(gripPlace(socket.matrix, scale, gripInverse));
  holder.matrixAutoUpdate = false;
  holder.add(item);
  joint.add(holder);
  return holder;
}

/** Where a holder rides: under a joint, at a matrix in its frame. */
type Place = { joint: THREE.Object3D; matrix: THREE.Matrix4 };

/**
 * One item a figure was dressed with on a socket (#1089): the unit frame's placements (`imported::placements`) move it
 * to another socket or joint, show it or hide it; unplaced it rides as dressed.
 */
type HeldItem = {
  item: string;
  /** The socket it was dressed on: with `item`, what a placement names it by. */
  socket: string;
  holder: THREE.Group;
  /** Where it was dressed, and whether it shows there unplaced: a worn item does, one carried for showing (a throwable, a chore item) not. */
  home: Place;
  shown: boolean;
  /** Its grip frame's inverse, which places it on another socket. */
  gripInverse: THREE.Matrix4;
  /** Its scale about the grip on every socket: one over a player body's stature lift (#1370), else 1. */
  scale: number;
  /** The sockets it has moved to, each resolved on first use; null for one the figure lacks (it then rides as dressed). */
  places: Map<string, Place | null>;
  /** The crossbow's groove for its bolt (#607), in the crossbow's holder. */
  groove: Place | null;
  /** A bow's nock joint and its braced rest (#556), drawn along the shared draw axis. */
  nock: { joint: THREE.Object3D; rest: THREE.Vector3 } | null;
  /** Hangs loose and swings while it rides as dressed (`sway::hangs`, Atlas 6.6.39). */
  hangs: boolean;
  /** Its visibility toggles, so its meshes stay out of the unit's merge: carried for showing, or the bolt. */
  toggles: boolean;
  /** Whether the last placing named it. */
  placed: boolean;
  /** Where the off hand holds it in its grip frame (`grip.offhand`, #1718), at its scale; null for a one-handed item. */
  offhand: readonly [number, number, number] | null;
};

/** A dressed figure's sockets, its held items and its joints by name, each looked up once (#1089). */
type HeldItems = { sockets: ReadonlyMap<string, Socket>; items: HeldItem[]; joints: Map<string, THREE.Object3D | null> };
const heldItems = new WeakMap<THREE.Object3D, HeldItems>();

/** `model`'s held items, dressed on `sockets`; a figure starts with none. */
function heldOf(model: THREE.Object3D, sockets: ReadonlyMap<string, Socket>): HeldItems {
  let held = heldItems.get(model);
  if (!held) { heldItems.set(model, held = { sockets, items: [], joints: new Map() }); }
  return held;
}

/** `model`'s joint `name`, looked up on first ask only. */
function jointOf(model: THREE.Object3D, joints: Map<string, THREE.Object3D | null>, name: string): THREE.Object3D | null {
  let joint = joints.get(name);
  if (joint === undefined) { joints.set(name, joint = model.getObjectByName(name) ?? null); }
  return joint;
}

/** One item a figure shows this frame (#1839): its `humanoid-equipment` key, its holder's world matrix and its bounds in that frame. */
export type CarriedItem = { item: string; matrix: THREE.Matrix4; bounds: THREE.Box3 };
/** A posed figure's shown items, and where its root stands: its feet (metres) and yaw (radians). */
export type CarriedFigure = { feet: THREE.Vector3; yaw: number; items: readonly CarriedItem[] };

/**
 * Hangs `item` (cloned, with its grip's inverse) on `model`'s `socket` and keeps it among the figure's held items:
 * shown as worn, or hidden until a placement shows it (`shown` false).
 */
function carryItem(model: THREE.Object3D, held: HeldItems, key: string, socket: Socket, item: THREE.Object3D,
  gripInverse: THREE.Matrix4, shown: boolean, scale = 1): HeldItem {
  const holder = attachItem(model, item, gripInverse, socket, scale);
  holder.visible = shown;
  measureItem(key, holder);
  const tables = equipmentOf();
  const nock = item.getObjectByName(tables.bow.nockJoint) ?? null;
  const carried: HeldItem = {
    item: key, socket: socket.id, holder, home: { joint: holder.parent!, matrix: holder.matrix.clone() }, shown, gripInverse, scale,
    places: new Map(), groove: null, nock: nock && { joint: nock, rest: nock.position.clone() },
    hangs: tables.hangingSockets.includes(socket.id), toggles: !shown || key === tables.bolt.key, placed: false, offhand: null,
  };
  held.items.push(carried);
  return carried;
}

/** `held`'s item `key` dressed on `socket`, if it carries one. */
function heldItem(held: HeldItems, key: string, socket: string): HeldItem | null {
  for (const item of held.items) {
    if (item.item === key && item.socket === socket) { return item; }
  }
  return null;
}

/** Where `item` rides on `model`'s socket `id` by its grip, resolved on first use; null for a socket the figure lacks. */
function socketPlace(model: THREE.Object3D, held: HeldItems, item: HeldItem, id: string): Place | null {
  if (id === item.socket) { return item.home; }
  let place = item.places.get(id);
  if (place === undefined) {
    const socket = held.sockets.get(id);
    const joint = socket ? jointOf(model, held.joints, socket.joint) : null;
    place = socket && joint ? { joint, matrix: gripPlace(socket.matrix, item.scale, item.gripInverse) } : null;
    // A back, hip or belt place sits on the body's surface (#1718 slice 2b).
    // Stowed across the back (on the chest's joint), a long haft or blade lies diagonally.
    if (place && onBodySurface(id)) { place = seated(surfaces.get(model) ?? null, place, pointsOfItem(item, 256), place.joint.name === "spine_03"); }
    item.places.set(id, place);
  }
  return place;
}

/** Puts `holder` under `place`'s joint at its matrix; nothing changes for one already there. */
function ride(holder: THREE.Object3D, place: Place): void {
  if (holder.parent !== place.joint) { place.joint.add(holder); }
  if (!holder.matrix.equals(place.matrix)) { holder.matrix.copy(place.matrix); }
}

const drawAxis = new THREE.Vector3();

/**
 * Places `model`'s held items by the unit frame's `placements` (#1089): each named one where it says (a socket by its
 * grip, a joint keeping its world transform, the crossbow's groove, or hidden), every other one as dressed; and draws
 * a bow's nock `bowDraw` metres along the shared draw axis (#556). Call after posing and before {@link swingHanging}.
 */
function placeHeld(model: THREE.Object3D, held: HeldItems, placements: readonly HeldPlacement[], bowDraw: number): void {
  for (const item of held.items) { item.placed = false; }
  for (const placement of placements) {
    const item = heldItem(held, placement.item, placement.socket);
    if (!item) { continue; }
    item.placed = true;
    const { holder } = item;
    if (placement.mode === PLACE.hidden) {
      holder.visible = false;
      continue;
    }
    if (placement.mode === PLACE.joint) {
      const joint = placement.place === null ? null : jointOf(model, held.joints, placement.place);
      if (joint) {
        holder.visible = true;
        // Reparent keeping the world transform; `attach` brings the joints' world matrices up to date first.
        if (holder.parent !== joint) { joint.attach(holder); }
        continue;
      }
    }
    const place = placement.mode === PLACE.groove ? item.groove
      : placement.mode === PLACE.socket && placement.place !== null ? socketPlace(model, held, item, placement.place) : null;
    // A place the figure lacks keeps the item as dressed.
    holder.visible = place ? true : item.shown;
    ride(holder, place ?? item.home);
  }
  const [x, y, z] = equipmentOf().bow.drawAxis;
  drawAxis.set(x, y, z);
  for (const item of held.items) {
    if (!item.placed) {
      item.holder.visible = item.shown;
      if (item.shown) { ride(item.holder, item.home); }
    }
    item.nock?.joint.position.copy(item.nock.rest).addScaledVector(drawAxis, bowDraw);
  }
}

/**
 * How far (model metres) a clip can carry a skin beyond its rest bounds: a swing's reach, a crouch or a fall (#615).
 * A unit's skins are culled per view by their rest bounding sphere grown by this.
 */
const SKIN_REACH_METRES = 1;
/** Character meshes that cast no shadow (three-lighting's `notShadowCaster`): the eyes and eyebrows. */
const FACE_DETAIL = /^Eye(s|brows)$/;
const modelInverse = new THREE.Matrix4();
const jointInModel = new THREE.Matrix4();
const swungAt = new THREE.Vector3();
const swungTurn = new THREE.Quaternion();
const swungScale = new THREE.Vector3();
const swingTurn = new THREE.Quaternion();

/**
 * Turns `model`'s hanging items about their grip by the shared presenter's `swing`, a quaternion
 * in the model's frame, or puts them back as authored for null. Call after posing and placing.
 */
function swingHanging(model: THREE.Object3D, held: HeldItems, swing: readonly [number, number, number, number] | null): void {
  if (!swing) {
    for (const { holder, home: { joint, matrix: base }, hangs } of held.items) {
      if (hangs && holder.parent === joint && !holder.matrix.equals(base)) { holder.matrix.copy(base); }
    }
    return;
  }
  swingTurn.set(swing[0], swing[1], swing[2], swing[3]);
  model.updateWorldMatrix(true, false);
  modelInverse.copy(model.matrixWorld).invert();
  for (const { holder, home: { joint, matrix: base }, hangs } of held.items) {
    // A bow taken in hand (#556) follows the hand, not the swing.
    if (!hangs || holder.parent !== joint) { continue; }
    joint.updateWorldMatrix(true, false);
    // The socket in model space, turned about its own origin in the model's axes.
    jointInModel.multiplyMatrices(modelInverse, joint.matrixWorld);
    holder.matrix.multiplyMatrices(jointInModel, base).decompose(swungAt, swungTurn, swungScale);
    swungTurn.premultiply(swingTurn);
    holder.matrix.compose(swungAt, swungTurn, swungScale).premultiply(jointInModel.invert());
  }
}

/** What the bundle's `humanoid-appearance` says about the head: hood, hair tints and what headwear hides. */
type HeadLook = {
  /** The mesh nodes of the toggleable hood (part `outfit.hood`). */
  hood: string[];
  /** Tint base colours by colour id (`tint.<color>`). */
  tints: Map<string, [number, number, number]>;
  /** Materials a hairstyle's tint applies to, by hair entry. */
  hairMaterials: Map<string, string[]>;
  /** The eyebrow nodes and materials that follow the hair tint. */
  eyebrows: { nodes: string[]; materials: string[] };
  /** What each headwear entry hides (`outfit.hood`, `hair`). */
  hides: Map<string, string[]>;
};

function headLook(appearance: unknown): HeadLook {
  type Named = { id?: unknown; entry?: unknown; nodes?: unknown; tintMaterials?: unknown; hides?: unknown; baseColorFactor?: unknown };
  const value = appearance as { parts?: Named[]; tints?: Named[]; hair?: Named[]; headwear?: Named[]; eyebrows?: Named & { followsHairTint?: unknown } };
  const strings = (list: unknown): string[] => (Array.isArray(list) && list.every((item) => typeof item === "string") ? list : []);
  const hood = value.parts?.find((part) => part.id === "outfit.hood");
  // A generic body (#1332) has no outfit and so no hood part: the garment library's hood is a garment.
  const body = Array.isArray(value.parts) && value.parts.length === 0;
  if (!body && (!hood || strings(hood.nodes).length === 0)) {
    throw new Error("The Ranger's humanoid-appearance has no outfit.hood part.");
  }
  const tints = new Map((value.tints ?? []).flatMap((tint) => {
    const c = tint.baseColorFactor;
    return typeof tint.id === "string" && Array.isArray(c) ? [[tint.id, [Number(c[0]), Number(c[1]), Number(c[2])] as [number, number, number]] as const] : [];
  }));
  const hairMaterials = new Map((value.hair ?? []).flatMap((hair) => (typeof hair.entry === "string" ? [[hair.entry, strings(hair.tintMaterials)] as const] : [])));
  const eyebrows = value.eyebrows?.followsHairTint === true
    ? { nodes: strings(value.eyebrows.nodes), materials: strings(value.eyebrows.tintMaterials) } : { nodes: [], materials: [] };
  const hides = new Map((value.headwear ?? []).flatMap((item) => (typeof item.entry === "string" ? [[item.entry, strings(item.hides)] as const] : [])));
  return { hood: strings(hood?.nodes), tints, hairMaterials, eyebrows, hides };
}

/** Gives `object`'s meshes their own copies of the `names` materials, coloured `color` (linear). */
function tintMaterials(object: THREE.Object3D, names: readonly string[], color: readonly [number, number, number]): void {
  object.traverse((child) => {
    if (!(child instanceof THREE.Mesh)) { return; }
    const tint = (material: THREE.Material): THREE.Material => {
      if (!names.includes(material.name) || !(material instanceof THREE.MeshStandardMaterial)) { return material; }
      const copy = material.clone();
      copy.color.setRGB(color[0], color[1], color[2], THREE.LinearSRGBColorSpace);
      return copy;
    };
    child.material = Array.isArray(child.material) ? child.material.map(tint) : tint(child.material);
  });
}

/** The meshes under `nodes` of `model` that carry morph targets. */
function morphMeshes(model: THREE.Object3D, nodes: readonly string[]): THREE.Mesh[] {
  const meshes: THREE.Mesh[] = [];
  for (const name of nodes) {
    model.getObjectByName(name)?.traverse((child) => {
      if (child instanceof THREE.Mesh && child.morphTargetInfluences && child.morphTargetDictionary) { meshes.push(child); }
    });
  }
  return meshes;
}

/**
 * The `humanoid-appearance.face` section (#411) for the drawn `variant`, or null when the bundle has
 * none, lists the variant as unsupported (its levels of detail carry no targets) or the model lacks
 * a target an option names: the character then keeps the base face and the editor says so.
 */
export function faceLookOf(appearance: unknown, variant: string, model: THREE.Object3D): FaceLook | null {
  const face = (appearance as { face?: unknown }).face as
    { nodes?: unknown; features?: unknown; variants?: unknown } | undefined;
  if (!face || !Array.isArray(face.nodes) || !Array.isArray(face.features) || !Array.isArray(face.variants)) { return null; }
  if (!face.variants.includes(variant)) { return null; }
  const nodes = face.nodes.filter((node): node is string => typeof node === "string");
  const targets = new Set(morphMeshes(model, nodes).flatMap((mesh) => Object.keys(mesh.morphTargetDictionary ?? {})));
  const features: FaceFeature[] = [];
  for (const raw of face.features as { id?: unknown; label?: unknown; default?: unknown; options?: unknown }[]) {
    if (typeof raw.id !== "string" || typeof raw.default !== "string" || !Array.isArray(raw.options)) { return null; }
    const options = (raw.options as { id?: unknown; label?: unknown; morphs?: unknown }[]).map((option) => ({
      id: String(option.id), label: String(option.label ?? option.id),
      morphs: Object.fromEntries(Object.entries((option.morphs ?? {}) as Record<string, unknown>).map(([target, weight]) => [target, Number(weight)])),
    }));
    if (!options.some((option) => option.id === raw.default)
      || options.some((option) => Object.keys(option.morphs).some((target) => !targets.has(target)))) { return null; }
    features.push({ id: raw.id, label: typeof raw.label === "string" ? raw.label : raw.id, default: raw.default, options });
  }
  return features.length > 0 ? { nodes, features } : null;
}

/**
 * A player body's face detail options (#1372) from its `humanoid-appearance`: the shared editor metadata, without the
 * irises and marks when its complexion entry is not offered.
 */
function faceOptionsOf(appearance: unknown, complexion: boolean): FaceEditorOptions | null {
  try {
    const options = faceEditorOptions(appearance);
    return complexion ? options : { ...options, irises: [], marks: [] };
  } catch (error) {
    console.warn("The body's face detail options could not be read; the editor offers none.", error);
    return null;
  }
}

/**
 * Draws a player body's face detail (#1372) on a dressed `model`, as the native client does: the control and age
 * morphs (on the head, brows, eyes and beard), the skin tone on the skin materials, the iris on the eye material, and
 * the complexion overlays for {@link patchFaceOverlays} once its materials are lit. Set once per look build.
 */
function applyFaceDetail(model: THREE.Object3D, look: FaceDetailLook, complexionMap: (material: string) => THREE.Texture | null): void {
  if (Object.keys(look.morphs).length > 0) { setMorphs(model, look.morphs); }
  if (look.tone) { tintMaterials(model, look.tone.materials, look.tone.factor); }
  const iris = look.iris && complexionMap(look.iris.option);
  if (look.iris && iris) {
    const eye = look.iris.material;
    model.traverse((child) => {
      if (!(child instanceof THREE.Mesh) || Array.isArray(child.material) || child.material.name !== eye
        || !(child.material instanceof THREE.MeshStandardMaterial)) { return; }
      const copy = child.material.clone();
      copy.map = iris;
      child.material = copy;
    });
  }
  const overlays = look.overlays.flatMap(({ material, weight }) => {
    const map = complexionMap(material);
    return map ? [{ map, weight }] : [];
  }).slice(0, MAX_FACE_OVERLAYS);
  model.userData.faceOverlays = overlays.length > 0 && look.overlayMaterial && look.neutral
    ? { material: look.overlayMaterial, neutral: look.neutral, overlays } satisfies FaceOverlays : undefined;
}

/**
 * The entries a face detail draws from (#1372): the complexion for a chosen iris, marks or an age (the woman's wrinkles),
 * the painted head skins for an age. A body without them counts them settled.
 */
function detailItems(detail: FaceDetailSave | null): string[] {
  if (!detail) { return []; }
  const aged = detail.age !== undefined && detail.age !== "adult";
  const complexion = aged || (detail.iris !== undefined && detail.iris !== "brown") || Object.keys(detail.marks ?? {}).length > 0;
  return [...(complexion ? [COMPLEXION_ENTRY] : []), ...(aged ? [HEAD_SKIN_ENTRY] : [])];
}

/** The shared resolution of `detail` on a body (#1372), once per body and detail: looks are rebuilt, details rarely change. */
const faceDetailLooks = new Map<string, FaceDetailLook | null>();
function faceDetailLook(body: { character: string; appearanceText: string }, detail: FaceDetailSave): FaceDetailLook | null {
  const key = `${body.character}|${JSON.stringify(detail)}`;
  if (!faceDetailLooks.has(key)) {
    // An editor drag resolves many; keep the cache small.
    if (faceDetailLooks.size >= 256) { faceDetailLooks.clear(); }
    try {
      faceDetailLooks.set(key, faceLook(body.appearanceText, detail));
    } catch (error) {
      console.warn("The face detail could not be resolved; the authored face is shown.", error);
      faceDetailLooks.set(key, null);
    }
  }
  return faceDetailLooks.get(key) ?? null;
}

/** At most this many complexion overlays draw on one head (#1372): freckles, wrinkles and the four scars. */
const MAX_FACE_OVERLAYS = 6;
/** A head's complexion overlays (#1372): the material they multiply, its neutral grey and each overlay's map and weight. */
type FaceOverlays = { material: string; neutral: number; overlays: { map: THREE.Texture; weight: number }[] };

/**
 * The lit fragment that multiplies the base colour by `mix(1, overlay / neutral, weight)` for each of `count` overlays
 * (#1372), each its own sampler (sampler arrays take constant indices only).
 */
function faceOverlayFragment(count: number): string {
  const indices = Array.from({ length: count }, (_, i) => i);
  return [
    ...indices.map((i) => `uniform sampler2D faceOverlay${i};`),
    `uniform float faceOverlayWeights[${count}];`,
    "uniform float faceOverlayNeutral;",
    "MaterialSample sampleMaterial() {",
    "    MaterialSample m = sampleCleanMaterial();",
    "    vec3 factor = vec3(1.0);",
    ...indices.map((i) =>
      `    factor *= mix(vec3(1.0), texture(faceOverlay${i}, vUv).rgb / faceOverlayNeutral, faceOverlayWeights[${i}]);`),
    "    m.baseColor.rgb *= factor;",
    "    return m;",
    "}",
    "",
  ].join("\n");
}

/** Makes a unit's lit head material (`overlays.material`) draw its complexion overlays (#1372). */
function patchFaceOverlays(material: THREE.ShaderMaterial, overlays: FaceOverlays): void {
  const count = overlays.overlays.length;
  overlays.overlays.forEach(({ map }, i) => { material.uniforms[`faceOverlay${i}`] = { value: map }; });
  material.uniforms.faceOverlayWeights = { value: overlays.overlays.map(({ weight }) => weight) };
  material.uniforms.faceOverlayNeutral = { value: overlays.neutral };
  const fragment = faceOverlayFragment(count);
  material.onBeforeCompile = (shader) => {
    const replaceOnce = (source: string, anchor: string, replacement: string): string => {
      const at = source.indexOf(anchor);
      if (at < 0 || source.indexOf(anchor, at + anchor.length) >= 0) {
        throw new Error(`The lit shader no longer has exactly one "${anchor}".`);
      }
      return source.slice(0, at) + replacement + source.slice(at + anchor.length);
    };
    shader.fragmentShader = replaceOnce(shader.fragmentShader, "MaterialSample sampleMaterial() {", "MaterialSample sampleCleanMaterial() {");
    shader.fragmentShader = replaceOnce(shader.fragmentShader, "vec3 litRadiance(", `${fragment}vec3 litRadiance(`);
  };
  material.customProgramCacheKey = () => `face-overlays-${count}`;
  material.needsUpdate = true;
}

/** Resets `model`'s face morphs and applies the chosen option (or the default) of every feature. */
export function applyFace(model: THREE.Object3D, look: FaceLook, choice: FaceChoice): void {
  const meshes = morphMeshes(model, look.nodes);
  for (const mesh of meshes) { mesh.morphTargetInfluences!.fill(0); }
  for (const feature of look.features) {
    const option = feature.options.find((candidate) => candidate.id === choice[feature.id])
      ?? feature.options.find((candidate) => candidate.id === feature.default);
    for (const [target, weight] of Object.entries(option?.morphs ?? {})) {
      for (const mesh of meshes) {
        const index = mesh.morphTargetDictionary![target];
        if (index !== undefined) { mesh.morphTargetInfluences![index] = weight; }
      }
    }
  }
}

/**
 * One Ranger figure's bundle (`imported::Figure`, #493): its default entry, shared clips, sockets,
 * `humanoid-appearance` (with the game's presets, `figureAppearance`), the worn items loaded once,
 * and its rest bounds. Every figure has its own skeleton, so its looks pose with its own clips.
 */
type FigureBundle = {
  character: string;
  gltf: GLTF;
  /** A generic body's levels of detail (#1735), its geometries carrying their levels' indices; null without them. */
  lodChain(): FigureChain | null;
  /** Its clips: the base family loaded, the others on first use (#898). */
  sources: FamilyClips<THREE.AnimationClip>;
  sockets: ReadonlyMap<string, Socket>;
  motions: ReadonlyMap<string, ClipMotion>;
  /** The `humanoid-clips` descriptor JSON, for the shared presenter's traversal data (#500). */
  descriptor: string;
  appearance: unknown;
  look: HeadLook;
  /** Its `humanoid-appearance` as JSON text, for the shared face detail resolver (#1372, `faceLook`). */
  appearanceText: string;
  /** The complexion entry's base colour map of material `name` (an iris or overlay, #1372); null until it loaded. */
  complexionMap(name: string): THREE.Texture | null;
  /** The face features of the default entry (#411); null when it carries no face morphs. */
  face: FaceLook | null;
  physique: PhysiqueSupport;
  options: PlayerAppearanceOptions;
  /** A bundle entry's scene, loaded once: the residents', the class outfits' and the drops'. */
  scene(key: string, variant: string): Promise<THREE.Object3D>;
  /**
   * Dresses `model`: socket items, then the hair tinted with its eyebrows. An item's `scale` (about its grip,
   * default 1) keeps held items at their world size on a player body lifted to the player stature (#1370).
   */
  wear(model: THREE.Object3D, worn: readonly { key: string; socket: string; scale?: number }[], hairKey: string | null,
    tint: readonly [number, number, number] | undefined, face?: FacialWear): void;
  /** Hangs every chore item (#904) the figure has hidden on its socket of `model`, until a placement shows one; `scale` as `wear`'s. */
  carryChores(model: THREE.Object3D, chores?: readonly { item: string; socket: string }[], scale?: number): void;
  /**
   * Worn items load on demand (#979): true once each of `keys` the figure offers has settled
   * (loaded or failed), starting the others. Keys the figure does not offer count as settled.
   */
  itemsReady(keys: readonly string[]): boolean;
  /** Loads `keys` (every item the figure offers without), settling once each has settled. */
  loadItems(keys?: readonly string[]): Promise<void>;
  /** Rest bounds of the default entry posed in `rest`. */
  bounds: Pick<Asset, "floor" | "height" | "centre">;
};

/**
 * A player body's facial hair (#1373): the eyebrows' tint (else the hair's), a hair kit beard entry on its socket and
 * whether the head wears its painted stubble, all in `tint`'s colour id (`tint.grey`).
 */
type FacialWear = {
  tintId: string; tint: readonly [number, number, number] | undefined; beard: string | null; stubble: boolean;
  /** The painted head skin's age (`headSkins.textures[].age`, #1372): `base` keeps the authored head unless stubbled. */
  ageSkin?: string;
};

/** The Redbrand faction kit's directory beside the figures (`presets::REDBRAND_KIT`, #675). */
const REDBRAND_KIT = "redbrand.kit";
/** The hair and beard kit's directory beside the figures (`presets::HAIR_KIT`, #677). */
const HAIR_KIT = "hair.kit";
/** The man's body's painted head skins (`headSkins.entry`), whose stubble and age materials a look wears (#1373, #1372). */
const HEAD_SKIN_ENTRY = "skin.head";
/** A player body's complexion (`complexion.entry`, #1372): the iris and overlay materials a face detail wears. */
const COMPLEXION_ENTRY = "skin.complexion";
/** The socket a textured hair piece rides on a body: the kit's own fit socket on the head joint (#1373). */
const TEXTURED_HAIR_SOCKET = "head.hair.textured";

/** The player body `character`'s catalogue fit (`male`, `female`), or null for a Ranger figure. */
function bodyFit(character: string): "male" | "female" | null {
  return character === figureKeys().bodyMale ? "male" : character === figureKeys().bodyFemale ? "female" : null;
}

/** The kit piece `hair` draws on the body `fit` (#1373, `PlayerLook::hair_piece`): entry and fit, or null when bald or unfitted. */
function hairPiece(hair: Hair, fit: "male" | "female"): { key: string; fit: HairFit } | null {
  const catalogue = equipmentOf().hairCatalogue;
  if (hair.style === "bald") { return null; }
  // A style the body lacks (the page's own unsaved preview may hold one) shows the body's default.
  const row = catalogue.hair[hair.style]?.[fit] ? catalogue.hair[hair.style] : catalogue.hair[catalogue.defaults[fit]];
  const fitted = row?.[fit];
  return row?.entry && fitted ? { key: row.entry, fit: fitted } : null;
}

/** What `hair`'s facial hair draws (#1373): `stubble`, a hair kit beard entry, or null for clean-shaven. */
function facialPiece(hair: Hair): string | null {
  return hair.facial ? equipmentOf().hairCatalogue.facialHair[hair.facial] ?? null : null;
}

/**
 * A kit `scripts/fetch-bundles.sh` fetches into `characters/<directory>/`: its descriptor
 * attachment and each entry's glTF URL by `<key>/<variant>`. Null when the kit was not fetched,
 * and the figure keeps what its own bundle offers (`absent` says what). The Redbrand kit's
 * figures (asset-tooling #522) play the male's clips by joint name; the hair kit's pieces
 * (asset-tooling #525) go under his sockets.
 */
async function loadKit(directory: string, attachmentName: string, absent: string): Promise<{ descriptor: unknown; scenes: Map<string, string> } | null> {
  const base = new URL(`${import.meta.env.BASE_URL}characters/${directory}/`, window.location.href);
  try {
    type KitAsset = { key: string; variant: string; path: string; attachments?: { name?: string; path?: string }[] };
    const assets = ((await retrying(() => fetchJson(new URL("manifest.json", base)))) as { assets?: KitAsset[] }).assets ?? [];
    const attachment = assets.flatMap((asset) => asset.attachments ?? []).find((item) => item.name === attachmentName);
    if (!attachment?.path) { throw new Error(`no ${attachmentName}`); }
    return {
      descriptor: await retrying(() => fetchJson(new URL(attachment.path!, base))),
      scenes: new Map(assets.map((asset) => [`${asset.key}/${asset.variant}`, new URL(asset.path, base).href])),
    };
  } catch (error) {
    console.info(`The ${directory} kit is not available (run scripts/fetch-bundles.sh); ${absent}`, error);
    return null;
  }
}

/**
 * Loads the figure `character` from `characters/<character>/`: its default entry, base clips,
 * sockets and appearance (#979: what drawing it needs). Its worn items, the `keys` it may carry
 * (socketed by their grip) and every hairstyle in the tintable variant (`hair` among them), load
 * on demand through `itemsReady`/`loadItems`.
 */
async function loadFigure(loader: GLTFLoader, character: string, keys: readonly string[], hair: readonly string[],
  rest: string): Promise<FigureBundle> {
  const url = (path: string) => releaseUrl(path, character);
  // Nothing stands in for a generic body and what it wears, so their downloads are tried again; a Ranger figure that
  // fails has the other one.
  const generic = character === figureKeys().bodyMale || character === figureKeys().bodyFemale;
  const source = generic ? retriedLoader(loader) : loader;
  const again = <T>(load: () => Promise<T>): Promise<T> => (generic ? retrying(load) : load());
  const json = (path: string): Promise<unknown> => again(() => releaseJson(path, character));
  // The Redbrand faction kit's figures and armour (#675) and the hair kit's pieces, fitted to the
  // male head (#677), ride with the male's entries; their metadata loads beside his own.
  // The textured hair kit's styles (#1373) are fitted to both player bodies' heads.
  const fit = bodyFit(character);
  const catalogue = equipmentOf().hairCatalogue;
  const kits = Promise.all([
    character === figureKeys().male ? loadKit(REDBRAND_KIT, "redbrand-descriptor", "the bandits keep the soldier's outfit.") : null,
    fitsMaleHead(character) ? loadKit(HAIR_KIT, "hair-descriptor", "the figure has only the hair and beards the Ranger bundle still offers.") : null,
    fit ? loadKit(catalogue.texturedKit, catalogue.texturedDescriptor, "players with textured hair show their body's default hair.") : null,
  ]);
  const [manifest, equipment] = await Promise.all([
    json(`${character.replaceAll(".", "-")}.index.json`),
    again(equipmentIndex),
  ]);
  // The load plan's file closures (#1810): what each entry of the figure's and the equipment's releases reads.
  loadGraph.closures(`characters/${character}`, manifest);
  loadGraph.closures(`characters/${EQUIPMENT}`, equipment);
  const entry = bundleEntry(manifest, character);
  /** The glTF URL of entry `key`: an item from the equipment release, anything else the figure's own. */
  const entryUrl = (key: string, variant?: string) => key.startsWith("equipment.")
    ? equipmentUrl(equipment, key, variant)
    : url(entryFile(bundleEntry(manifest, key, variant), ".gltf"));
  /** Where the off hand holds equipment item `key` (its `humanoid-item` `grip.offhand` frame, #1718); null for none. */
  const offhandPoint = async (key: string): Promise<readonly [number, number, number] | null> => {
    try {
      return await itemFrame(equipment, key, "grip.offhand");
    } catch (error) {
      console.warn(`The equipment item ${key} has no readable descriptor; its holder keeps the clip's off hand.`, error);
      return null;
    }
  };
  // The base clip family with the model, the others on first use (#898); the combined file without families.
  const families = starterFamilies(clipFamilies(manifest).families);
  const base = families.find((family) => family.family === BASE_FAMILY);
  const library = base?.file ?? entry.clips;
  if (!library) { throw new Error(`The ${character} download index has no shared clips.`); }
  // A generic body's levels of detail (#1735): its default entry's levels and the chain its dressed figures switch by.
  const lods = generic ? Promise.all([
    loadLevels(loader, url(`${character}.default.lods.gltf`)),
    fetch(url(`${character.replaceAll(".", "-")}.lods.json`)).then((response) => {
      if (!response.ok) { throw new Error(`lods.json ${response.status}`); }
      return response.text();
    }),
  ]).catch((error: unknown) => {
    console.info(`The ${character} body has no levels of detail; its figures draw in full.`, error);
    return null;
  }) : Promise.resolve(null);
  const [gltf, animationLibrary, sockets, descriptor, ownAppearance, [kit, hairKit, texturedKit], levels] = await Promise.all([
    source.loadAsync(url(entryFile(entry, ".gltf"))),
    source.loadAsync(url(library)),
    json(entryFile(entry, ".humanoid-sockets.json")).then(socketsOf),
    json(entryFile(entry, ".humanoid-clips.json")),
    json(entryFile(entry, ".humanoid-appearance.json")),
    kits,
    lods,
  ]);
  const motions = clipMotionsOf(descriptor);
  const kitScene = (id: string) => kit?.scenes.get(id) ?? hairKit?.scenes.get(id) ?? texturedKit?.scenes.get(id);
  const appearance = figureAppearance(character, ownAppearance, kit?.descriptor ?? null, hairKit?.descriptor ?? null,
    texturedKit?.descriptor ?? null);
  // A textured piece rides the kit's own fit socket on the body's head joint, so its Head lands on the body's (#1373).
  const fitSocket = fit && (texturedKit?.descriptor as { fits?: Record<string, { socket?: { translation?: number[]; rotation?: number[] } }> } | undefined)
    ?.fits?.[fit]?.socket;
  const headJoint = sockets.get(equipmentOf().hairSocket)?.joint;
  if (fitSocket?.translation && fitSocket.rotation && headJoint) {
    const [x = 0, y = 0, z = 0] = fitSocket.translation;
    const [qx = 0, qy = 0, qz = 0, qw = 1] = fitSocket.rotation;
    const matrix = new THREE.Matrix4().compose(new THREE.Vector3(x, y, z), new THREE.Quaternion(qx, qy, qz, qw), new THREE.Vector3(1, 1, 1));
    sockets.set(TEXTURED_HAIR_SOCKET, { id: TEXTURED_HAIR_SOCKET, joint: headJoint, matrix });
  }
  declareChains(declaredChains(appearance));
  const look = headLook(appearance);
  const face = faceLookOf(appearance, entry.variant, gltf.scene);
  if (!face) { console.info(`The ${character} bundle has no face morphs for its drawn entry; faces keep the base shape.`); }
  const load = async (key: string, variant?: string) => {
    const path = (variant !== undefined ? kitScene(`${key}/${variant}`) : undefined) ?? entryUrl(key, variant);
    const { scene, gripInverse } = await loadGripped(source, path, (scene) => {
      if (fitsMaleHead(character) && key === "hair.long") {
        // The male long locks are authored lower than the buzzed scalp in the same asset.
        // Lift only the locks so the scalp stays seated on the head.hair socket.
        const locks = scene.getObjectByName("Hair_Long");
        if (!locks) { throw new Error("The Ranger's long-hair asset has no Hair_Long node."); }
        locks.position.y += 0.1;
      }
    });
    // Hairstyles are authored in rest model space with no grip: their origin is the socket's.
    if (!gripInverse && variant === undefined) { throw new Error(`The Ranger bundle's ${key} has no grip frame.`); }
    // An item the main hand may hold in both hands names where the off hand holds it (#1718), in its descriptor only.
    const offhand = variant === undefined && mainHandItems().has(key) ? await offhandPoint(key) : null;
    return [key, { scene, gripInverse: gripInverse ?? new THREE.Matrix4(), offhand }] as const;
  };
  const scenes = new Map<string, Promise<THREE.Object3D>>();
  const scene = (key: string, variant: string): Promise<THREE.Object3D> => {
    const id = `${key}/${variant}`;
    let loaded = scenes.get(id);
    if (!loaded) {
      const path = kitScene(id) ?? entryUrl(key, variant);
      loaded = loader.loadAsync(path).then((result) => {
        result.scene.updateMatrixWorld(true);
        return result.scene;
      });
      scenes.set(id, loaded);
    }
    return loaded;
  };
  // Every hairstyle the bundle offers in the tintable variant: the viewer's and the varied residents'.
  const hairKeys = [...new Set([...hair, ...tintableHair(appearance)])];
  const available = new Set([manifest, equipment].flatMap((index) => (index as { entries: DownloadEntry[] }).entries)
    .filter((entry) => entry.variant === "default").map((entry) => entry.key));
  /** What the figure may wear: each offered item, in its default variant, and each hairstyle, in the tintable one. */
  const offered = new Map<string, string | undefined>([
    ...keys.filter((key) => available.has(key)).map((key) => [key, undefined] as const),
    ...hairKeys.map((key) => [key, equipmentOf().hairVariant] as const),
  ]);
  /** The socket each hair entry rides when not `head.hair`: the textured pieces' fit socket. */
  const hairSockets = new Map<string, string>();
  if (fit) {
    // A player body's fitted pieces from the shared catalogue (#1373): the textured styles in its fit, the hair
    // kit's beards and its painted stubble, each where the fetched kits and body have it.
    for (const row of Object.values(catalogue.hair)) {
      const fitted = row[fit];
      if (!row.entry || fitted?.kit !== "textured" || !kitScene(`${row.entry}/${fitted.variant}`) || !sockets.has(TEXTURED_HAIR_SOCKET)) { continue; }
      offered.set(row.entry, fitted.variant);
      hairSockets.set(row.entry, TEXTURED_HAIR_SOCKET);
    }
    for (const piece of Object.values(catalogue.facialHair)) {
      if (piece?.startsWith("beard.") && kitScene(`${piece}/default`)) { offered.set(piece, "default"); }
    }
    const headSkins = (appearance as { headSkins?: { entry?: unknown } }).headSkins;
    if (headSkins?.entry === HEAD_SKIN_ENTRY) { offered.set(HEAD_SKIN_ENTRY, "default"); }
    const complexion = (appearance as { complexion?: { entry?: unknown } }).complexion;
    if (complexion?.entry === COMPLEXION_ENTRY) { offered.set(COMPLEXION_ENTRY, "default"); }
  }
  const items = new Map<string, { scene: THREE.Object3D; gripInverse: THREE.Matrix4; offhand: readonly [number, number, number] | null }>();
  const itemLoads = new Map<string, Promise<void>>();
  /** Items that failed to load: a look then goes without them (#979) instead of failing the figure. */
  const failedItems = new Set<string>();
  const loadItem = (key: string): Promise<void> | null => {
    if (!offered.has(key)) { return null; }
    let pending = itemLoads.get(key);
    if (!pending) {
      pending = load(key, offered.get(key)).then(([, item]) => { items.set(key, item); }, (error: unknown) => {
        failedItems.add(key);
        console.warn(`The ${character} item ${key} failed to load; looks go without it.`, error);
      });
      itemLoads.set(key, pending);
    }
    return pending;
  };
  const itemsReady: FigureBundle["itemsReady"] = (wanted) => {
    let ready = true;
    for (const key of wanted) {
      if (loadItem(key) !== null && !items.has(key) && !failedItems.has(key)) { ready = false; }
    }
    return ready;
  };
  const loadItems: FigureBundle["loadItems"] = async (wanted = [...offered.keys()]) => {
    await Promise.all(wanted.map(loadItem));
  };
  const knight = (appearance as { outfits?: { id?: string }[] }).outfits?.some((outfit) => outfit.id === "outfit.knight") ?? false;
  const hasClassOutfits = (appearance as { presets?: { id?: string }[] }).presets?.some((preset) => preset.id?.startsWith("class.")) ?? false;
  // The choices come from what the figure's indexes offer, so they show before the items load.
  const options: PlayerAppearanceOptions = {
    knight,
    headwear: ([...Object.keys(equipmentOf().headwear), "none"] as Headwear[]).filter((key) =>
      (key !== "class" || hasClassOutfits || knight) && headwearItems(key).every((item) => offered.has(item.key))),
    // A player body offers its catalogue fits (#1373), a Ranger figure the bundle hairstyles of #376.
    hair: ["bald", ...(fit
      ? Object.entries(catalogue.hair).filter(([, row]) => row.entry && row[fit] && offered.has(row.entry)).map(([style]) => style)
      : Object.entries(equipmentOf().hair).filter(([, entry]) => offered.has(entry)).map(([style]) => style))],
    facialHair: ["clean-shaven", ...(fit ? Object.entries(catalogue.facialHair)
      .filter(([, piece]) => piece !== null && offered.has(piece === "stubble" ? HEAD_SKIN_ENTRY : piece)).map(([option]) => option) : [])],
    // The face detail (#1372) the body's published descriptor offers: its controls whatever loads, the complexion's
    // irises and marks only with its entry, so no control is inert.
    face: fit ? faceOptionsOf(appearance, offered.has(COMPLEXION_ENTRY)) : null,
    random: fit ? (seed) => randomAppearance(character, appearance, seed) : null,
  };
  const loaded = new Map(animationLibrary.animations.map((clip) => [clip.name, clip]));
  withSecondaryPoses(loaded, descriptor);
  const sources = new FamilyClips(loaded, new Map([...loaded].map(([name, clip]) => [name, clip.duration])), base ? families : [],
    async (family) => {
      const clips = new Map((await source.loadAsync(url(family.file))).animations.map((clip) => [clip.name, clip]));
      withSecondaryPoses(clips, descriptor);
      return clips;
    });
  /** The facial hair option of this appearance whose piece is the beard entry `entry`: its tint materials and socket. */
  const beardOption = (entry: string) => ((appearance as { facialHair?: { options?: { entry?: unknown; socket?: unknown; tintMaterials?: unknown }[] } })
    .facialHair?.options ?? []).find((option) => option.entry === entry);
  const wear: FigureBundle["wear"] = (model, worn, hairKey, tint, face) => {
    const held = heldOf(model, sockets);
    const tables = equipmentOf();
    const beard = face?.beard && items.has(face.beard) ? beardOption(face.beard) : undefined;
    type Worn = { key: string; socket: string; scale?: number };
    const beardItem: Worn[] = beard && face?.beard ? [{ key: face.beard, socket: typeof beard.socket === "string" ? beard.socket : "head.armor" }] : [];
    const hairItem: Worn[] = hairKey ? [{ key: hairKey, socket: hairSockets.get(hairKey) ?? tables.hairSocket }] : [];
    for (const { key, socket, scale = 1 } of [...worn, ...hairItem, ...beardItem]) {
      const item = items.get(key);
      const place = sockets.get(socket);
      if (failedItems.has(key)) { continue; }
      if (!item || !place) {
        throw new Error(`The ${character} bundle has no ${key} for socket ${socket}.`);
      }
      // The bow is skinned to its own grip/nock joints; SkeletonUtils clones those too.
      const clone = cloneSkinned(item.scene);
      if (key === hairKey && tint) { tintMaterials(clone, look.hairMaterials.get(key) ?? [], tint); }
      if (key === face?.beard && face.tint && Array.isArray(beard?.tintMaterials)) {
        tintMaterials(clone, beard.tintMaterials.filter((name): name is string => typeof name === "string"), face.tint);
      }
      const carried = carryItem(model, held, key, place, clone, item.gripInverse, true, scale);
      if (item.offhand) { const [x, y, z] = item.offhand; carried.offhand = [x * scale, y * scale, z * scale]; }
      const crossbow = key === tables.bolt.key && socket === tables.bolt.handSocket
        ? held.items.find((each) => each.item === tables.crossbow.key) : undefined;
      if (crossbow) {
        // The arrow stands in for the bolt, scaled to its length (#607).
        const { bolt } = tables;
        const boltScale = new THREE.Matrix4().makeScale(bolt.scale, bolt.scale, bolt.scale);
        carried.holder.matrix.copy(gripPlace(place.matrix, scale * bolt.scale, item.gripInverse));
        carried.home.matrix.copy(carried.holder.matrix);
        const [x, y, z] = bolt.groove.translation;
        const groove = new THREE.Matrix4().compose(new THREE.Vector3(x, y, z), new THREE.Quaternion(...bolt.groove.rotation), new THREE.Vector3(1, 1, 1));
        // The groove is in the crossbow's grip frame; the crossbow's holder is its item origin.
        carried.groove = {
          joint: crossbow.holder, matrix: crossbow.gripInverse.clone().invert().multiply(groove).multiply(boltScale).multiply(item.gripInverse),
        };
      }
      // A dagger carrier's right hand holds each throwable hidden until a throw shows it (#611).
      const { throwables } = tables;
      if (socket === throwables.socket && throwableHolders().has(key)) {
        for (const thrown of throwables.items) {
          const loaded = items.get(thrown);
          if (loaded) { carryItem(model, held, thrown, place, cloneSkinned(loaded.scene), loaded.gripInverse, false, scale); }
        }
      }
    }
    // The eyebrows follow the facial hair's colour (#1373), which follows the hair's unless chosen.
    const brows = face?.tint ?? tint;
    if (brows) {
      for (const name of look.eyebrows.nodes) {
        const node = model.getObjectByName(name);
        if (node) { tintMaterials(node, look.eyebrows.materials, brows); }
      }
    }
    // The painted head (#1373, #1372): the head skins' material of the body's own skin for the face's age and, with
    // stubble, the colour's shade (`units::face::head_skin`).
    const ageSkin = face?.ageSkin ?? "base";
    const skinScene = face?.stubble || ageSkin !== "base" ? items.get(HEAD_SKIN_ENTRY)?.scene : undefined;
    if (face && skinScene) {
      type Skins = { material?: unknown; stubbleShades?: Record<string, unknown>; textures?: { skin?: unknown; age?: unknown; stubble?: unknown; material?: unknown }[] };
      const skins = (appearance as { headSkins?: Skins }).headSkins;
      const skin = (appearance as { skins?: { id?: unknown; variant?: unknown }[] }).skins?.find((each) => each.variant === entry.variant)?.id;
      const shade = face.stubble ? skins?.stubbleShades?.[face.tintId] : undefined;
      const painted = skins?.textures?.find((texture) => texture.skin === skin && texture.age === ageSkin && texture.stubble === shade)?.material;
      let stubble = null as THREE.MeshStandardMaterial | null;
      skinScene.traverse((child) => {
        if (child instanceof THREE.Mesh && child.material instanceof THREE.MeshStandardMaterial && child.material.name === painted) { stubble = child.material; }
      });
      if (stubble && typeof skins?.material === "string") { applyHeadSkin(model, { material: skins.material, skin: stubble }); }
    }
  };
  const carryChores: FigureBundle["carryChores"] = (model, chores = equipmentOf().chores, scale = 1) => {
    const held = heldOf(model, sockets);
    for (const { item: key, socket } of chores) {
      const item = items.get(key);
      const place = sockets.get(socket);
      if (!item || !place) { continue; }
      carryItem(model, held, key, place, cloneSkinned(item.scene), item.gripInverse, false, scale);
    }
  };
  const probe = mixerPosable(cloneSkinned(gltf.scene), sources);
  const bounds = measure(probe, rest);
  probe.dispose();
  // The complexion entry's iris and overlay maps by material name (#1372), once it loaded.
  const complexionMap = (name: string): THREE.Texture | null => {
    let map: THREE.Texture | null = null;
    items.get(COMPLEXION_ENTRY)?.scene.traverse((child) => {
      if (child instanceof THREE.Mesh && child.material instanceof THREE.MeshStandardMaterial && child.material.name === name) { map = child.material.map; }
    });
    return map;
  };
  if (levels) { attachLevels(gltf, levels[0]); }
  let chain: FigureChain | null | undefined;
  const lodChain = (): FigureChain | null => {
    if (chain === undefined && levels) {
      try {
        chain = bodyLodChain(levels[1]);
      } catch (error) {
        console.info(`The ${character} body's levels of detail are not drawn.`, error);
        chain = null;
      }
    }
    return chain ?? null;
  };
  return { character, gltf, lodChain, sources, sockets, motions, descriptor: JSON.stringify(descriptor), appearance, appearanceText: JSON.stringify(appearance), look, face, options, physique: physiqueSupport(appearance, entry.variant, gltf.scene), scene, wear, carryChores, itemsReady, loadItems, complexionMap, bounds };
}

/**
 * The figure and worn items the player's look needs first (#979): the character picker's
 * selection, or the male with nothing chosen yet.
 */
type PlayerSelection = { figure: string; keys: () => readonly string[] };

/**
 * The chore items a resident (#904) or the Redbrand signal horn (#952) a Redbrand carries, hidden until a placement
 * shows one, by preset id; none for anyone else.
 */
function residentChores(resident: string | null): readonly ChoreCarry[] {
  if (resident?.startsWith("resident.")) { return equipmentOf().chores; }
  if (resident?.startsWith("enemy.redbrand.")) { return [equipmentOf().signalHorn]; }
  return [];
}

/**
 * The items a look wears: its loadout's, its headwear's and its hairstyle (the tintable variant),
 * and with the dagger the throwables it draws from the belt (#611).
 */
export function lookItems(loadout: Loadout, headwear: Headwear | null, hair: Hair | null): string[] {
  const carried = loadoutItems(loadout);
  return [...new Set([
    ...carried.map((item) => item.key),
    ...(headwear ? headwearItems(headwear).map((item) => item.key) : []),
    // A Ranger figure's bundle hairstyle or a body's catalogue piece (#1373): a figure without one counts it settled.
    ...(hair && hair.style !== "bald" ? [equipmentOf().hair[hair.style], equipmentOf().hairCatalogue.hair[hair.style]?.entry] : []),
    ...(hair ? [facialPiece(hair)].map((piece) => (piece === "stubble" ? HEAD_SKIN_ENTRY : piece)) : []),
    ...(carried.some((item) => throwableHolders().has(item.key)) ? equipmentOf().throwables.items : []),
  ].filter((key): key is string => typeof key === "string"))];
}

/**
 * The Ranger figures (#493), each loaded once on first ask; concurrent asks share the load (#979).
 * `first` settles with the first figure to load: whichever selection asked first, so the
 * picker's female shows without waiting for the male. If a figure fails, the other can still supply the shared clips. `first` fails once both have failed.
 */
type RangerFigures = {
  figures: ReadonlyMap<string, FigureBundle>;
  failed: ReadonlySet<string>;
  figure(character: string): Promise<FigureBundle>;
  /** Whether `character` has loaded; the first ask starts it. */
  playerReady(character: string): boolean;
  first: Promise<FigureBundle>;
  /** The garment library (#1332): undefined while loading (the first ask starts it), null without the kit. */
  garments(): Wardrobe | null | undefined;
  /** The garment library once it has loaded, null without the kit; starts its load. */
  loadGarments(): Promise<Wardrobe | null>;
  /** The garment library if it loaded, without starting its load. */
  peekGarments(): Wardrobe | null | undefined;
};

function rangerFigures(loader: GLTFLoader, rest: () => string): RangerFigures {
  // The residents' headwear, the farmer's straw hat (#418), rides with the viewer's headwear choices.
  const tables = equipmentOf();
  const headwear = [...Object.values(tables.headwear), tables.residentHeadwear].flat().map((item) => item.key);
  const keys = [...new Set([...Object.values(loadoutTableOf()).flat().map((item) => item.key), ...headwear, ...tables.throwables.items, ...tables.chores.map((chore) => chore.item), tables.signalHorn.item])];
  const figures = new Map<string, FigureBundle>();
  const loadingFigures = new Map<string, Promise<FigureBundle>>();
  const failed = new Set<string>();
  let settleFirst!: (figure: FigureBundle) => void;
  let failFirst!: (error: unknown) => void;
  const first = new Promise<FigureBundle>((resolve, reject) => { settleFirst = resolve; failFirst = reject; });
  first.catch(() => {});
  const figure = (character: string): Promise<FigureBundle> => {
    const ready = figures.get(character);
    if (ready) { return Promise.resolve(ready); }
    let pending = loadingFigures.get(character);
    if (!pending) {
      // The headwear is fitted to one figure's head (`HEADWEAR_FIGURE`); the other figures carry the rest.
      // The man's body (#1332) wears the headwear and hair fitted to his head too.
      const maleHead = character === tables.headwearFigure || character === figureKeys().bodyMale;
      const carried = maleHead ? keys : keys.filter((key) => !headwear.includes(key));
      pending = loadFigure(loader, character, carried, maleHead ? Object.values(tables.hair) : [], rest()).then((loaded) => {
        figures.set(character, loaded);
        // The bodies (#1332) dress players once loaded; the first drawable figure is a Ranger figure.
        if (rangerFigureKeys().includes(character)) { settleFirst(loaded); }
        return loaded;
      }, (error: unknown) => {
        failed.add(character);
        console.warn(`The Ranger figure ${character} failed to load.`, error);
        if (character === figureKeys().male || character === figureKeys().female) {
          const other = character === figureKeys().male ? figureKeys().female : figureKeys().male;
          if (failed.has(other)) { failFirst(error); } else { void figure(other).catch(() => {}); }
        }
        throw error;
      });
      loadingFigures.set(character, pending);
    }
    return pending;
  };
  const playerReady = (character: string): boolean => {
    if (figures.has(character)) { return true; }
    if (!failed.has(character)) { figure(character).catch(() => {}); }
    return false;
  };
  // The garment library (#1332), loaded on first ask: undefined while loading, null without it.
  let wardrobe: Wardrobe | null | undefined;
  let loadingWardrobe: Promise<Wardrobe | null> | null = null;
  const loadGarments = (): Promise<Wardrobe | null> => {
    loadingWardrobe ??= Wardrobe.load(loader).then((loaded) => { wardrobe = loaded; return loaded; });
    return loadingWardrobe;
  };
  const garments = (): Wardrobe | null | undefined => {
    void loadGarments();
    return wardrobe;
  };
  return { figures, failed, figure, playerReady, first, garments, loadGarments, peekGarments: () => wardrobe };
}

/**
 * The Ranger asset (#493), drawable once the first selected figure has loaded (#979); no figure
 * waits for items it does not wear. Then the selected look's items load, then the male and
 * everything the world's Rangers may wear; `worldReady` settles with his clip descriptor once
 * they have.
 */
async function loadRanger(set: RangerFigures, selection: () => PlayerSelection): Promise<Asset> {
  const { figures, figure, playerReady } = set;
  const failedFigures = set.failed;
  set.playerReady(selection().figure);
  const lead = await set.first;
  /** The male figure, which the world's Rangers, residents and class outfits are drawn on. */
  const maleFigure = (): FigureBundle => {
    const male = figures.get(figureKeys().male);
    if (!male) { throw new Error("The male Ranger figure has not loaded."); }
    return male;
  };
  const worldReady = (async () => {
    const chosen = selection();
    await figure(chosen.figure).then((selected) => selected.loadItems(chosen.keys())).catch(() => {});
    const male = await figure(figureKeys().male);
    await male.loadItems();
    return male.descriptor;
  })();
  let femaleKnight: ResidentLook | null = null;
  let loadingKnight: Promise<void> | null = null;
  const knightReady = (): boolean => {
    const female = figures.get(figureKeys().female);
    if (!female?.options.knight) { return false; }
    loadingKnight ??= residentLooks({ ...(female.appearance as object), presets: [
      { id: "player.knight", outfit: "outfit.knight", skin: "skin.light" },
    ] }, female.look, female.scene).then((looks) => {
      femaleKnight = looks.get("player.knight") ?? null;
    }).catch((error: unknown) => {
      console.warn("The female knight outfit failed to load; keeping the archer outfit.", error);
    });
    return femaleKnight !== null;
  };
  let residents: Map<string, ResidentLook> | null = null;
  /** Loaded class outfit presets (#379): a look, or null while loading or after failing. */
  const outfits = new Map<string, ResidentLook | null>();
  /** The drop armour's pieces by socket: what an equipped drop wears (`DROP_ARMOR_OUTFIT`). */
  let drops: Map<string, THREE.Object3D> | null = null;
  /** Puts an outfit's or a drop's armour plate on its socket. */
  const plate = (model: THREE.Object3D, node: THREE.Object3D, socket: string) => {
    const place = maleFigure().sockets.get(socket);
    if (!place) { throw new Error(`The Ranger bundle has no socket ${socket}.`); }
    // Plates and beards are authored in rest model space: their origin is the socket's.
    attachItem(model, node.clone(), new THREE.Matrix4(), place);
  };
  /**
   * A player in their class starter outfit (#379). The viewer (a chosen `headwear`) keeps their own
   * face and hair; everyone else wears the preset's face, hair and beards. The chosen headwear
   * decides the head: the outfit's own hood and head plate (`class`), the outfit's hood or else the
   * bundle's (`wayfarer-hood`), an item, or nothing. Equipped drops replace the outfit's plates on
   * the sockets they cover; the class colour stays on the `classTrim` garments.
   */
  const dressOutfit = (outfit: ClassOutfit, { loadout, headwear, hair, face: chosen }: Dress): THREE.Object3D => {
    const { look, wear, sockets } = maleFigure();
    const preset = outfits.get(outfit.preset);
    if (!preset) { throw new Error(`The Ranger bundle's class outfit ${outfit.preset} has not loaded.`); }
    const viewer = headwear !== null;
    const head = headwear ?? "class";
    const model = cloneSkinned(preset.character);
    if (preset.face) { applyFace(model, preset.face, viewer && chosen ? chosen : preset.choice); }
    const ownHood = (head === "class" || head === "wayfarer-hood") && preset.hood.length > 0;
    // `outfit.hood` names every variant's hood: the bundle's and the class outfits' own. An outfit
    // variant without the bundle's hood shows the hair under `wayfarer-hood` instead.
    const baseHoods = look.hood.filter((hood) => !preset.hood.includes(hood))
      .flatMap((name) => model.getObjectByName(THREE.PropertyBinding.sanitizeNodeName(name)) ?? []);
    const baseHood = head === "wayfarer-hood" && preset.hood.length === 0 && baseHoods.length > 0;
    for (const node of baseHoods) { node.visible = baseHood; }
    for (const name of preset.hood) {
      const node = model.getObjectByName(THREE.PropertyBinding.sanitizeNodeName(name));
      if (node) { node.visible = ownHood; }
    }
    const items = headwearItems(head);
    for (const piece of preset.pieces) {
      if (piece.beard) {
        if (viewer) { continue; }
        const clone = clonePiece(piece);
        if (piece.tint) { tintMaterials(clone, piece.materials, piece.tint); }
        attachItem(model, clone, new THREE.Matrix4(), sockets.get(piece.socket)!);
        continue;
      }
      if (outfit.replaced.includes(piece.socket) || (piece.socket === "head.armor" && head !== "class")) { continue; }
      plate(model, piece.node, piece.socket);
    }
    for (const socket of outfit.replaced) {
      // A chosen headwear item takes the head over a drop's helm.
      if (socket === "head.armor" && items.length > 0) { continue; }
      const node = drops?.get(socket);
      if (node) { plate(model, node, socket); }
    }
    const worn = [...loadoutItems(loadout), ...items];
    const hooded = ownHood || baseHood;
    if (viewer) {
      const hairHidden = hooded || worn.some(({ key }) => look.hides.get(key)?.includes("hair"));
      const hairKey = hair && hair.style !== "bald" && !hairHidden ? equipmentOf().hair[hair.style] ?? null : null;
      wear(model, worn, hairKey, hair ? look.tints.get(`tint.${hair.color}`) : undefined);
    } else {
      wear(model, worn, hooded ? null : preset.hair, preset.tint);
    }
    if (preset.trim) { tintMaterials(model, preset.trim.materials, preset.trim.color); }
    return model;
  };
  const outfitReady = (preset: string): boolean => {
    if (outfits.has(preset)) { return outfits.get(preset) !== null; }
    // The class outfits are the male's: they wait for him without blocking another selected figure.
    if (!playerReady(figureKeys().male)) { return false; }
    const { appearance, look, scene } = maleFigure();
    outfits.set(preset, null);
    void Promise.all([
      residentLooks(appearance, look, scene, (id) => id === preset),
      drops ? Promise.resolve(drops) : dropPieces(appearance, scene),
    ]).then(([looks, pieces]) => {
      drops = pieces;
      const loaded = looks.get(preset);
      if (!loaded) { throw new Error(`The Ranger bundle has no class outfit preset ${preset}.`); }
      outfits.set(preset, loaded);
    }).catch((error: unknown) => {
      console.warn(`The class outfit ${preset} failed to load; keeping the default Ranger look.`, error);
    });
    return false;
  };
  /**
   * A player on a generic body dressed from the garment library (#1332, #1338 e): the shared wardrobe's merged
   * garments (one mesh per material family, shared by everyone wearing the same look), the body regions they cover
   * hidden, the loadout and headwear on the body's sockets, and the physique on the body's own meshes (the garments'
   * is baked into their merge).
   */
  const dressGarments = (dress: Dress, { sex, classId, drops }: { sex: "male" | "female"; classId: string; drops: readonly number[] }): Posable => {
    const { loadout, headwear, face: chosen } = dress;
    // Everyone but the viewer wears the starter hair (parted, brown), as the native client draws it.
    const hair: Hair = dress.hair ?? { style: "parted", color: "brown" };
    const body = figures.get(sex === "female" ? figureKeys().bodyFemale : figureKeys().bodyMale);
    const wardrobe = set.garments();
    if (!body || !wardrobe) { throw new Error(`The ${sex} body or the garment library has not loaded.`); }
    const model = cloneSkinned(body.gltf.scene);
    if (body.face && chosen) { applyFace(model, body.face, chosen); }
    const shape = dress.physique ? physiqueShape(dress.physique, body.physique.controls) : null;
    const hat = headwear === null ? undefined : headwear;
    const look = wardrobe.dress(model, sex, classId, drops, hat, shape?.build ?? {});
    if (!look) { throw new Error(`The garment library has no look for ${sex} ${classId || "unclassed"}.`); }
    for (const region of look.hidden) {
      const node = model.getObjectByName(THREE.PropertyBinding.sanitizeNodeName(region));
      if (node) { node.visible = false; }
    }
    const headItems = headwear && body.options.headwear.includes(headwear) ? headwearItems(headwear) : [];
    // Held items keep their world size on a body lifted to the player stature (#1370); headwear fits the head.
    const held = 1 / body.physique.stature;
    const worn = [...heldAt(loadoutItems(loadout), held), ...headItems];
    // An equipped hood, helm or cowl (#1338) or the chosen headwear hides the hair, never the beard.
    const hairHidden = look.forcesOff.includes("hair") || worn.some(({ key }) => body.look.hides.get(key)?.includes("hair"));
    // The shared fit catalogue (#1373) names the piece the body draws: a style it lacks was resolved to its default.
    const piece = hairHidden ? null : hairPiece(hair, sex);
    const { colours } = equipmentOf().hairCatalogue;
    const facialTintId = colours[hair.facialColor ?? hair.color] ?? `tint.${hair.color}`;
    const facial = facialPiece(hair);
    // The face detail (#1372), resolved by the shared `units::face` as the native client resolves it.
    const detail = dress.detail ? faceDetailLook(body, dress.detail) : null;
    body.wear(model, worn, piece?.key ?? null, body.look.tints.get(colours[hair.color] ?? `tint.${hair.color}`), {
      tintId: facialTintId, tint: body.look.tints.get(facialTintId),
      beard: facial?.startsWith("beard.") ? facial : null, stubble: facial === "stubble", ageSkin: detail?.ageSkin ?? "base",
    });
    if (detail) { applyFaceDetail(model, detail, body.complexionMap); }
    if (dress.load) { body.carryChores(model, [dress.load], held); }
    // A resident holds its routine's chore item, a Redbrand may sound the signal horn (#904, #952, #1646).
    const chores = residentChores(dress.resident);
    if (chores.length > 0) { body.carryChores(model, chores, held); }
    if (dress.physique) { applyPhysique(model, dress.physique, body.physique); }
    const posable = mixerPosable(model, body.sources, () => { wardrobe.release(look.key); });
    // Both player bodies stand at the one ordinary player stature (#1370).
    posable.scale = body.physique.stature;
    posable.bounds = body.bounds;
    posable.lodChain = body.lodChain();
    return posable;
  };
  /**
   * Whether a player of `sex` and class `classId` (empty: unclassed) can be dressed from the garment library under
   * the headwear `hat` (#1332): the library has every drop's look, and the body and every garment have loaded (the
   * first ask starts them). False without the kit: the player keeps the Ranger figure.
   */
  const garmentsReady = (sex: "male" | "female", classId: string, drops: readonly number[], hat: Headwear | null): boolean => {
    const wardrobe = set.garments();
    const body = sex === "female" ? figureKeys().bodyFemale : figureKeys().bodyMale;
    if (!wardrobe || failedFigures.has(body) || !playerReady(body)) { return false; }
    return wardrobe.ready(sex, classId, drops, hat ?? undefined);
  };
  /**
   * Whether the generic body dressing a player look has nothing left to load (#1459): the body, its class garments
   * under `hat` and its worn and hair pieces (what `update` waits for), or the kit, body or a garment failed or is
   * absent, so the player keeps the Ranger figure. The first ask starts them.
   */
  const dressSettled = (sex: "male" | "female", classId: string, loadout: Loadout, hat: Headwear | null, hair: Hair | null): boolean => {
    const wardrobe = set.garments();
    if (wardrobe === undefined) { return false; }
    const body = sex === "female" ? figureKeys().bodyFemale : figureKeys().bodyMale;
    if (wardrobe === null || failedFigures.has(body)) { return true; }
    if (!playerReady(body)) { return false; }
    const piece = hair ? hairPiece(hair, sex)?.key : undefined;
    return wardrobe.settled(sex, classId, [], hat ?? undefined) &&
      (figures.get(body)?.itemsReady([...lookItems(loadout, hat, hair), ...(piece ? [piece] : [])]) ?? true);
  };
  const lookEntries = (sex: "male" | "female", classId: string, loadout: Loadout, hat: Headwear | null, hair: Hair | null): string[] => {
    const body = sex === "female" ? figureKeys().bodyFemale : figureKeys().bodyMale;
    // The library only once it loaded: asking for it here would start its download earlier.
    const garments = set.peekGarments()?.scenesFor(sex, classId, [], hat ?? undefined) ?? [];
    const piece = hair ? hairPiece(hair, sex)?.key : undefined;
    return [
      `${body}.default`,
      `${body}.base`,
      ...garments.map((scene) => scene.replace("/", ".")),
      ...[...lookItems(loadout, hat, hair), ...(piece ? [piece] : [])].map((key) => `${key}.default`),
    ];
  };
  const instantiate = (dress: Dress): Posable => {
    const { loadout, headwear, hair, face: chosen, resident } = dress;
    // A player's cosmetic morphs (#635, #1370) shape the dressed model, so outfit, plates and hair follow them.
    const shaped = (model: THREE.Object3D): Posable => {
      const male = maleFigure();
      // A carried load (#1077) hangs hidden on the chest until the presenter shows it.
      if (dress.load) { male.carryChores(model, [dress.load]); }
      if (dress.physique) { applyPhysique(model, dress.physique, male.physique); }
      const posable = mixerPosable(model, male.sources);
      if (male.physique.stature !== 1) { posable.scale = male.physique.stature; }
      posable.bounds = male.bounds;
      return posable;
    };
    // A player or a resident (#1646) on a generic body in the garment library.
    if (dress.garments) {
      return dressGarments(dress, dress.garments);
    }
    if (resident === null && dress.figure === figureKeys().female) {
      const female = figures.get(figureKeys().female);
      if (!female) { throw new Error("The female player figure has not loaded."); }
      const knight = dress.outfit ? femaleKnight : null;
      const model = cloneSkinned(knight?.character ?? female.gltf.scene);
      const face = knight?.face ?? female.face;
      if (face && chosen) { applyFace(model, face, chosen); }
      const hooded = female.look.hood.some((name) => model.getObjectByName(THREE.PropertyBinding.sanitizeNodeName(name))) &&
        (headwear === "wayfarer-hood" || headwear === "class" || headwear === null);
      let armoredHead = false;
      for (const piece of knight?.pieces ?? []) {
        if (dress.outfit?.preset !== "class.warden" && !dress.outfit?.replaced.includes(piece.socket)) { continue; }
        if (piece.socket === "head.armor" && headwear !== "class") { continue; }
        const place = female.sockets.get(piece.socket);
        if (!place) { throw new Error(`The female knight has no socket ${piece.socket}.`); }
        attachItem(model, clonePiece(piece), new THREE.Matrix4(), place);
        if (piece.socket === "head.armor") { armoredHead = true; }
      }
      for (const name of female.look.hood) {
        const node = model.getObjectByName(THREE.PropertyBinding.sanitizeNodeName(name));
        if (node) { node.visible = hooded; }
      }
      const headItems = headwear && female.options.headwear.includes(headwear) ? headwearItems(headwear) : [];
      const held = 1 / female.physique.stature;
      const worn = [...heldAt(loadoutItems(loadout), held), ...headItems];
      // This base authors long hair and buns only. Unsupported saved styles remain saved.
      const hairKey = !hooded && !armoredHead && headItems.length === 0 && hair?.style === "long" ? equipmentOf().hair.long ?? null : null;
      female.wear(model, worn, hairKey, hair ? female.look.tints.get(`tint.${hair.color}`) : undefined);
      if (dress.load) { female.carryChores(model, [dress.load], held); }
      if (dress.physique) { applyPhysique(model, dress.physique, female.physique); }
      const posable = mixerPosable(model, female.sources);
      // The player stands at the one ordinary player stature (#1370); female NPCs keep hers.
      posable.scale = female.physique.stature;
      posable.bounds = female.bounds;
      return posable;
    }
    if (dress.outfit !== null) { return shaped(dressOutfit(dress.outfit, dress)); }
    if (resident !== null) {
      const figure = figures.get(dress.figure ?? figureKeys().male);
      const preset = dress.variety !== null ? varied.get(`${resident}#${dress.variety}`) : residents?.get(resident);
      if (!figure || !preset) { throw new Error(`The Ranger bundle has no resident preset ${resident}.`); }
      const model = cloneSkinned(preset.character);
      if (preset.face) { applyFace(model, preset.face, preset.choice); }
      // The painted head skin (#380) before the tone, which multiplies it like the plain skin.
      if (preset.headSkin) { applyHeadSkin(model, preset.headSkin); }
      for (const name of figure.look.hood) {
        const node = model.getObjectByName(THREE.PropertyBinding.sanitizeNodeName(name));
        if (node) { node.visible = false; }
      }
      for (const piece of preset.pieces) {
        const place = figure.sockets.get(piece.socket);
        if (!place) { throw new Error(`The ${figure.character} bundle has no socket ${piece.socket}.`); }
        const clone = clonePiece(piece);
        if (piece.tint) { tintMaterials(clone, piece.materials, piece.tint); }
        // Plates and beards are authored in rest model space: their origin is the socket's.
        attachItem(model, clone, new THREE.Matrix4(), place);
      }
      const worn = [...loadoutItems(loadout), ...(preset.headwear ? [{ key: preset.headwear, socket: "head.armor" }] : [])];
      figure.wear(model, worn, preset.hair, preset.tint);
      // A resident holds its routine's chore item (#904); enemies have no routines, but a Redbrand
      // may sound the signal horn (#952).
      figure.carryChores(model, residentChores(resident));
      if (preset.faction) { tintMaterials(model, preset.faction.materials, preset.faction.color); }
      if (preset.tone) { tintMaterials(model, preset.tone.materials, preset.tone.color); }
      // Age and build keys (#380) after the face: build targets are on everything worn, age
      // targets on the head, brows and beards; each mesh takes the targets it has.
      if (Object.keys(preset.morphs).length > 0) { setMorphs(model, preset.morphs); }
      const posable = mixerPosable(model, figure.sources);
      posable.scale = preset.height;
      // Each figure stands on its own rest bounds, scaled to the collision height.
      posable.bounds = figure.bounds;
      return posable;
    }
    const { gltf, face, look, wear } = maleFigure();
    const model = cloneSkinned(gltf.scene);
    if (face && chosen) { applyFace(model, face, chosen); }
    // The bundle's hood is on by default; any other chosen headwear replaces it.
    const hooded = headwear === null || headwear === "wayfarer-hood";
    // `outfit.hood` also names the class outfits' hoods (#379), absent from the default entry.
    const hoods = look.hood.flatMap((name) => model.getObjectByName(THREE.PropertyBinding.sanitizeNodeName(name)) ?? []);
    if (hoods.length === 0) { throw new Error("The Ranger has none of its outfit.hood nodes."); }
    for (const node of hoods) { node.visible = hooded; }
    const worn = [...loadoutItems(loadout), ...(headwear ? headwearItems(headwear) : [])];
    const hairHidden = hooded || worn.some(({ key }) => look.hides.get(key)?.includes("hair"));
    const hairKey = hair && hair.style !== "bald" && !hairHidden ? equipmentOf().hair[hair.style] ?? null : null;
    wear(model, worn, hairKey, hair ? look.tints.get(`tint.${hair.color}`) : undefined);
    return shaped(model);
  };
  const loadResidentLooks = async (): Promise<boolean> => {
    const wardrobe = await set.loadGarments();
    if (!wardrobe) { return false; }
    const { hair, facialHair } = equipmentOf().hairCatalogue;
    const dressed = await Promise.all(presentationAssets().residents.map(async ({ key, female, loadout }) => {
      const sex = female ? "female" : "male";
      // A guard, villager or bandit may have any hair and beard its body offers, face marks and a painted age.
      const items = [
        ...Object.values(hair).flatMap((row) => (row.entry && row[sex] ? [row.entry] : [])),
        ...Object.values(facialHair).flatMap((piece) => (piece?.startsWith("beard.") ? [piece] : [])),
        HEAD_SKIN_ENTRY, COMPLEXION_ENTRY,
        ...residentChores(key).map((chore) => chore.item),
        ...lookItems((loadout ?? null) as Loadout, null, null),
      ];
      const [garments] = await Promise.all([
        wardrobe.preload(sex, key),
        figure(female ? figureKeys().bodyFemale : figureKeys().bodyMale).then((body) => body.loadItems(items)),
      ]);
      return garments;
    }));
    // A woman playing with the viewer stands in her Ranger figure until she is dressed, so it is at hand as well.
    void figure(figureKeys().female).then((woman) => woman.loadItems()).catch(() => {});
    return dressed.every(Boolean);
  };
  let pending: Promise<void> | null = null;
  /** Every figure's residents (and the male's enemies) with everything they may wear, all or none (#418, #39, #493). */
  const loadResidents = () => {
    pending ??= (async () => {
      const all = await Promise.all(rangerFigureKeys().map(figure));
      await Promise.all(all.map((each) => each.loadItems()));
      const looks = await Promise.all(all.map((each) =>
        residentLooks(each.appearance, each.look, each.scene, (id) => id.startsWith("resident.") || id.startsWith("enemy."))));
      residents = new Map(looks.flatMap((map) => [...map]));
    })();
    return pending;
  };
  /** Varied residents' looks (#380) by `<preset>#<seed>`: a look, or null while building or after failing. */
  const varied = new Map<string, ResidentLook | null>();
  const variedReady = (preset: string, seed: number, character: string): boolean => {
    const id = `${preset}#${seed}`;
    if (varied.has(id)) { return varied.get(id) !== null; }
    varied.set(id, null);
    void (async () => {
      const figure = figures.get(character);
      if (!figure) { throw new Error(`The Ranger figure ${character} has not loaded.`); }
      const own = varyPreset(figure.appearance, preset, seed);
      const looks = await residentLooks({ ...(figure.appearance as object), presets: [{ ...(own as object), id }] }, figure.look, figure.scene);
      const loaded = looks.get(id);
      if (!loaded) { throw new Error(`The ${character} bundle has no resident preset ${preset}.`); }
      varied.set(id, loaded);
    })().catch((error: unknown) => {
      console.warn(`The varied look ${id} failed to load; keeping the ${preset} preset.`, error);
    });
    return false;
  };
  // The figures share their clips' names and lengths; the male's strike timings once he has loaded.
  const clips = new Map(lead.sources.durations());
  const itemsReady = (character: string, wanted: readonly string[]): boolean =>
    playerReady(character) && (figures.get(character)?.itemsReady(wanted) ?? false);
  return { clips, descriptor: lead.descriptor, get motions() { return figures.get(figureKeys().male)?.motions ?? lead.motions; }, worldReady, itemsReady,
    instantiate, loadResidentLooks, loadResidents, outfitReady, variedReady, face: lead.face, playerReady, knightReady, garmentsReady, dressSettled, lookEntries,
    playerFailed: (character) => failedFigures.has(character),
    playerOptions: (character) => figures.get(character)?.options,
    playerFace: (character) => figures.get(character)?.face,
    physiqueSupport: (character) => figures.get(character)?.physique.supported ?? [], ...lead.bounds };
}

/** The drop armour outfit's plates by socket (#379), from the bundle's outfit the shared `DROP_ARMOR_OUTFIT` names. */
async function dropPieces(appearance: unknown, load: (key: string, variant: string) => Promise<THREE.Object3D>): Promise<Map<string, THREE.Object3D>> {
  const outfits = (appearance as { outfits?: OutfitValue[] }).outfits ?? [];
  const { dropArmorOutfit } = equipmentOf();
  const armor = outfits.find((outfit) => outfit.id === dropArmorOutfit)?.armor;
  if (!armor || typeof armor.entry !== "string") { throw new Error(`The Ranger bundle has no ${dropArmorOutfit} armour.`); }
  const scene = await load(armor.entry, "default");
  const pieces = new Map<string, THREE.Object3D>();
  for (const piece of armor.pieces ?? []) {
    if (typeof piece.node !== "string" || typeof piece.socket !== "string") { continue; }
    const node = scene.getObjectByName(THREE.PropertyBinding.sanitizeNodeName(piece.node));
    if (!node) { throw new Error(`The Ranger bundle's ${armor.entry} has no node ${piece.node}.`); }
    pieces.set(piece.socket, node);
  }
  return pieces;
}

/**
 * One appearance preset resolved against the bundle: a resident's (#418) or a class starter
 * outfit's (#379) outfit model and what it wears.
 */
type ResidentLook = {
  /** The outfit variant for the preset's skin. */
  character: THREE.Object3D;
  face: FaceLook | null;
  choice: FaceChoice;
  /** Armour plates and beards on their sockets, beards tinted like the hair. */
  pieces: ResidentPiece[];
  headwear: string | null;
  hair: string | null;
  tint: readonly [number, number, number] | undefined;
  /** The outfit's faction materials in the preset's colour (linear). */
  faction: { materials: readonly string[]; color: readonly [number, number, number] } | null;
  /** The outfit's `classTrim` materials in the class colour (linear, #379). */
  trim: { materials: readonly string[]; color: readonly [number, number, number] } | null;
  /** The glTF nodes of the outfit's own hood garment, if it has one (#379). */
  hood: readonly string[];
  /** The age and build morph weights (asset-tooling #380), set on every mesh carrying the target. */
  morphs: Readonly<Record<string, number>>;
  /** The root scale factor of the preset's height (#380). */
  height: number;
  /** The Light skin's skin materials in the preset's tone (linear, #380). */
  tone: { materials: readonly string[]; color: readonly [number, number, number] } | null;
  /** The painted head skin (#380) the head material wears: its age's and stubble's, or null. */
  headSkin: HeadSkin | null;
};

/** A painted head skin: the character's head material and the `skin.head` material whose maps it takes. */
type HeadSkin = { material: string; skin: THREE.MeshStandardMaterial };

type PresetValue = {
  id?: unknown; outfit?: unknown; skin?: unknown; hair?: unknown; tint?: unknown; headwear?: unknown;
  facialHair?: unknown; face?: unknown; hiddenArmor?: unknown; faction?: unknown;
  /** A varied look's `ages`/`builds`/`skinTones` option ids, height and stubble (asset-tooling #380). */
  age?: unknown; build?: unknown; tone?: unknown; height?: unknown; stubble?: unknown;
};
type OptionList = { default?: unknown; options?: { id?: unknown; morphs?: unknown; skin?: unknown }[] };
type HeadSkinsValue = {
  entry?: unknown; material?: unknown; stubbleShades?: Record<string, unknown>;
  textures?: { skin?: unknown; age?: unknown; stubble?: unknown; material?: unknown }[];
};
type VarietyValue = {
  /** The figure entry's key (`humanoid.ranger.male`, …) the outfit variants belong to. */
  character?: unknown;
  presets?: PresetValue[]; outfits?: OutfitValue[]; facialHair?: FacialHairValue;
  tints?: { id?: unknown }[]; face?: { features?: { id?: unknown; options?: { id?: unknown }[] }[] };
  ages?: OptionList; builds?: OptionList; heights?: { min?: unknown; max?: unknown };
  skinTones?: { skin?: unknown; materials?: unknown; tones?: { id?: unknown; baseColorFactor?: unknown }[] };
  headSkins?: HeadSkinsValue;
};

/**
 * The `headSkins` texture (#380) `preset` wears: for its skin, its age's painted skin and, when it
 * shows stubble, its hair tint's stubble shade. Null for the authored skin or a bundle without
 * head skins.
 */
async function headSkinOf(value: VarietyValue, preset: PresetValue,
  load: (key: string, variant: string) => Promise<THREE.Object3D>): Promise<HeadSkin | null> {
  const skins = value.headSkins;
  if (!skins || typeof skins.entry !== "string" || typeof skins.material !== "string") { return null; }
  const age = value.ages?.options?.find((option) => option.id === preset.age)?.skin;
  const ageSkin = typeof age === "string" ? age : "base";
  const shade = preset.stubble === true && typeof preset.tint === "string" ? skins.stubbleShades?.[preset.tint] : undefined;
  const painted = skins.textures?.find((texture) => texture.skin === preset.skin && texture.age === ageSkin
    && texture.stubble === (typeof shade === "string" ? shade : undefined))?.material;
  if (typeof painted !== "string") { return null; }
  let skin = null as THREE.MeshStandardMaterial | null;
  (await load(skins.entry, "default")).traverse((child) => {
    if (child instanceof THREE.Mesh && child.material instanceof THREE.MeshStandardMaterial && child.material.name === painted) { skin = child.material; }
  });
  if (!skin) { throw new Error(`The Ranger bundle's ${skins.entry} has no material ${painted}.`); }
  return { material: skins.material, skin };
}

/** Gives `model`'s head material its own copy wearing the painted skin's colour and normal maps. */
function applyHeadSkin(model: THREE.Object3D, { material, skin }: HeadSkin): void {
  model.traverse((child) => {
    if (!(child instanceof THREE.Mesh)) { return; }
    const swap = (own: THREE.Material): THREE.Material => {
      if (own.name !== material || !(own instanceof THREE.MeshStandardMaterial)) { return own; }
      const copy = own.clone();
      copy.map = skin.map;
      copy.normalMap = skin.normalMap;
      copy.needsUpdate = true;
      return copy;
    };
    child.material = Array.isArray(child.material) ? child.material.map(swap) : swap(child.material);
  });
}

/** The hair entries the appearance offers in the shared tintable hair variant: the bundle's records list `textures`, the hair kit's `variants`. */
function tintableHair(appearance: unknown): string[] {
  const variant = equipmentOf().hairVariant;
  const hair = (appearance as { hair?: { entry?: unknown; textures?: { variant?: unknown }[]; variants?: unknown[] }[] }).hair ?? [];
  return hair.flatMap((style) => (typeof style.entry === "string" && (style.textures?.some((texture) => texture.variant === variant) || style.variants?.includes(variant)) ? [style.entry] : []));
}

/** Sets the `morphs` weights on every mesh of `model` (and its attached items) carrying the target. */
function setMorphs(model: THREE.Object3D, morphs: Readonly<Record<string, number>>): void {
  model.traverse((child) => {
    if (!(child instanceof THREE.Mesh) || !child.morphTargetInfluences || !child.morphTargetDictionary) { return; }
    for (const [target, weight] of Object.entries(morphs)) {
      const index = child.morphTargetDictionary[target];
      if (index !== undefined) { child.morphTargetInfluences[index] = weight; }
    }
  });
}

/** One plate or beard a resident wears. `whole` is a kit piece's whole skinned scene, cloned with its joints. */
type ResidentPiece = {
  node: THREE.Object3D; socket: string; beard: boolean; materials: readonly string[];
  tint: readonly [number, number, number] | null; whole?: boolean;
};
const clonePiece = (piece: ResidentPiece): THREE.Object3D => (piece.whole ? cloneSkinned(piece.node) : piece.node.clone());

type OutfitValue = {
  id?: unknown; skins?: { id?: unknown; entry?: unknown; variant?: unknown }[];
  armor?: { entry?: unknown; pieces?: { node?: unknown; socket?: unknown }[] };
  faction?: { materials?: unknown };
  classTrim?: { materials?: unknown };
  garments?: { id?: unknown; nodes?: unknown }[];
  hood?: unknown;
};
type FacialHairValue = {
  entry?: unknown; options?: { id?: unknown; entry?: unknown; node?: unknown; socket?: unknown; tintMaterials?: unknown }[];
  tints?: { id?: unknown; baseColorFactor?: unknown }[];
};

/**
 * Resolves the `humanoid-appearance.presets` entries `select` picks (#418, #379): the outfit
 * variant of its skin (`outfits[].skins`), the outfit's armour plates less `hiddenArmor`, the
 * chosen beards in the matching `facialHair.tints` colour, headwear, hair and tint, face, faction
 * colour, and a class outfit's `classTrim` in the class colour and its own hood. `load` loads
 * each entry once.
 */
export async function residentLooks(appearance: unknown, look: Pick<HeadLook, "tints">,
  load: (key: string, variant: string) => Promise<THREE.Object3D>,
  select: (id: string) => boolean = () => true): Promise<Map<string, ResidentLook>> {
  const value = appearance as VarietyValue;
  const strings = (list: unknown): string[] => (Array.isArray(list) && list.every((item) => typeof item === "string") ? list : []);
  const rgb = (c: unknown): [number, number, number] | null =>
    (Array.isArray(c) && c.length >= 3 ? [Number(c[0]), Number(c[1]), Number(c[2])] : null);
  const scene = load;
  const node = async (key: string, name: string) => {
    // GLTFLoader drops the dots of `knight.breastplate` from node names.
    const found = (await scene(key, "default")).getObjectByName(THREE.PropertyBinding.sanitizeNodeName(name));
    if (!found) { throw new Error(`The Ranger bundle's ${key} has no node ${name}.`); }
    return found;
  };
  const looks = new Map<string, ResidentLook>();
  for (const preset of value.presets ?? []) {
    if (typeof preset.id !== "string" || !select(preset.id)) { continue; }
    const outfit = value.outfits?.find((candidate) => candidate.id === preset.outfit);
    const skin = outfit?.skins?.find((candidate) => candidate.id === preset.skin);
    const variant = skin?.variant;
    if (!outfit || typeof variant !== "string") {
      throw new Error(`The resident preset ${preset.id} names no outfit variant for its skin.`);
    }
    // A faction kit's outfit (#675) names the kit entry its figures are drawn from.
    const character = await scene(typeof skin?.entry === "string" ? skin.entry : String(value.character), variant);
    const hidden = strings(preset.hiddenArmor);
    const pieces: ResidentLook["pieces"] = [];
    const armor = outfit.armor;
    if (armor && typeof armor.entry === "string") {
      for (const piece of armor.pieces ?? []) {
        if (typeof piece.node !== "string" || typeof piece.socket !== "string" || hidden.includes(piece.node)) { continue; }
        pieces.push({ node: await node(armor.entry, piece.node), socket: piece.socket, beard: false, materials: [], tint: null });
      }
    }
    const tintId = typeof preset.tint === "string" ? preset.tint : null;
    const facialHair = value.facialHair;
    const beardTint = rgb(facialHair?.tints?.find((tint) => tint.id === tintId)?.baseColorFactor);
    for (const id of strings(preset.facialHair)) {
      const option = facialHair?.options?.find((candidate) => candidate.id === id);
      // A hair kit beard is its own entry, one skinned scene; the bundle's share one entry's nodes.
      const whole = typeof option?.entry === "string" ? await scene(option.entry, "default") : null;
      const found = whole ?? (typeof facialHair?.entry === "string" && typeof option?.node === "string" ? await node(facialHair.entry, option.node) : null);
      if (!found || typeof option?.socket !== "string") {
        throw new Error(`The resident preset ${preset.id} names an unknown beard ${id}.`);
      }
      pieces.push({ node: found, socket: option.socket, beard: true, materials: strings(option.tintMaterials), tint: beardTint, whole: whole !== null });
    }
    const factionColor = rgb(preset.faction);
    const factionMaterials = strings(outfit.faction?.materials);
    const trimMaterials = strings(outfit.classTrim?.materials);
    const trimColor = equipmentOf().classTrim[preset.id] ?? null;
    const hood = outfit.garments?.find((garment) => garment.id === outfit.hood);
    const morphsOf = (list: OptionList | undefined, option: unknown): Record<string, number> => {
      const morphs = list?.options?.find((candidate) => candidate.id === option)?.morphs;
      return Object.fromEntries(Object.entries((morphs ?? {}) as Record<string, unknown>).map(([target, weight]) => [target, Number(weight)]));
    };
    const toneColor = preset.skin === value.skinTones?.skin
      ? rgb(value.skinTones?.tones?.find((tone) => tone.id === preset.tone)?.baseColorFactor) : null;
    const toneMaterials = strings(value.skinTones?.materials);
    const headSkin = await headSkinOf(value, preset, scene);
    looks.set(preset.id, {
      headSkin,
      morphs: { ...morphsOf(value.ages, preset.age), ...morphsOf(value.builds, preset.build) },
      height: typeof preset.height === "number" && Number.isFinite(preset.height) ? preset.height : 1,
      tone: toneColor && toneMaterials.length > 0 ? { materials: toneMaterials, color: toneColor } : null,
      character,
      face: faceLookOf(appearance, variant, character),
      choice: Object.fromEntries(Object.entries((preset.face ?? {}) as Record<string, unknown>).map(([feature, option]) => [feature, String(option)])),
      pieces,
      headwear: typeof preset.headwear === "string" ? preset.headwear : null,
      hair: typeof preset.hair === "string" ? preset.hair : null,
      tint: tintId ? look.tints.get(tintId) : undefined,
      faction: factionColor && factionMaterials.length > 0 ? { materials: factionMaterials, color: factionColor } : null,
      trim: trimColor && trimMaterials.length > 0 ? { materials: trimMaterials, color: trimColor } : null,
      hood: strings(hood?.nodes),
    });
  }
  return looks;
}

export class QuaterniusUnits {
  readonly #loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
  readonly #textures = new KTX2Loader().setTranscoderPath(`${import.meta.env.BASE_URL}basis/`);
  /** The world bundles' transcoder (`ktx2Loader`), apart from the figures' (#1459). */
  readonly #worldTextures = new KTX2Loader().setTranscoderPath(`${import.meta.env.BASE_URL}basis/`);
  /**
   * The equipment release's items by key, through the figures' own loader (#1910): what the fresh fighters' drawer
   * places on the zone's weapon lines. Ask only once the renderer is configured, as for a figure.
   */
  readonly equipment: EquipmentSource = equipmentSource(this.#loader);
  readonly #rest: RestClip;
  readonly #assets = new Map<QuaterniusKind, Asset | "loading" | "failed">();
  readonly #settled = new Map<QuaterniusKind, Promise<boolean>>();
  /** The monsters' coarser levels of detail (#1704) by `kind/variant`. */
  readonly #levels = new Map<string, Asset | "loading" | "failed">();
  readonly #instances = new Map<string, Instance>();
  /**
   * The figures of units that left, by unit, longest gone first: off the drawn roots, whole for the unit's return. Units
   * at the edge of what a client is told of come and go all the time, and making a figure again clones, dresses and
   * merges it in one task.
   */
  readonly #kept = new Map<string, Instance>();
  /** Only suppress the capsule drawing once a compatible model actually took this sample. */
  readonly fitted = new Set<FightLines>();
  /**
   * Materials of dropped units, disposed two updates later (#855): a changed look's new figure draws with the same
   * shaders, and while the old materials still hold them three reuses their linked programs instead of deleting and
   * linking them again on the main thread (40–50 ms a hair, face or colour change in the creator).
   */
  #retired: { materials: THREE.Material[]; update: number }[] = [];
  #updates = 0;
  /** New figures the last `update` left for a later call, past its budget (#580: Enter World makes them in steps). */
  #deferred = 0;
  get deferredFigures(): number { return this.#deferred; }
  readonly #loaded: LoadedModel[] = [];
  #rootsChanged = false;
  #rootsRevision = 0;
  #residents: Promise<boolean> | null = null;
  /** Whether the residents' presets on the Ranger figures loaded, which only a page without their library looks does. */
  #residentsLoaded = false;
  /** The picker's selection (#979): its figure and look load before any optional art. */
  #player: PlayerSelection = { figure: figureKeys().male, keys: () => [] };
  #figures: RangerFigures | null = null;

  /** `loaded` hands over models already loaded, by kind: stand-in figures for the `unit-pose-frame` work check. */
  constructor(rest: RestClip, loaded: Iterable<[QuaterniusKind, LoadedAsset]> = []) {
    this.#rest = rest;
    for (const [kind, asset] of loaded) { this.#assets.set(kind, asset); }
  }

  /** The Ranger figures, started on first ask: a selection starts its figure at once (#979). */
  #rangerFigures(): RangerFigures {
    this.#figures ??= rangerFigures(this.#loader, () => this.#rest("Ranger"));
    return this.#figures;
  }

  configureRenderer(renderer: ThreeSceneRenderer): void {
    renderer.configureTextureLoader(this.#textures);
    renderer.configureTextureLoader(this.#worldTextures);
    this.#loader.setKTX2Loader(this.#textures);
  }

  /**
   * The KTX2 transcoder `configureRenderer` set up for the other KTX2 bundles (kits, props, the terrain). It is not the
   * figures' own (#1459): its workers' queue holds hundreds of the world's textures, which a character selected while
   * they load must not wait behind.
   */
  get ktx2Loader(): KTX2Loader {
    return this.#worldTextures;
  }

  /**
   * `kind`'s coarser level of detail `level` (#1704, `presentationAssets().lodVariants`), started on first ask; null for
   * the finest level, and until the level has loaded or when it failed.
   */
  #level(kind: Exclude<QuaterniusKind, "Ranger">, level: number): Asset | null {
    const variant = level > 0 ? presentationAssets().lodVariants[level] : undefined;
    if (!variant) { return null; }
    const key = `${kind}/${variant}`;
    const state = this.#levels.get(key);
    if (state === undefined) {
      this.#levels.set(key, "loading");
      void loadAnimal(this.#loader, kind, this.#rest(kind), variant).then(
        (asset) => { this.#levels.set(key, asset); },
        (error: unknown) => {
          console.warn(`Unit model ${key} failed to load; its finest level stands in.`, error);
          this.#levels.set(key, "failed");
        },
      );
      return null;
    }
    return typeof state === "object" ? state : null;
  }

  /** Starts loading `kind`; true once it can be drawn. */
  ready(kind: QuaterniusKind): boolean {
    const state = this.#assets.get(kind);
    if (state === undefined) {
      this.#assets.set(kind, "loading");
      this.#settled.set(kind, (kind === "Ranger" ? loadRanger(this.#rangerFigures(), () => this.#player) : loadAnimal(this.#loader, kind, this.#rest(kind))).then(
        (asset) => {
          this.#assets.set(kind, asset);
          this.#loaded.push([kind, [...asset.clips], asset.descriptor ?? null]);
          // Each figure brings the shared clip names. Its own look can draw while other figures and equipment stream.
          if (asset.worldReady) {
            void asset.worldReady.catch((error: unknown) => {
              console.warn("The world Ranger bundle could not finish loading (scripts/fetch-bundles.sh).", error);
            });
          }
          return true;
        },
        (error: unknown) => {
          console.warn(`Unit model ${kind} failed to load; check the unit bundles (scripts/fetch-bundles.sh).`, error);
          this.#assets.set(kind, "failed");
          return false;
        },
      ));
      return false;
    }
    return typeof state === "object";
  }

  /** Starts loading `kind`; whether it is still loading, drawable or failed for good. */
  status(kind: QuaterniusKind): "loading" | "ready" | "failed" {
    if (this.ready(kind)) { return "ready"; }
    return this.#assets.get(kind) === "failed" ? "failed" : "loading";
  }

  /** Whether the Ranger can be drawn in class starter outfit `preset` (#379); starts loading it. */
  outfitReady(preset: string): boolean {
    const ranger = this.#assets.get("Ranger");
    return typeof ranger === "object" && (ranger.outfitReady?.(preset) ?? true);
  }

  /** Starts loading `kind` and settles once it is drawable (true) or failed (false). */
  preload(kind: QuaterniusKind): Promise<boolean> {
    this.ready(kind);
    return this.#settled.get(kind) ?? Promise.resolve(true);
  }

  /**
   * Settles once the world's Rangers can be drawn (#979): for the Ranger, the male and everything
   * they may wear, after the selected look; any other kind as {@link preload}. True once drawable.
   */
  preloadWorld(kind: QuaterniusKind): Promise<boolean> {
    return this.preload(kind).then(async (ready) => {
      const asset = this.#assets.get(kind);
      if (!ready || typeof asset !== "object" || !asset.worldReady) { return ready; }
      return asset.worldReady.then(() => true, () => false);
    });
  }

  /**
   * Loads what the residents and humanoid enemies are drawn in, after the Ranger: their garment library looks (#1646).
   * Only when those cannot be had do their presets on the Ranger figures (#418) load in their place, about 20 MB that no
   * other page draws. Settles true once every resident can be drawn, false when both failed (those residents stay hidden).
   */
  preloadResidents(): Promise<boolean> {
    this.#residents ??= this.preload("Ranger").then(async (ready) => {
      const asset = this.#assets.get("Ranger");
      if (!ready || typeof asset !== "object" || !asset.loadResidents) { return false; }
      const dressed = await asset.loadResidentLooks?.().catch((error: unknown) => {
        console.warn("The residents' garment library looks failed to load; they wear their presets.", error);
        return false;
      });
      if (dressed) { return true; }
      await asset.loadResidents();
      await asset.worldReady;
      this.#residentsLoaded = true;
      return true;
    }).catch((error: unknown) => {
      console.warn("The residents' looks failed to load; check the character bundles (scripts/fetch-bundles.sh).", error);
      return false;
    });
    return this.#residents;
  }

  /** Whether the residents are drawable: on the bodies from the garment library (#1646), or in their presets. */
  residentsLoaded(): boolean {
    return this.#residentsLoaded || Boolean(this.#figures?.garments());
  }

  /** Models that finished loading since the last call, with their clip lengths. */
  drainLoaded(): LoadedModel[] {
    return this.#loaded.splice(0);
  }

  /** Poses every requested unit and drops the instances of units not requested. */
  /**
   * The face features the loaded Ranger supports (#411): undefined while it loads, null when it
   * failed or carries no face morphs.
   */
  faceFeatures(sex: "male" | "female" = "male"): readonly FaceFeature[] | null | undefined {
    const asset = this.#assets.get("Ranger");
    if (asset === undefined || asset === "loading") { return undefined; }
    if (asset === "failed") { return null; }
    const face = asset.playerFace?.(sex === "female" ? figureKeys().female : figureKeys().male);
    return face === undefined ? undefined : face?.features ?? null;
  }

  /**
   * The character picker's selection (#979): the figure of `sex` and the items its look wears load
   * first, before the other figure and optional art. A later selection takes over at once; loads
   * already started finish and stay loaded.
   */
  selectPlayer(sex: "male" | "female", loadout: Loadout = null, headwear: Headwear | null = null, hair: Hair | null = null): void {
    this.#player = { figure: sex === "female" ? figureKeys().female : figureKeys().male, keys: () => lookItems(loadout, headwear, hair) };
    if (!this.#assets.has("Ranger")) { return; }
    this.#rangerFigures().playerReady(this.#player.figure);
    const asset = this.#assets.get("Ranger");
    if (typeof asset === "object") { asset.itemsReady?.(this.#player.figure, this.#player.keys()); }
  }

  /** Whether the selected player look can be drawn (#979): its figure and what it wears; starts loading them. */
  playerLookReady(sex: "male" | "female", loadout: Loadout, headwear: Headwear | null, hair: Hair | null): boolean {
    this.selectPlayer(sex, loadout, headwear, hair);
    if (this.playerStatus(sex) !== "ready") { return false; }
    const asset = this.#assets.get("Ranger");
    return typeof asset === "object" && (asset.itemsReady?.(this.#player.figure, this.#player.keys()) ?? true);
  }

  /**
   * What of the selected player look still loads (#1459): `figure` while its figure and worn items do (the stage then
   * cannot show it), `dress` while the generic body, class garments and hair piece that dress it do, null once all have;
   * starts loading them. A failed or absent piece counts as loaded. Null before the Ranger has started. Meanwhile the
   * selection screen's background art waits, so the look on the stage owns the downloads and the texture decoder
   * whichever character was selected first.
   */
  playerLookLoad(sex: "male" | "female", classId: string | null, loadout: Loadout, headwear: Headwear | null, hair: Hair | null): "figure" | "dress" | null {
    if (!this.#assets.has("Ranger")) { return null; }
    const status = this.playerStatus(sex);
    if (status === "failed") { return null; }
    if (status !== "ready" || !this.playerLookReady(sex, loadout, headwear, hair)) { return "figure"; }
    const asset = this.#assets.get("Ranger");
    return typeof asset === "object" && !(asset.dressSettled?.(sex, classId ?? "", loadout, headwear, hair) ?? true) ? "dress" : null;
  }

  /** The entries a player look loads (#1810's load plan), empty before the Ranger asset is drawable. */
  playerLookEntries(sex: "male" | "female", classId: string | null, loadout: Loadout, headwear: Headwear | null, hair: Hair | null): string[] {
    const asset = this.#assets.get("Ranger");
    return typeof asset === "object" ? asset.lookEntries?.(sex, classId ?? "", loadout, headwear, hair) ?? [] : [];
  }

  /** Player-base loading shares the resident figure loader, including its real failure. */
  playerStatus(sex: "male" | "female"): "loading" | "ready" | "failed" {
    const figure = sex === "female" ? figureKeys().female : figureKeys().male;
    // Before the Ranger starts, the asked figure leads it; while it loads, the asked figure starts too (#979).
    if (!this.#assets.has("Ranger")) { this.#player = { ...this.#player, figure }; }
    const status = this.status("Ranger");
    if (status === "loading") { this.#rangerFigures().playerReady(figure); }
    const asset = this.#assets.get("Ranger");
    if (status !== "ready" || typeof asset !== "object") { return status; }
    if (asset.playerFailed?.(figure)) { return "failed"; }
    return asset.playerReady?.(figure) ? "ready" : "loading";
  }

  /** Wear options come from entries actually loaded for this figure. */
  playerOutfitReady(preset: string, sex: "male" | "female"): boolean {
    if (sex === "male") { return this.outfitReady(preset); }
    const asset = this.#assets.get("Ranger");
    if (typeof asset !== "object") { return false; }
    if (preset !== "class.warden" || !asset.playerOptions?.(figureKeys().female)?.knight) { return true; }
    return asset.knightReady?.() ?? false;
  }

  /** Wear options come from entries actually loaded for this figure. */
  appearanceOptions(sex: "male" | "female"): PlayerAppearanceOptions | undefined {
    const asset = this.#assets.get("Ranger");
    if (typeof asset !== "object") { return undefined; }
    const ranger = asset.playerOptions?.(sex === "female" ? figureKeys().female : figureKeys().male);
    // Players are drawn on the generic bodies (#1332): once one has loaded, its fitted hair and facial hair (#1373).
    const body = asset.playerOptions?.(sex === "female" ? figureKeys().bodyFemale : figureKeys().bodyMale);
    return ranger && body ? { ...ranger, hair: body.hair, facialHair: body.facialHair, face: body.face, random: body.random } : ranger ?? body;
  }

  /** The actually loaded player base's supported sliders; none while loading or after failure. */
  physiqueControls(sex: "male" | "female"): readonly string[] {
    const asset = this.#assets.get("Ranger");
    return typeof asset === "object" ? asset.physiqueSupport?.(sex === "female" ? figureKeys().female : figureKeys().male) ?? [] : [];
  }

  /**
   * Poses every imported unit, and returns where each caster's spell starts in the world: its `channel`
   * point on the posed hand (#612), for {@link SharedUnits.setChannelOrigins}. New figures are made until
   * `createBudgetMs` has passed in this call (#1919: units streaming in made 150–360 ms frames); the rest wait.
   */
  update(units: readonly ImportedRequest[], viewer: { headwear: Headwear; hair: Hair; face: FaceChoice; physique?: PhysiqueLook | null; sex?: "male" | "female"; detail?: FaceDetailSave | null },
    createBudgetMs = Infinity): { entity: EntityRef; point: [number, number, number] }[] {
    const started = performance.now();
    let created = 0;
    this.#deferred = 0;
    this.fitted.clear();
    this.#updates += 1;
    this.#disposeRetired(this.#updates - 2);
    const seen = new Set<string>();
    const origins: { entity: EntityRef; point: [number, number, number] }[] = [];
    for (const unit of units) {
      const finest = this.#assets.get(unit.kind);
      if (typeof finest !== "object") { continue; }
      // A monster's coarser level (#1704) once it has loaded; its finest until then.
      const coarser = unit.kind === "Ranger" ? null : this.#level(unit.kind, unit.level ?? 0);
      const asset = coarser ?? finest;
      const level = coarser ? unit.level ?? 0 : 0;
      let instance = this.#instances.get(unit.id);
      // Every player wears their own look from the shared resolver (#1371); the selection preview, which has none,
      // the page's look. Only the viewer wears its chosen headwear.
      const own = unit.headwear && unit.kind === "Ranger";
      // A resident wears its own look from the shared resolver too (#1646).
      const look = unit.kind !== "Ranger" ? null
        : unit.look ?? (own && !unit.resident ? { sex: viewer.sex ?? "male", hair: viewer.hair, face: viewer.face, physique: viewer.physique ?? null, detail: viewer.detail ?? null } : null);
      const playerFigure = look?.sex === "female" ? figureKeys().female : figureKeys().male;
      if (unit.kind === "Ranger" && !unit.resident && asset.playerReady?.(playerFigure) === false) { continue; }
      const resident = unit.kind === "Ranger" && this.#residentsLoaded ? unit.resident : null;
      // Until its preset loads, a player keeps the bundle's default look.
      let outfit: ClassOutfit | null = null;
      if (unit.kind === "Ranger" && unit.outfit) {
        if (playerFigure === figureKeys().male && asset.outfitReady?.(unit.outfit.preset)) { outfit = unit.outfit; }
        if (playerFigure === figureKeys().female && (unit.outfit.preset === "class.warden" || unit.outfit.replaced.length > 0) && asset.knightReady?.()) {
          outfit = unit.outfit;
        }
      }
      // Every player wears their class outfit and equipped drops from the garment library on a generic body once it
      // has loaded (#1332, #1338 f); until then, or without the kit, the Ranger figure in its class outfit.
      const sex = playerFigure === figureKeys().female ? "female" : "male";
      // A resident wears its own outfit (#1646), a player its class's.
      const classId = unit.resident ? unit.wearer ?? "" : unit.outfit?.preset.startsWith("class.") ? unit.outfit.preset.slice("class.".length) : "";
      const drops = unit.outfit?.drops ?? [];
      const garments = unit.kind === "Ranger" && (!unit.resident || (unit.wearer !== null && look !== null)) &&
        asset.garmentsReady?.(sex, classId, drops, own ? viewer.headwear : null) ? { sex, classId, drops } as const : null;
      // A resident dressed from the library never waits for the Ranger figures' presets.
      if (unit.kind === "Ranger" && unit.resident && !garments && !this.#residentsLoaded) { continue; }
      const dress: Dress = {
        ...(unit.fightLines ? { fight: true } : {}),
        loadout: unit.fightLines ? null : unit.loadout, headwear: own ? viewer.headwear : null, hair: look?.hair ?? null,
        face: look?.face ?? null, physique: look?.physique ?? null, detail: look?.detail ?? null, resident: garments ? unit.resident : resident,
        figure: garments ? (sex === "female" ? figureKeys().bodyFemale : figureKeys().bodyMale) : resident !== null ? unit.figure : playerFigure,
        outfit: garments ? null : outfit, garments,
        // Until a guard's own look has built, he wears the plain preset.
        variety: !garments && resident !== null && unit.variety !== null && asset.variedReady?.(resident, unit.variety, unit.figure ?? figureKeys().male) ? unit.variety : null,
        // A player's carried load (#1077): lifting or setting it down redresses the figure with its holder.
        load: unit.kind === "Ranger" && !unit.resident && unit.chore?.item.startsWith("equipment.load.") ? unit.chore : null,
        level,
      };
      const key = dressKey(dress);
      instance ??= this.#takeKept(unit.id, unit.kind, key);
      const changed = !instance || instance.kind !== unit.kind || instance.dress !== key;
      if (changed && unit.kind === "Ranger" && asset.itemsReady &&
        !asset.itemsReady(dress.figure ?? figureKeys().male, [...lookItems(dress.loadout, dress.headwear, dress.hair), ...detailItems(dress.detail),
          // A body draws its default piece for a style it lacks (#1373): that piece must have loaded too (#1374).
          ...(dress.garments && dress.hair ? [hairPiece(dress.hair, dress.garments.sex)?.key] : []).filter((key): key is string => key !== undefined),
          ...(dress.load ? [dress.load.item] : []),
          // A resident on a body carries its chore items on the body's sockets (#1646).
          ...(dress.garments ? residentChores(dress.resident).map((chore) => chore.item) : [])])) {
        // Its figure or worn items still load (#979): the previous look stays until they have.
        if (unit.id === "selection-preview" && instance && instance.kind === unit.kind) {
          seen.add(unit.id);
          this.#pose(instance, asset, unit);
        }
        continue;
      }
      // A new figure past this frame's budget waits for a later frame, drawn not at all until then (#1919); the
      // viewer's own never waits, and each frame makes at least one.
      if (!instance && created > 0 && !own && performance.now() - started > createBudgetMs) {
        this.#deferred += 1;
        continue;
      }
      if (instance && changed) {
        this.#drop(unit.id, instance);
        instance = undefined;
      }
      seen.add(unit.id);
      if (!instance) {
        instance = this.#create(unit, dress, asset);
        created += 1;
      }
      this.#pose(instance, asset, unit);
      const hand = unit.channel && jointOf(instance.posable.model, instance.joints, unit.channel.joint);
      if (unit.channel && hand) {
        hand.updateWorldMatrix(true, false);
        const [x, y, z] = unit.channel.point;
        channelPoint.set(x, y, z).applyMatrix4(hand.matrixWorld);
        origins.push({ entity: unit.entity, point: [channelPoint.x, channelPoint.y, channelPoint.z] });
      }
    }
    for (const [id, instance] of this.#instances) {
      if (!seen.has(id) && !this.#keepDuring?.has(id)) { this.#keep(id, instance); }
    }
    return origins;
  }

  #create(unit: ImportedRequest, dress: Dress, asset: Asset): Instance {
    const posable = asset.instantiate(dress);
    const { model } = posable;
    // One draw per material class rather than per mesh (#615); throwables, chore items and the bolt show and hide, so stay apart.
    const held = heldItems.get(model) ?? null;
    // The body's surface at rest, before the unit is first posed, and the items worn on it seated (#1718 slice 2b).
    seatWorn(model, held);
    const toggled = new Set<THREE.Object3D>(held?.items.filter((item) => item.toggles).map((item) => item.holder));
    // The garment library's family meshes (#1332) are merged already, shared between units and drawn with their texture arrays.
    const garments = model.children.filter((child) => child instanceof THREE.SkinnedMesh && isGarmentMaterial(child.material as THREE.Material));
    const merged = mergeUnitMeshes(model, new Set([...toggled, ...garments]), (mesh) => !FACE_DETAIL.test(mesh.name));
    // Mostly hidden (every chore item rides every resident): out of the frame's matrix walk until shown (#1113).
    for (const holder of toggled) { holdWhileHidden(holder); }
    const materials: Instance["materials"] = [];
    model.traverse((object) => {
      if (!(object instanceof THREE.Mesh)) { return; }
      object.castShadow = true;
      // Eyes and eyebrows sit inside the head's silhouette: casting them cost every NPC two draws per sun cascade.
      if (FACE_DETAIL.test(object.name)) { object.userData.notShadowCaster = true; }
      // Culled per view (#615): a skin by its bind-pose bounds grown by what a clip can reach beyond them; a rigid
      // mesh rides its joint, so its own bounds follow it. In the bind pose a skinned vertex is its geometry's own,
      // so the geometry's sphere serves: `SkinnedMesh.computeBoundingSphere` skins every vertex on the CPU, 100–500 ms
      // in the frame a unit first appears (#869).
      if (object instanceof THREE.SkinnedMesh) {
        if (!object.geometry.boundingSphere) { object.geometry.computeBoundingSphere(); }
        object.boundingSphere = object.geometry.boundingSphere!.clone();
        object.boundingSphere.radius += SKIN_REACH_METRES;
      }
      // The shadow proxy keeps its invisible shadow-only material (`mergeUnitMeshes`).
      if (object.userData.shadowOnly === true) { return; }
      // Each unit its own LitMaterials (#600), so its tint is its own.
      const own = (material: THREE.Material): THREE.Material => {
        // A garment family samples its texture array at each vertex's layer (#1332).
        const copy = isGarmentMaterial(material) ? garmentLitMaterial(material) : LitMaterial.fromGltf(material);
        copy.name = material.name;
        // A player's complexion overlays (#1372) on its lit head material.
        const overlays = model.userData.faceOverlays as FaceOverlays | undefined;
        if (overlays && copy.name === overlays.material) { patchFaceOverlays(copy, overlays); }
        const base = copy.uniforms.baseColor!.value as THREE.Vector4;
        materials.push({ material: copy, base: new THREE.Color(base.x, base.y, base.z) });
        return copy;
      };
      object.material = Array.isArray(object.material) ? object.material.map(own) : own(object.material);
    });
    // A dressed figure switches its body and garments between their levels of detail together (#1735).
    const leveled: THREE.Mesh[] = [];
    if (posable.lodChain) {
      model.traverse((object) => {
        if (object instanceof THREE.Mesh && object.userData.shadowOnly !== true && FigureLevels.carries(object)) { leveled.push(object); }
      });
    }
    const lods = posable.lodChain && leveled.length > 0 ? new FigureLevels(posable.lodChain, leveled) : null;
    const bounds = posable.bounds ?? asset;
    model.position.set(-bounds.centre[0], -bounds.floor, -bounds.centre[1]);
    const root = new THREE.Group();
    root.name = `${unit.id}-model`;
    root.add(model);
    const instance: Instance = {
      kind: unit.kind, dress: dressKey(dress), root, posable,
      fight: dress.fight ? FightRig.bind(model, held?.sockets) : null,
      clip: "", time: 0, layers: [], materials, tint: undefined, head: model.getObjectByName("Head") ?? null, chains: ChainSway.of(model), entity: unit.entity, merged,
      held, joints: held?.joints ?? new Map(), grip: offhandArmOf(model, held), book: bookArmOf(model, held), spine: model.getObjectByName(equipmentOf().upperBodyRoot) ?? null, posed: null, lods,
    };
    this.#instances.set(unit.id, instance);
    this.#rootsChanged = true;
    this.#rootsRevision += 1;
    return instance;
  }

  #pose(instance: Instance, asset: Asset, unit: ImportedRequest): void {
    const { clip } = unit;
    instance.clip = clip;
    instance.time = Math.min(unit.time, Math.max(0, (asset.clips.get(clip) ?? 0) - 1e-4));
    instance.layers = unit.layers;
    const tint = unit.tint;
    if (!sameTint(instance.tint, tint)) {
      instance.tint = tint;
      for (const { material, base } of instance.materials) {
        const color = material.uniforms.baseColor!.value as THREE.Vector4;
        color.set(base.r * (tint?.[0] ?? 1), base.g * (tint?.[1] ?? 1), base.b * (tint?.[2] ?? 1), color.w);
      }
    }
    const { root, posable } = instance;
    root.position.set(unit.feet[0], unit.feet[1], unit.feet[2]);
    root.rotation.set(unit.pitch, unit.yaw, 0, "YXZ");
    // Every humanoid figure at one scale, the collision height over the man's stature (#1332): a female NPC stays her
    // `stature.ofMale` of him. A player body's posable scale lifts it to the one player stature (#1370).
    // Animals fit their own rest bounds.
    const fit = instance.kind === "Ranger" ? figureScale(unit.heightMetres) : unit.heightMetres / (posable.bounds ?? asset).height;
    root.scale.setScalar(fit * (posable.scale ?? 1));
    if (unit.wolfLines) this.fitted.add(unit.wolfLines);
    if (unit.fightLines) {
      root.visible = instance.fight !== null;
      if (instance.fight) {
        if (!instance.posed || posable.standIn) posable.pose(CLOSED_HANDS);
        instance.posed = unit;
        instance.fight.pose(unit.fightLines, unit.fightTurns);
        this.fitted.add(unit.fightLines);
      }
      return;
    }
    // A unit asking the pose it has keeps it (#1089): its joints and held items stay as they are, in the model's frame.
    if (instance.posed && !posable.standIn && samePose(instance.posed, unit)) { return; }
    instance.posed = unit;
    const { model } = posable;
    instance.chains?.beforePose();
    posable.pose(unit.layers);
    poseOffhand(model, instance.grip, unit.layers);
    poseBook(model, instance.book, unit.layers);
    bendUpperBody(model, instance.spine, unit.aim ?? 0);
    if (instance.held) {
      placeHeld(model, instance.held, unit.placements, unit.bowDraw);
      swingHanging(model, instance.held, unit.swing);
    }
    instance.chains?.apply(model, unit.chains);
  }

  /** Takes a unit that left out of the drawn ones and keeps its figure, dropping the longest gone past the bound. */
  #keep(id: string, instance: Instance): void {
    this.#instances.delete(id);
    this.#kept.set(id, instance);
    this.#rootsChanged = true;
    this.#rootsRevision += 1;
    for (const [oldest, gone] of this.#kept) {
      if (this.#kept.size <= KEPT_FIGURES) { break; }
      this.#kept.delete(oldest);
      this.#drop(oldest, gone);
    }
  }

  /** Draws `id`'s kept figure again when it still has the look asked for, posed anew; one of another look is dropped. */
  #takeKept(id: string, kind: QuaterniusKind, dress: string): Instance | undefined {
    const instance = this.#kept.get(id);
    if (!instance) { return undefined; }
    this.#kept.delete(id);
    if (instance.kind !== kind || instance.dress !== dress) {
      this.#drop(id, instance);
      return undefined;
    }
    instance.posed = null;
    this.#instances.set(id, instance);
    this.#rootsChanged = true;
    this.#rootsRevision += 1;
    return instance;
  }

  #drop(id: string, instance: Instance): void {
    // Back on lod0, which the look and the merge free.
    instance.lods?.reset();
    instance.posable.dispose();
    this.#retired.push({ materials: instance.materials.map(({ material }) => material), update: this.#updates });
    releaseUnit(instance.posable.model, instance.merged);
    this.#instances.delete(id);
    this.#rootsChanged = true;
    this.#rootsRevision += 1;
  }

  /**
   * Draws each dressed figure at the level of detail its body's chain picks as `camera` sees it under the preset's
   * `bias` (#1735), its body and garments together; a figure whose level holds costs one distance.
   */
  levelFigures(camera: THREE.PerspectiveCamera, bias: number): void {
    for (const instance of this.#instances.values()) { instance.lods?.update(instance.root, camera, bias); }
  }

  /** The length in seconds of a loaded model's clip, or null before it loaded. */
  clipLength(kind: QuaterniusKind, clip: string): number | null {
    const asset = this.#assets.get(kind);
    return typeof asset === "object" ? asset.clips.get(clip) ?? null : null;
  }

  /** Whether `id` drew an imported model this frame. */
  has(id: string): boolean {
    return this.#instances.has(id);
  }

  /**
   * Debug read of a drawn unit's actual pose: its (upper-body) clip and clip time, its posed layers, colour tint, root transform, the
   * world-space extent of its posed skeleton, its head joint and its `hand_l`/`hand_r` joints (metres, rounded to 0.1 mm; the
   * hands frame grip close-ups, #503); null when no model is drawn.
   */
  pose(id: string): { clip: string; role: string | null; time: number; layers: readonly ClipLayer[]; tint: readonly number[] | null; root: number[]; skeleton: number[]; head: number[] | null;
    hands: { l: number[] | null; r: number[] | null } } | null {
    const instance = this.#instances.get(id);
    if (!instance) { return null; }
    const round = (value: number) => Math.round(value * 1e4) / 1e4;
    instance.root.updateMatrixWorld(true);
    const extent = new THREE.Box3();
    instance.root.traverse((object) => {
      if (object instanceof THREE.Bone) { extent.expandByPoint(object.getWorldPosition(point)); }
    });
    const head = instance.head ? instance.head.getWorldPosition(point).toArray().map(round) : null;
    const joint = (name: string) => instance.root.getObjectByName(name)?.getWorldPosition(point).toArray().map(round) ?? null;
    const hands = { l: joint("hand_l"), r: joint("hand_r") };
    const { position, rotation, scale } = instance.root;
    return {
      clip: instance.clip, role: this.#motion(instance)?.role ?? null, time: round(instance.time), layers: instance.layers.map((layer) => ({ ...layer, time: round(layer.time), weight: round(layer.weight) })),
      tint: instance.tint ?? null,
      root: [position.x, position.y, position.z, rotation.y, scale.x].map(round),
      skeleton: extent.isEmpty() ? [] : [...extent.min.toArray(), ...extent.max.toArray()].map(round), head, hands,
    };
  }

  /**
   * The items `id`'s figure shows this frame where it carries them (#1839): placed by the shared presenter's
   * `imported::placements` (drawn or sheathed, the bow in hand, a throw's item) on the pose it was given, as drawn. Its
   * matrices are walked here first, as a figure left out of the drawn roots (stick-figure mode) is posed but not
   * walked. Null for a unit without a dressed figure.
   */
  carried(id: string): CarriedFigure | null {
    const instance = this.#instances.get(id);
    if (!instance?.held) { return null; }
    instance.root.updateMatrixWorld(true);
    const items: CarriedItem[] = [];
    for (const held of instance.held.items) {
      const bounds = itemBounds.get(held.item);
      if (bounds && held.holder.visible) { items.push({ item: held.item, matrix: held.holder.matrixWorld, bounds }); }
    }
    return { feet: instance.root.position, yaw: instance.root.rotation.y, items };
  }

  #motion(instance: Instance): ClipMotion | undefined {
    const asset = this.#assets.get(instance.kind);
    return typeof asset === "object" ? asset.motions?.get(instance.clip) : undefined;
  }



  /**
   * Hidden figures the picker created to compile the entry's unit programs (#1812, `warm`): off the drawn roots and
   * out of `clear`, so their materials keep those programs alive until `releaseWarm` after the world's first frame.
   */
  readonly #warm = new Map<string, Instance>();
  /** Instances an update must not drop: the ones present when `warm` presents its figures through `update`. */
  #keepDuring: ReadonlySet<string> | null = null;

  /**
   * Creates more of the figures `units` request (the expected entry's, #1812) as the world would, but hidden: their roots
   * (`warmRoots`) are for a prepare to compile and are never drawn. Each call makes figures until `createBudgetMs` has
   * passed, at least one (#1919: all at once blocked the picker for half a second); true once a call made none, so every
   * figure whose art has loaded is made. Call `releaseWarm` first for another entry's units.
   */
  warmStep(units: readonly ImportedRequest[], viewer: Parameters<QuaterniusUnits["update"]>[1], createBudgetMs: number): boolean {
    const requests = units.map((unit) => ({ ...unit, id: `warm:${unit.id}` })).filter(({ id }) => !this.#warm.has(id));
    if (requests.length === 0) { return true; }
    this.#keepDuring = new Set(this.#instances.keys());
    const before = this.#instances.size;
    try {
      this.update(requests, viewer, createBudgetMs);
    } finally {
      this.#keepDuring = null;
    }
    const made = this.#instances.size > before;
    for (const { id } of requests) {
      const instance = this.#instances.get(id);
      if (!instance) { continue; }
      this.#instances.delete(id);
      this.#warm.set(id, instance);
    }
    if (made) {
      this.#rootsChanged = true;
      this.#rootsRevision += 1;
    }
    return !made || requests.every(({ id }) => this.#warm.has(id));
  }

  /** The warm figures' roots (`warmStep`). */
  warmRoots(): THREE.Object3D[] {
    return [...this.#warm.values()].map((instance) => instance.root);
  }

  /** Drops the warm figures (`warm`); their materials are disposed two updates later, as a dropped unit's are. */
  releaseWarm(): void {
    for (const [id, instance] of this.#warm) {
      instance.root.removeFromParent();
      this.#instances.set(id, instance);
      this.#drop(id, instance);
    }
    this.#warm.clear();
  }

  /** The roots to draw, and whether the set changed since the last call. */
  roots(): { roots: THREE.Object3D[]; changed: boolean } {
    const changed = this.#rootsChanged;
    this.#rootsChanged = false;
    return { roots: [...this.#instances.values()].map((instance) => instance.root), changed };
  }

  /** Moves whenever the drawn roots may change (the world frame's root registry, #1060). */
  get rootsRevision(): number { return this.#rootsRevision; }

  /** The drawn root of unit `id`, or null while it is not drawn. */
  rootOf(id: string): THREE.Object3D | null { return this.#instances.get(id)?.root ?? null; }

  /** Appends the drawn roots without consuming `roots()`'s change flag. */
  collectRoots(into: THREE.Object3D[]): void {
    for (const instance of this.#instances.values()) { into.push(instance.root); }
  }

  /** The drawn models, for picking against their skinned meshes. */
  pickables(): { entity: EntityRef; object: THREE.Object3D }[] {
    return [...this.#instances.values()].map((instance) => ({ entity: instance.entity, object: instance.root }));
  }

  clear(): void {
    for (const [id, instance] of this.#instances) { this.#drop(id, instance); }
    for (const [id, instance] of this.#kept) { this.#drop(id, instance); }
    this.#kept.clear();
    this.#disposeRetired(Infinity);
  }

  /** Disposes the retired materials of units dropped at or before update `last`. */
  #disposeRetired(last: number): void {
    while (this.#retired.length > 0 && this.#retired[0]!.update <= last) {
      for (const material of this.#retired.shift()!.materials) { material.dispose(); }
    }
  }

  /**
   * The garment library's work (#1332), for the debug API and the profile: the shared cache's hits, merges and
   * evictions, how many drawn characters wear it, and their garment draws (one per material family) and other
   * visible meshes (body skin, face, hair and held items). Null before the library has loaded.
   */
  garmentWork(): { hits: number; merges: number; evictions: number; cached: number; dressed: number; garmentDraws: number; otherDraws: number } | null {
    const wardrobe = this.#figures?.garments();
    if (!wardrobe) { return null; }
    let dressed = 0;
    let garmentDraws = 0;
    let otherDraws = 0;
    for (const instance of this.#instances.values()) {
      let garments = 0;
      let others = 0;
      instance.root.traverseVisible((object) => {
        if (!(object instanceof THREE.Mesh) || object.userData.shadowOnly === true) { return; }
        if (object.name.startsWith("garments:")) { garments += 1; } else { others += 1; }
      });
      if (garments === 0) { continue; }
      dressed += 1;
      garmentDraws += garments;
      otherDraws += others;
    }
    return { ...wardrobe.work(), dressed, garmentDraws, otherDraws };
  }
}
