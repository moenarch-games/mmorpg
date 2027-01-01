import {
  CLASS_APPEARANCE, DEFAULT_CHARACTER_APPEARANCE, hatOption,
  FACIAL_HAIR_OPTIONS, HAIR_COLOR_OPTIONS, HAIR_OPTIONS, HAT_OPTIONS,
  isFacialHairColor, isFacialHairStyle, isHairColor, isHairStyle, isHatStyle, loadCharacter, saveCharacter,
  type CharacterAppearance,
} from "./character-customization";
import {
  CHARACTER_CLASSES, DRAFT_CHARACTER_ID, MAX_CHARACTER_SLOTS, PREVIEW_CHARACTER, characterClass, createCharacterPreview, draftCharacterPreview, isCharacterClassId, isCharacterSex,
  type CharacterCreationDraft, type CharacterPreview, type CharacterSex, type EquipmentItem,
} from "./character-selection";
import {
  ROSTER_KEY, hasRetainedCharacterSaves, loadCreatedCharacters, mergeStoredRoster, rememberSelectedCharacter, saveCreatedCharacters, selectedCharacterId,
} from "./character-roster";
import { installCharacterTurntable } from "./character-turntable";
import { CREATION_STEPS, FRAMING_AMOUNT } from "./creation-steps";
import { node } from "./dom";
import { browserStorage, errorMessage, requireElement } from "./page-shell";
import { FaceDetailEditor } from "./face-detail-editor";
import { NameKeyboard, NameKeyboardView, type NameKeyResult } from "./name-keyboard";
import { loadPendingPhysique, neutralPhysique, PhysiqueEditor, physiqueLook, savePendingPhysique, type PhysiqueModel } from "./physique";
import type { GameAction } from "./input/game-controls";
import { hasAccountCharacter } from "./world/account-character";
import type { BattleRoyaleEntry } from "./world/battle-royale/entry";
import {
  appearanceFromSave, creatorModel, type CreationStepCard, type CreatorFraming, type CreatorModel, committedArea, committedEquipment, committedLevel, committedPhysique,
  committedZone, customizeAppearance, customizePhysique, physiqueModel, starterEquipment,
} from "./world/character-picker";
import type { EntryPreview } from "./world/entry-prebuild";
import type { GpuWorld } from "./world/gpu-world";
import type { LocalCharacters } from "./world/local-characters";
import type { LocalWorld } from "./world/local-world";
import { openedCharacter, type StartZone } from "./world/start-zone";
import { hasOnlineCharacterId } from "./world/online-character-identity";
import type { ViewerLook } from "./world/unit-presenter";
import type { FaceFeature } from "./world/units/quaternius-units";
import { entryPreview, entryProjection } from "./world/wasm-runtime";
import { classChoiceCodes, type JoinCharacter } from "./world/world-source";
import type { WorldView } from "./world/world-view";

type EntryHost = {
  arena(): BattleRoyaleEntry;
  online(): boolean;
  practice(): boolean;
  scenario(): { name: string; area?: number | null } | null;
  localWorld(): LocalWorld | null;
  locked(): boolean;
  someoneEntered(): boolean;
  view(): WorldView | undefined;
  gpu(): GpuWorld | null;
  changed(): void;
  layoutPreview(): void;
};

/** The area art loads for while no start zone is known yet: Greyhaven's outpost. */
const FIRST_AREA = 1;

/** Owns the character picker and creator, from roster selection through the look an entry carries. */
export function createEntryController(host: EntryHost) {
  const characterSelect = requireElement<HTMLElement>("#character-select");
  const saveStatus = requireElement<HTMLElement>("#save-status");
  const equipmentList = requireElement<HTMLElement>("#equipment-list");
  const characterName = requireElement<HTMLElement>("#character-name");
  const characterSubtitle = requireElement<HTMLElement>("#character-subtitle");
  const continuationCopy = requireElement<HTMLElement>("#continuation-copy");
  const appearanceSummary = requireElement<HTMLElement>("#appearance-summary");
  const equipmentSummary = requireElement<HTMLElement>("#equipment-summary");
  // The selection sections (#362) open and close independently; toggling changes nothing else.
  for (const toggle of document.querySelectorAll<HTMLButtonElement>(".section-toggle")) {
    const panel = requireElement<HTMLElement>(`#${toggle.getAttribute("aria-controls")}`);
    toggle.addEventListener("click", () => {
      const expanded = toggle.getAttribute("aria-expanded") !== "true";
      toggle.setAttribute("aria-expanded", String(expanded));
      panel.hidden = !expanded;
    });
  }
  const characterLocation = requireElement<HTMLElement>("#character-location");
  const previewSurface = requireElement<HTMLElement>("#preview-surface");
  const rosterPanel = requireElement<HTMLElement>("#roster-panel");
  const rosterContainer = requireElement<HTMLElement>("#character-roster");
  const rosterStatus = requireElement<HTMLElement>("#roster-status");
  const createCharacterButton = requireElement<HTMLButtonElement>("#create-character");
  const creationPanel = requireElement<HTMLElement>("#character-creation");
  const creationForm = requireElement<HTMLFormElement>("#character-creation-form");
  const creationName = requireElement<HTMLInputElement>("#new-character-name");
  const creationStatus = requireElement<HTMLElement>("#character-creation-status");
  const creationTitle = requireElement<HTMLElement>("#character-creation-title");
  const creationProgress = requireElement<HTMLElement>("#creation-progress");
  const creationBack = requireElement<HTMLButtonElement>("#creation-back");
  const creationNext = requireElement<HTMLButtonElement>("#creation-next");
  const creationAppearanceSlot = requireElement<HTMLElement>("#creation-appearance-slot");
  const nameKeyboardPanel = requireElement<HTMLElement>("#name-keyboard-panel");
  const creationDiscard = requireElement<HTMLElement>("#creation-discard");
  const creationDiscardConfirm = requireElement<HTMLButtonElement>("#creation-discard-confirm");
  const creationDiscardStay = requireElement<HTMLButtonElement>("#creation-discard-stay");
  const creationSteps = [...document.querySelectorAll<HTMLElement>("[data-creation-step]")];
  const cancelCreationButtons = [
    requireElement<HTMLButtonElement>("#cancel-character-creation"),
    requireElement<HTMLButtonElement>("#cancel-character-creation-secondary"),
  ];
  const selectionActions = requireElement<HTMLElement>("#selection-actions");
  const classInputs = CHARACTER_CLASSES.map(({ id }) =>
    node("input", { type: "radio", name: "characterClass", value: id, defaultChecked: id === "warden" }));
  requireElement<HTMLElement>(".class-options").replaceChildren(...CHARACTER_CLASSES.map(({ name, summary }, index) =>
    node("label", { className: "class-option" }, classInputs[index]!, node("span", {}, node("strong", {}, name), node("small", {}, summary)))));
  const sexInputs = [...document.querySelectorAll<HTMLInputElement>('input[name="characterSex"]')];
  /** Where a new character starts (#2117): one choice per start zone, made once the zones are known (`bindPicker`). */
  const startFieldset = requireElement<HTMLFieldSetElement>("#creation-start");
  let startInputs: HTMLInputElement[] = [];
  const hatButtons = [...document.querySelectorAll<HTMLButtonElement>("[data-hat-style]")];
  /** One editor button per option, appended to `container` (#1373): a labelled style or a colour swatch. */
  function optionButtons<T extends { id: string; name: string; swatch?: string }>(container: string, className: string, data: string,
    options: readonly T[], label: (option: T) => string): HTMLButtonElement[] {
    const buttons = options.map((option) => {
      const button = document.createElement("button");
      button.type = "button";
      button.className = className;
      button.dataset[data] = option.id;
      button.setAttribute("aria-pressed", "false");
      if (option.swatch) {
        button.style.setProperty("--swatch", option.swatch);
        button.title = option.name;
        button.setAttribute("aria-label", label(option));
      } else {
        button.textContent = option.name;
      }
      return button;
    });
    requireElement<HTMLElement>(container).replaceChildren(...buttons);
    return buttons;
  }
  const hairButtons = optionButtons("#hair-options", "hair-option", "hairStyle", HAIR_OPTIONS, (option) => option.name);
  const hairColorButtons = optionButtons("#hair-colors", "hair-color", "hairColor", HAIR_COLOR_OPTIONS, (option) => `${option.name} hair`);
  const facialHairButtons = optionButtons("#facial-hair-options", "hair-option", "facialHair", FACIAL_HAIR_OPTIONS, (option) => option.name);
  const facialHairColorButtons = optionButtons("#facial-hair-colors", "hair-color", "facialHairColor",
    [{ id: "hair", name: "As hair", swatch: "transparent" }, ...HAIR_COLOR_OPTIONS], (option) => `${option.name} brows and beard`);
  facialHairColorButtons[0]!.classList.add("hair-color--follows");
  /** Where each face feature's select goes: its creator group's slot (#1374). */
  const faceSlots: Readonly<Record<string, HTMLElement>> = Object.fromEntries(
    [...document.querySelectorAll<HTMLElement>("[data-face-slot]")].map((slot) => [slot.dataset.faceSlot ?? "", slot]));
  /**
   * The creator's shared layout (#1374, `creator::layout`): read once the WASM module has loaded, so until then every
   * face control and feature sits with the face.
   */
  let creatorLayout: CreatorModel | null = null;
  /**
   * The look the editor opened with for the shown character or draft (#1374): every change is kept as it is made (Atlas
   * 6.4.i1331), and Undo changes puts this one back, so trying a preset or a random look is always reversible.
   */
  let openedLook: { appearance: CharacterAppearance; physique: number[] | null } | null = null;
  /** The body options the Appearance buttons were last marked for. */
  let offeredOptions = "";
  function creatorGroupOf(kind: "features" | "controlGroups", key: string): string {
    try {
      creatorLayout ??= creatorModel();
    } catch {
      return "face";
    }
    return creatorLayout[kind][key] ?? "face";
  }
  const faceStatus = requireElement<HTMLElement>("#face-status");
  const faceCloseUpButton = requireElement<HTMLButtonElement>("#face-close-up");
  /** The bundle's face features once the Ranger loaded (#411); undefined until then. */
  let faceFeatures: readonly FaceFeature[] | null | undefined;
  let faceSelects: { feature: FaceFeature; select: HTMLSelectElement }[] = [];
  /**
   * How the preview frames the figure (#411, #1374, #1528): the open creator group's framing while creating or while the
   * Appearance section is open, else the whole figure. **Close-up** toggles the face against the group's own framing
   * until another group opens. A head style picked in the hair's portrait shows over the hair until a hair choice.
   */
  let framing: CreatorFraming = "full-body";
  let closeUpToggled = false;
  let headwearPicked = false;
  /** The eased camera move between framings: from one close-up amount to another, starting at `at` (ms). */
  let framingMove = { from: 0, to: 0, at: 0 };
  /** Eases framing changes in about a third of a second, as the native stage camera does; none for reduced motion. */
  const FRAMING_MS = 350;
  const reducedMotion = typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  function framingAmount(now = performance.now()): number {
    const { from, to, at } = framingMove;
    const t = reducedMotion ? 1 : Math.min(1, Math.max(0, (now - at) / FRAMING_MS));
    const eased = t * t * (3 - 2 * t);
    return from + (to - from) * eased;
  }

  /** The framing the current state asks for: see `framing`. */
  function wantedFraming(): CreatorFraming {
    const editing = creationDraft
      ? creationStepCard().groups.length > 0
      : appearanceToggle.getAttribute("aria-expanded") === "true";
    if (!editing) { return creationDraft ? creationStepCard().framing : "full-body"; }
    const own = creatorLayout?.groups.find((entry) => entry.id === creatorGroup)?.framing ?? "full-body";
    if (!closeUpToggled) { return own; }
    return own === "face" ? "full-body" : "face";
  }

  /** Moves the preview toward the wanted framing, easing from wherever the camera is now. */
  function syncFraming(): void {
    const next = wantedFraming();
    const amount = creatorLayout?.framings[next] ?? FRAMING_AMOUNT[next];
    faceCloseUpButton.setAttribute("aria-pressed", String(next === "face"));
    if (next === framing && amount === framingMove.to) { return; }
    framing = next;
    const now = performance.now();
    framingMove = { from: framingAmount(now), to: amount, at: now };
    host.layoutPreview();
  }

  /** Whether the preview shows the head bare: the face close-up, and the portrait until a head style is picked there. */
  function bareHead(): boolean {
    return framing === "face" || (framing === "portrait" && !headwearPicked);
  }
  /**
   * The face detail editor (#1372): a drag previews on the picker figure, a settled change is kept like every other
   * appearance choice; a preset also picks its face feature options.
   */
  const faceDetailEditor = new FaceDetailEditor(Object.fromEntries(
    [...document.querySelectorAll<HTMLElement>("[data-detail-slot]")].map((slot) => [slot.dataset.detailSlot ?? "", slot])),
    (group) => creatorGroupOf("controlGroups", group), {
    preview: (detail) => { characterAppearance = { ...characterAppearance, detail }; },
    commit: (detail, change, features) => applyAppearance({
      ...characterAppearance, detail, ...(features ? { face: { ...features } } : {}),
    }, change),
  });

  let rosterStorageHealthy = true;
  let characters: CharacterPreview[] = [PREVIEW_CHARACTER, ...loadCreatedRoster()];
  // The page opens on the character another start zone's page sent here (#2117), else the one last chosen (#2155), else
  // the built-in one.
  const openedOn = [openedCharacter(location.search), lastSelected()]
    .flatMap((id) => characters.find((character) => character.id === id) ?? []).at(0) ?? PREVIEW_CHARACTER;
  let selectedId = openedOn.id;
  let creationDraft: CharacterCreationDraft | null = null;
  let creationStep = 0;
  let characterAppearance: CharacterAppearance = savedAppearance(openedOn) ?? defaultAppearanceForCharacter(openedOn);
  // Each character's look this visit, which stays when browser storage cannot keep it.
  const appearanceByCharacterId = new Map<string, CharacterAppearance>();
  const turntable = installCharacterTurntable(previewSurface, {
    left: requireElement<HTMLButtonElement>("#rotate-left"),
    right: requireElement<HTMLButtonElement>("#rotate-right"),
    reset: requireElement<HTMLButtonElement>("#reset-rotation"),
  }, () => !host.someoneEntered());

  let localCharacters: LocalCharacters | null = null;
  /** The zones a local world can start in and the one this page hosts (#2117); none before `bindPicker`. */
  let startZones: readonly StartZone[] = [];
  let pageZone: StartZone | null = null;

  /** Each stored character's start zone, read once per visit like its committed area. */
  const homeZones = new Map<string, StartZone>();

  /**
   * The start zone `character` plays in: the one its record stands in, else the one it was made for, else (the
   * built-in character, or one made before there was a choice) the page's. Null before the zones are known.
   */
  function homeZone(character: CharacterPreview): StartZone | null {
    if (!localCharacters || !pageZone) { return null; }
    const known = homeZones.get(character.id);
    if (known) { return known; }
    const made = startZones.find((zone) => zone.name === character.start) ?? pageZone;
    // A draft has no record, and its choice still changes.
    if (character.id === DRAFT_CHARACTER_ID) { return made; }
    let home = made;
    try {
      const stored = committedZone(localCharacters, character.id);
      home = startZones.find((zone) => zone.zone === stored) ?? made;
    } catch {
      // An unreadable save says nothing; entering reports it.
    }
    homeZones.set(character.id, home);
    return home;
  }

  function lastSelected(): string | null {
    try { return selectedCharacterId(window.localStorage); } catch { return null; }
  }

  /** Selects `id` and keeps it for the next visit. */
  function select(id: string): void {
    selectedId = id;
    try { rememberSelectedCharacter(window.localStorage, id); } catch { /* chosen for this visit alone */ }
  }

  function loadCreatedRoster(): CharacterPreview[] {
    try {
      return loadCreatedCharacters(window.localStorage);
    } catch {
      rosterStorageHealthy = false;
      return [];
    }
  }

  /** The committed level of a played local character, else the roster's level. */
  function displayLevel(character: CharacterPreview): number {
    if (host.arena().selected) { return character.level; }
    if (!localCharacters) {
      return character.level;
    }
    try {
      return committedLevel(localCharacters, character.id) ?? character.level;
    } catch {
      return character.level;
    }
  }

  /** What `character` wears: a played one its record's items, a new one its class's starter kit; empty until the module that knows is loaded. */
  function wornItems(character: CharacterPreview): readonly EquipmentItem[] {
    if (character.equipment) { return character.equipment; }
    if (!localCharacters) { return []; }
    try {
      return (creationDraft ? null : committedEquipment(localCharacters, character.id)) ?? starterEquipment(classChoiceCodes(character).classId);
    } catch {
      return [];
    }
  }

  function selectedCharacter(): CharacterPreview {
    const character = characters.find((candidate) => candidate.id === selectedId);
    if (!character) {
      throw new Error(`Selected character ${selectedId} is missing from the local roster.`);
    }
    return character;
  }

  function previewCharacter(): CharacterPreview {
    return creationDraft ? draftCharacterPreview(creationDraft) : host.arena().preview(selectedCharacter());
  }

  function defaultAppearanceForCharacter(character: CharacterPreview): CharacterAppearance {
    return { ...(character.id === PREVIEW_CHARACTER.id ? DEFAULT_CHARACTER_APPEARANCE : CLASS_APPEARANCE) };
  }

  function rememberAppearance(): void {
    appearanceByCharacterId.set(selectedId, { ...characterAppearance });
  }

  function restoreAppearance(character: CharacterPreview): void {
    characterAppearance = { ...(appearanceByCharacterId.get(character.id) ?? savedAppearance(character) ?? defaultAppearanceForCharacter(character)) };
  }

  /**
   * `expectedEntry`'s stored look and pending physique for `character`, read from storage once and then kept until this
   * module writes either again (`forgetStoredEntryInputs`) or another character is selected: the picker's prebuild asks
   * for the expected entry every tick, and an idle picker reads no storage (#1852).
   */
  let storedEntry: { id: string; physique: boolean; saved: CharacterAppearance | null; pending: number[] | null } | null = null;
  function storedEntryInputs(character: CharacterPreview): { saved: CharacterAppearance | null; pending: number[] | null } {
    if (storedEntry?.id !== character.id || storedEntry.physique !== (physique !== null)) {
      storedEntry = { id: character.id, physique: physique !== null, saved: savedAppearance(character), pending: pendingPhysique(character.id) };
    }
    return storedEntry;
  }
  function forgetStoredEntryInputs(): void { storedEntry = null; }

  /** The character's local appearance save, if one is readable. */
  function savedAppearance(character: CharacterPreview): CharacterAppearance | null {
    try {
      return loadCharacter(localStorage, character.id)?.appearance ?? null;
    } catch {
      return null;
    }
  }

  // Physique (#634, #1370): the cosmetic morphs, built once the WASM module is loaded; the layout is mmorpg-core's.
  let physique: { model: PhysiqueModel; editor: PhysiqueEditor } | null = null;

  function installPhysiqueEditor(): void {
    const model = physiqueModel();
    const editor = new PhysiqueEditor(requireElement<HTMLElement>("#physique-editor"), {
      model,
      confirm: confirmPhysique,
      // The jaw sliders shape the face: they sit in the creator's Face group (#1374).
      faceRoot: requireElement<HTMLElement>("#physique-face"),
    });
    physique = { model, editor };
    syncCreatorTabs();
    loadPhysique();
    openLook();
  }

  /** Saves confirmed sliders: into the stored character's record, else kept until its first entry creates it. */
  async function confirmPhysique(values: readonly number[]): Promise<string> {
    if (creationDraft) {
      return "Kept for the new character; Create saves it.";
    }
    if (!localCharacters) {
      throw new Error("the local world is not loaded");
    }
    const id = selectedCharacter().id;
    if (await customizePhysique(localCharacters, id, values)) {
      return "Saved in the character record.";
    }
    const storage = browserStorage();
    if (!storage) {
      throw new Error("browser storage is unavailable");
    }
    savePendingPhysique(storage, id, values);
    forgetStoredEntryInputs();
    return "Saved; the first entry creates the character with it.";
  }

  /** The confirmed physique of a never-stored character, which its first entry is created with. */
  function pendingPhysique(characterId: string): number[] | null {
    const storage = browserStorage();
    return physique && storage ? loadPendingPhysique(storage, physique.model, characterId) : null;
  }

  /** Shows the selected character's saved physique (record, else pending, else neutral) and whether it can be saved. */
  function loadPhysique(): void {
    if (!physique) { return; }
    const { model, editor } = physique;
    syncPhysiqueAvailability();
    if (creationDraft) {
      editor.load(neutralPhysique(model), "A new character starts neutral.");
      return;
    }
    const id = selectedCharacter().id;
    try {
      const committed = localCharacters ? committedPhysique(localCharacters, id) : null;
      if (committed) {
        editor.load(committed, "Saved in the character record.");
        return;
      }
    } catch (error) {
      editor.load(neutralPhysique(model), `The saved physique could not be read: ${errorMessage(error)}`);
      return;
    }
    const pending = pendingPhysique(id);
    editor.load(pending ?? neutralPhysique(model), pending ? "Saved; the first entry creates the character with it." : "Neutral physique: never customized.");
  }

  function syncPhysiqueAvailability(): void {
    physique?.editor.setUnavailable(host.online() || host.arena().selected
      ? "Physique is saved with local characters; online and Battle Royale play do not carry it yet."
      : null);
  }

  function renderCharacterDetails(character: CharacterPreview, appearance: CharacterAppearance) {
    characterName.textContent = character.name;
    const sex = character.sex === "male" ? "Male" : "Female";
    characterSubtitle.textContent = `Level ${displayLevel(character)} · ${sex} ${character.race} ${character.className}`;
    const continuation = continuationLabel();
    characterLocation.textContent = continuation.area;
    continuationCopy.textContent = continuation.copy;
    appearanceSummary.textContent = [
      hatOption(appearance.hat).name,
      appearance.hair === "bald" ? "Bald" : `${hairName(appearance.hair)}, ${hairColorName(appearance.hairColor)}`,
      ...(appearance.facialHair === "clean-shaven" ? [] : [FACIAL_HAIR_OPTIONS.find((option) => option.id === appearance.facialHair)?.name ?? appearance.facialHair]),
    ].join(" · ");
    const equipment = wornItems(character);
    equipmentSummary.textContent = equipment.find((item) => item.slot === "Main hand")?.name ?? "";
    equipmentList.replaceChildren(...equipment.map(equipmentItem));
  }

  /** One equipped item: its slot and name. */
  function equipmentItem(item: EquipmentItem): HTMLElement {
    const article = document.createElement("article");
    article.className = "equipment-item";
    const swatch = document.createElement("span");
    swatch.className = "equipment-swatch";
    const copy = document.createElement("span");
    const slot = document.createElement("small");
    slot.textContent = item.slot;
    const name = document.createElement("strong");
    name.textContent = item.name;
    copy.append(slot, name);
    article.append(swatch, copy);
    return article;
  }

  const hairName = (style: CharacterAppearance["hair"]) => HAIR_OPTIONS.find((option) => option.id === style)?.name ?? style;
  const hairColorName = (color: CharacterAppearance["hairColor"]) => HAIR_COLOR_OPTIONS.find((option) => option.id === color)?.name ?? color;

  /** Marks the chosen hat, hairstyle and hair colour in the Appearance pickers. */
  function appearanceOptions(sex: CharacterSex) {
    return (physique ? host.gpu()?.creator(sex)?.options : undefined) ?? host.view()?.appearanceOptions(sex);
  }

  function syncAppearanceButtons(): void {
    const mark = (buttons: HTMLButtonElement[], selectedOf: (button: HTMLButtonElement) => boolean) => {
      for (const button of buttons) {
        const selected = selectedOf(button);
        button.classList.toggle("is-selected", selected);
        button.setAttribute("aria-pressed", String(selected));
      }
    };
    const supported = appearanceOptions(previewCharacter().sex);
    for (const button of hatButtons) {
      button.disabled = !supported?.headwear.some((key) => key === button.dataset.hatStyle);
      button.title = button.disabled ? "Unavailable on this body" : "";
    }
    // The body's fitted styles show (#1373); a saved choice its body lacks stays visible, disabled (#635).
    const offer = (buttons: HTMLButtonElement[], offered: readonly string[] | undefined, chosen: string, id: (button: HTMLButtonElement) => string) => {
      for (const button of buttons) {
        button.disabled = !offered?.includes(id(button));
        button.hidden = offered !== undefined && button.disabled && id(button) !== chosen;
        button.title = button.disabled ? "Unavailable on this body" : "";
      }
    };
    offer(hairButtons, supported?.hair, characterAppearance.hair, (button) => button.dataset.hairStyle ?? "");
    offer(facialHairButtons, supported?.facialHair, characterAppearance.facialHair, (button) => button.dataset.facialHair ?? "");
    mark(hatButtons, (button) => button.dataset.hatStyle === characterAppearance.hat);
    mark(hairButtons, (button) => button.dataset.hairStyle === characterAppearance.hair);
    mark(hairColorButtons, (button) => button.dataset.hairColor === characterAppearance.hairColor);
    mark(facialHairButtons, (button) => button.dataset.facialHair === characterAppearance.facialHair);
    mark(facialHairColorButtons, (button) => button.dataset.facialHairColor === characterAppearance.facialHairColor);
    faceDetailEditor.sync(characterAppearance.detail);
    for (const { feature, select } of faceSelects) {
      select.value = faceOptionId(feature, characterAppearance.face);
    }
  }

  /** The chosen option of `feature`, or its default when the choice is missing or not offered. */
  function faceOptionId(feature: FaceFeature, face: CharacterAppearance["face"]): string {
    const chosen = face[feature.id];
    return feature.options.some((option) => option.id === chosen) ? chosen! : feature.default;
  }

  /** Builds one select per bundle face feature once the Ranger has loaded (#411). */
  function showFaceFeatures(features: readonly FaceFeature[] | null): void {
    faceFeatures = features;
    faceSelects = (features ?? []).map((feature) => {
      const label = document.createElement("label");
      label.className = "face-option";
      const name = document.createElement("span");
      name.textContent = feature.label;
      const select = document.createElement("select");
      select.dataset.faceFeature = feature.id;
      select.append(...feature.options.map((option) => new Option(option.label, option.id)));
      select.addEventListener("change", () => {
        const option = feature.options.find((candidate) => candidate.id === select.value);
        if (!option) { return; }
        applyAppearance({ ...characterAppearance, face: { ...characterAppearance.face, [feature.id]: option.id } },
          `${feature.label}: ${option.label}`);
      });
      label.append(name, select);
      return { feature, select };
    });
    // Each select in its creator group (#1374): face shape with the face, eyes with the brows, nose and mouth together.
    // The starting faces are the body descriptor's own presets (the face detail editor's, as natively, #1528).
    const placed: Record<string, HTMLElement[]> = {};
    for (const { feature, select } of faceSelects) {
      (placed[creatorGroupOf("features", feature.id)] ??= []).push(select.parentElement!);
    }
    for (const [group, slot] of Object.entries(faceSlots)) { slot.replaceChildren(...(placed[group] ?? [])); }
    faceStatus.textContent = features
      ? ""
      : "This character model has no face options; the base face is shown.";
    faceCloseUpButton.disabled = !features;
    syncAppearanceButtons();
  }

  /**
   * Shows `nextAppearance` and keeps it at once (owner decision, Atlas 6.4.i1331): a stored character's look is saved
   * on every change, with no Save button. A draft's look is saved when Create makes the character.
   */
  function applyAppearance(nextAppearance: CharacterAppearance, change: string) {
    characterAppearance = { ...nextAppearance };
    renderCharacterDetails(previewCharacter(), characterAppearance);
    syncAppearanceButtons();
    if (creationDraft) {
      saveStatus.textContent = `${change} · saved when you create the character`;
      return;
    }
    rememberAppearance();
    try {
      saveCharacter(localStorage, selectedCharacter().id, characterAppearance);
      forgetStoredEntryInputs();
      saveStatus.textContent = `Saved · ${change}`;
    } catch {
      saveStatus.textContent = `${change} · browser storage is unavailable, so this look lasts for this visit`;
    }
    // The character record holds the look (#1371): a stored local character takes the edit now; online, the next entry
    // sends it as the session's own edit.
    const look = lookBytes(characterAppearance);
    if (look && localCharacters && !host.online() && !host.arena().selected) {
      void customizeAppearance(localCharacters, selectedCharacter().id, look).catch((error: unknown) => {
        saveStatus.textContent = `${change} · the character record could not take it: ${errorMessage(error)}`;
      });
    }
  }

  /**
   * The page's look as appearance bytes (#1371): the saved hairstyle, colour and face with `values` (fixed-point physique),
   * by default the physique the editor last saved. Null before the WASM module loaded or for an unreadable save.
   */
  function lookBytes(appearance: CharacterAppearance, values?: readonly number[] | null): Uint8Array | null {
    if (!physique) { return null; }
    try {
      return appearanceFromSave(appearance.hair, appearance.hairColor, appearance.face, values ?? physique.editor.savedValues,
        appearance.facialHair, appearance.facialHairColor, appearance.detail);
    } catch (error) {
      console.warn("The saved look could not be read; the record keeps its own.", error);
      return null;
    }
  }

  function renderRoster(): void {
    const buttons = characters.map((character) => {
      const button = document.createElement("button");
      button.className = "roster-character";
      button.type = "button";
      button.dataset.characterId = character.id;
      const selected = character.id === selectedId;
      button.classList.toggle("is-selected", selected);
      button.setAttribute("aria-pressed", String(selected));

      const portrait = document.createElement("span");
      portrait.className = "roster-portrait";
      portrait.textContent = character.name.split(" ").map((part) => part[0] ?? "").join("").slice(0, 2).toUpperCase();
      const copy = document.createElement("span");
      copy.className = "roster-copy";
      const name = document.createElement("strong");
      name.textContent = character.name;
      const detail = document.createElement("small");
      const home = homeZone(character);
      detail.textContent = `${displayLevel(character)} ${character.className} · ${character.sex === "male" ? "Male" : "Female"}${home ? ` · ${home.title}` : ""}`;
      copy.append(name, detail);
      const check = document.createElement("span");
      check.className = "roster-check";
      check.setAttribute("aria-hidden", "true");
      check.textContent = selected ? "◆" : "";
      button.append(portrait, copy, check);
      button.addEventListener("click", () => selectCharacter(character.id));
      return button;
    });
    rosterContainer.replaceChildren(...buttons);
    host.arena().refreshLooks();
    createCharacterButton.disabled = characters.length >= MAX_CHARACTER_SLOTS;
    createCharacterButton.title = createCharacterButton.disabled ? "All character slots are full." : "";
  }

  /** Where each local character is expected to enter, read once per visit to the selection screen (#855). */
  const entryPreviews = new Map<string, EntryPreview>();
  /**
   * Each local character's committed area, read once per visit like its entry: the prebuild asks for the start area
   * twice a second while the selection screen idles, which must not read storage each time (#1137).
   */
  const committedAreas = new Map<string, number | null>();

  /** `committedArea` through `committedAreas`; a read that throws is not kept. */
  function storedArea(characters: LocalCharacters, characterId: string): number | null {
    if (!committedAreas.has(characterId)) {
      committedAreas.set(characterId, committedArea(characters, characterId));
    }
    return committedAreas.get(characterId) ?? null;
  }

  /**
   * The selected local character's expected entry (`entryPreview`), or null when it cannot be known or the character
   * plays in another start zone than the page hosts (#2117). While another
   * character is created it stays the selected one's, so the world is prepared behind the creator too (#1964); the new
   * character's entry then finds the zone, the residents and the programs at hand.
   */
  function selectedEntry(): EntryPreview | null {
    if (!localCharacters || !pageZone || host.scenario() || elsewhere()) { return null; }
    const id = selectedCharacter().id;
    let entry = entryPreviews.get(id);
    if (!entry) {
      try {
        entry = entryPreview(localCharacters, id, pageZone.zone);
      } catch (error) {
        console.info("The selected character's entry is not known; only the static scene is prebuilt.", error);
        return null;
      }
      entryPreviews.set(id, entry);
    }
    return entry;
  }

  /** The start zone of the selected character when it is not the page's: that zone's page has to open first (#2117). */
  function elsewhere(): StartZone | null {
    const home = homeZone(selectedCharacter());
    return home === pageZone ? null : home;
  }

  function refreshSelectionPresentation(): void {
    const character = previewCharacter();
    const stageLoader = requireElement<HTMLElement>("#character-stage-loader");
    const stageLoaderText = requireElement<HTMLElement>("#character-stage-loader-text");
    if (stageLoader.dataset.state === "failed" && stageLoader.dataset.lasting !== "true" && characterSelect.dataset.sex !== character.sex) {
      stageLoader.dataset.state = "loading";
      stageLoaderText.textContent = "Preparing your character…";
    }
    characterSelect.dataset.sex = character.sex;
    characterSelect.dataset.characterClass = character.classId;
    renderCharacterDetails(character, characterAppearance);
    syncAppearanceButtons();
    // A new selection's figure and look load first (#979), even before the world has.
    const look = prefetchLook();
    if (look) { host.view()?.selectPlayer(look); }
    saveStatus.textContent = creationDraft ? "Create saves the new character's look." : "Changes save as you make them.";
  }

  function selectCharacter(characterId: string): void {
    // A joined world still preparing (#1331) has left selection: its roster no longer chooses.
    if (creationDraft || host.locked()) {
      return;
    }
    const character = characters.find((candidate) => candidate.id === characterId);
    if (!character || character.id === selectedId) {
      return;
    }
    rememberAppearance();
    select(character.id);
    showSelected(character);
  }

  /** Puts the selected `character` on the stage with its look and marks it in the roster. */
  function showSelected(character: CharacterPreview): void {
    restoreAppearance(character);
    refreshSelectionPresentation();
    loadPhysique();
    openLook();
    renderRoster();
    host.changed();
    host.layoutPreview();
  }

  const appearanceSection = requireElement<HTMLElement>('section[aria-label="Appearance"]');
  const equipmentSection = requireElement<HTMLElement>('section[aria-label="Equipment and loadout"]');
  const appearanceToggle = requireElement<HTMLButtonElement>("#appearance-toggle");
  const appearancePanel = requireElement<HTMLElement>("#appearance-panel");
  const equipmentToggle = requireElement<HTMLButtonElement>("#equipment-toggle");
  const equipmentPanel = requireElement<HTMLElement>("#equipment-panel");
  let previousAppearanceExpanded = false;

  const NAME_STEP = CREATION_STEPS.length - 1;

  function creationStepCard(step = creationStep): CreationStepCard {
    return (creatorLayout?.steps ?? CREATION_STEPS)[step]!;
  }

  const creationHint = requireElement<HTMLElement>("#creation-hint");
  const creationRail = requireElement<HTMLOListElement>("#creation-rail");
  const creationSkip = requireElement<HTMLButtonElement>("#creation-skip");
  const creationSummary = requireElement<HTMLElement>("#creation-summary");
  const creationEquipment = requireElement<HTMLElement>("#creation-equipment");
  /** One rail button per step: the current one marked, every one a way back or forward without losing the draft. */
  const railButtons = CREATION_STEPS.map((_, index) => {
    const item = document.createElement("li");
    const button = document.createElement("button");
    button.type = "button";
    button.className = "creation-rail-step";
    button.addEventListener("click", () => {
      if (!creationDraft || index === creationStep) { return; }
      showCreationStep(index);
      focusCreationStep();
    });
    item.append(button);
    return { item, button };
  });
  creationRail.replaceChildren(...railButtons.map(({ item }) => item));

  function showCreationStep(step: number): void {
    creationStep = Math.max(0, Math.min(step, NAME_STEP));
    const card = creationStepCard();
    creationTitle.textContent = card.title;
    creationHint.textContent = card.hint;
    creationProgress.textContent = `Step ${creationStep + 1} of ${CREATION_STEPS.length} · ${card.label}`;
    railButtons.forEach(({ button }, index) => {
      const stepCard = creationStepCard(index);
      button.textContent = `${index + 1} ${stepCard.label}`;
      button.classList.toggle("is-current", index === creationStep);
      button.classList.toggle("is-done", index < creationStep);
      if (index === creationStep) { button.setAttribute("aria-current", "step"); } else { button.removeAttribute("aria-current"); }
    });
    for (const element of creationSteps) {
      element.hidden = element.dataset.creationStep !== String(creationStep);
    }
    // A zone host decides where its characters start.
    startFieldset.hidden ||= startInputs.length < 2 || host.online();
    // The Appearance section shows only the step's own groups; one group needs no tabs or second hint.
    creationAppearanceSlot.hidden = card.groups.length === 0;
    for (const tab of creatorTabs) { tab.hidden = !card.groups.includes(tab.dataset.creatorTab ?? ""); }
    characterSelect.dataset.creationStep = card.id;
    if (card.groups.length > 0 && !card.groups.includes(creatorGroup)) { showCreatorGroup(card.groups[0]!); }
    // An invisible required name field must not block progress through earlier steps.
    creationName.disabled = creationStep !== NAME_STEP;
    creationBack.hidden = creationStep === 0;
    creationSkip.hidden = !card.optional;
    creationNext.textContent = creationStep === NAME_STEP ? "Create character" : "Continue";
    creationNext.type = creationStep === NAME_STEP ? "submit" : "button";
    renderCreationReview();
    creationStatus.textContent = "";
    headwearPicked = false;
    closeUpToggled = false;
    syncFraming();
    syncNameKeyboard();
  }

  /** The review's summary of the draft and the class's starter equipment, as the Equipment section lists it. */
  function renderCreationReview(): void {
    if (creationStep !== NAME_STEP || !creationDraft) { return; }
    const character = draftCharacterPreview(creationDraft);
    const facial = FACIAL_HAIR_OPTIONS.find((option) => option.id === characterAppearance.facialHair)?.name ?? "";
    const rows: [string, string][] = [
      ["Class", `${character.className} · ${characterClass(character.classId).summary}`],
      ["Body", character.sex === "male" ? "Male" : "Female"],
      ["Hair", characterAppearance.hair === "bald" ? "Bald" : `${hairName(characterAppearance.hair)}, ${hairColorName(characterAppearance.hairColor).toLowerCase()}`],
      ...(characterAppearance.facialHair === "clean-shaven" ? [] : [["Facial hair", facial] as [string, string]]),
      ["Starts", `Level 1 · ${(host.online() ? startZones[0] : homeZone(character))?.areaName ?? "Greyhaven Outpost"}`],
    ];
    creationSummary.replaceChildren(...rows.flatMap(([term, value]) => {
      const dt = document.createElement("dt");
      dt.textContent = term;
      const dd = document.createElement("dd");
      dd.textContent = value;
      return [dt, dd];
    }));
    creationEquipment.replaceChildren(...wornItems(character).map(equipmentItem));
  }

  /** The choices the current creation step offers: the class, then the body; the other steps have none. */
  function creationChoices(): HTMLInputElement[] {
    return creationStep === 0 ? classInputs : creationStep === 1 ? sexInputs : [];
  }

  /** Focuses the current step's own control, so Enter, the pad and Tab carry on from there (#1331). */
  function focusCreationStep(): void {
    if (creationStep === NAME_STEP) { creationName.focus(); return; }
    const choice = creationChoices().find((input) => input.checked);
    if (choice) { choice.focus(); return; }
    // The face and hair steps: their open group's tab, else their first control.
    const tab = creatorTabs.find((candidate) => !candidate.hidden && candidate.dataset.creatorTab === creatorGroup);
    (tab ?? padPanelControls(appearancePanel)[0])?.focus({ preventScroll: true });
  }

  function advanceCreation(): void {
    if (!creationDraft || creationStep === NAME_STEP) { return; }
    showCreationStep(creationStep + 1);
    focusCreationStep();
  }

  function retreatCreation(): void {
    if (!creationDraft || creationStep === 0) { return; }
    showCreationStep(creationStep - 1);
    focusCreationStep();
  }

  /** Skip to name: the optional steps keep the look as it is. */
  function skipToName(): void {
    if (!creationDraft) { return; }
    showCreationStep(NAME_STEP);
    focusCreationStep();
  }

  /** The pad's d-pad on a creation step: the next or previous class or sex, wrapping (#1331). */
  function stepCreationChoice(delta: number): void {
    const choices = creationChoices();
    if (!creationDraft || choices.length === 0) { return; }
    const current = Math.max(0, choices.findIndex((input) => input.checked));
    const next = choices[(current + delta + choices.length) % choices.length]!;
    next.checked = true;
    next.focus();
    syncCreationDraft();
  }

  /** The pad's d-pad on the roster: the next or previous character, wrapping (#1331). */
  function stepCharacter(delta: number): void {
    if (creationDraft || host.locked() || characters.length < 2) { return; }
    const current = Math.max(0, characters.findIndex((character) => character.id === selectedId));
    const next = characters[(current + delta + characters.length) % characters.length]!;
    selectCharacter(next.id);
    rosterContainer.querySelector<HTMLButtonElement>(`[data-character-id="${next.id}"]`)?.focus();
  }

  // The on-screen name keyboard (#1331, owner decision 2026-11-29): shown on the name step while a gamepad is in use.
  const nameKeyboard = new NameKeyboard();
  const nameKeyboardView = new NameKeyboardView(requireElement<HTMLElement>("#name-keyboard"), nameKeyboard, (row, column) => {
    nameKeyboard.point(row, column);
    pressNameKey();
  });
  /** Whether the pad was used last on the selection screen: a pad press sets it, a physical key press clears it. */
  let padInUse = false;

  function nameKeyboardShown(): boolean {
    return creationDraft !== null && creationStep === NAME_STEP && padInUse && !discardAsked;
  }

  function syncNameKeyboard(): void {
    const shown = nameKeyboardShown();
    if (shown && nameKeyboardPanel.hidden) { nameKeyboard.reset(creationName.value); }
    nameKeyboardPanel.hidden = !shown;
    if (shown) { nameKeyboardView.render(); }
  }

  /** Notes a pad in use on the selection screen once any of its buttons or sticks moves (sampled each frame). */
  function samplePadUse(): void {
    if (padInUse || !creationDraft || typeof navigator.getGamepads !== "function") { return; }
    for (const pad of navigator.getGamepads()) {
      if (pad && (pad.buttons.some((button) => button.pressed) || pad.axes.some((axis) => Math.abs(axis) > 0.5))) {
        padInUse = true;
        syncNameKeyboard();
        return;
      }
    }
  }

  /** Applies a key the on-screen keyboard pressed to the name field: a refusal says why, Done creates. */
  function applyNameKey(result: NameKeyResult): void {
    if (result.text !== creationName.value) {
      creationName.value = result.text;
      syncCreationDraft();
    }
    creationStatus.textContent = result.refused ?? "";
    nameKeyboardView.render();
    if (result.done) { finishCharacterCreation(); }
  }

  function pressNameKey(): void {
    applyNameKey(nameKeyboard.press(creationName.value));
  }

  /** B on the name keyboard: deletes the last character, or goes back a step once the name is empty. */
  function deleteNameKey(): void {
    if (creationName.value === "") {
      retreatCreation();
      return;
    }
    applyNameKey(nameKeyboard.delete(creationName.value));
  }

  /** The side section a pad opened and walks (#1331): Appearance or Equipment, opened with X or Y; null otherwise. */
  let padPanel: { toggle: HTMLButtonElement; panel: HTMLElement } | null = null;

  /** The section's enabled, shown controls in page order: what the pad's d-pad walks. */
  function padPanelControls(panel: HTMLElement): HTMLElement[] {
    return [...panel.querySelectorAll<HTMLElement>("button, select, input")]
      .filter((control) => !(control as HTMLButtonElement).disabled && control.getClientRects().length > 0);
  }

  function focusPadControl(control: HTMLElement): void {
    control.focus({ preventScroll: true });
    control.scrollIntoView({ block: "nearest" });
  }

  /** X or Y: opens the section and puts the pad on its first control; again on the open section, closes it. */
  function togglePadPanel(toggle: HTMLButtonElement, panel: HTMLElement): void {
    if (padPanel?.panel === panel) { closePadPanel(); return; }
    if (toggle.getAttribute("aria-expanded") !== "true") { toggle.click(); }
    padPanel = { toggle, panel };
    characterSelect.classList.add("pad-panel");
    focusPadControl(padPanelControls(panel)[0] ?? toggle);
  }

  /** B: leaves the section; outside creation it collapses again, as the pad found it. */
  function closePadPanel(): void {
    const open = padPanel;
    padPanel = null;
    characterSelect.classList.remove("pad-panel");
    if (!open) { return; }
    if (creationDraft) { focusCreationStep(); return; }
    if (open.toggle.getAttribute("aria-expanded") === "true") { open.toggle.click(); }
    open.toggle.focus({ preventScroll: true });
  }

  /** Up or down: the section's previous or next control, wrapping. */
  function stepPadControl(delta: number): void {
    if (!padPanel) { return; }
    const controls = padPanelControls(padPanel.panel);
    if (controls.length === 0) { return; }
    const at = controls.indexOf(document.activeElement as HTMLElement);
    focusPadControl(controls[at < 0 ? 0 : (at + delta + controls.length) % controls.length]!);
  }

  /** Left or right: a select's previous or next option, a slider's step down or up; on a button, the neighbour. */
  function adjustPadControl(delta: number): void {
    const control = document.activeElement;
    if (control instanceof HTMLSelectElement && padPanel?.panel.contains(control)) {
      const count = control.options.length;
      if (count === 0) { return; }
      control.selectedIndex = (control.selectedIndex + delta + count) % count;
      control.dispatchEvent(new Event("change", { bubbles: true }));
      return;
    }
    if (control instanceof HTMLInputElement && control.type === "range" && padPanel?.panel.contains(control)) {
      if (delta > 0) { control.stepUp(); } else { control.stepDown(); }
      control.dispatchEvent(new Event("input", { bubbles: true }));
      control.dispatchEvent(new Event("change", { bubbles: true }));
      return;
    }
    stepPadControl(delta);
  }

  function pressPadControl(): void {
    const control = document.activeElement;
    if (control instanceof HTMLButtonElement && padPanel?.panel.contains(control)) { control.click(); }
  }

  /** Whether B on the first creation step asked to discard the draft (#1331): A confirms, B stays. */
  let discardAsked = false;

  function askDiscard(ask: boolean): void {
    if (!creationDraft) { ask = false; }
    discardAsked = ask;
    creationDiscard.hidden = !ask;
    syncNameKeyboard();
    if (ask) { creationDiscardConfirm.focus(); } else if (creationDraft) { focusCreationStep(); }
  }

  /**
   * Headwear or hair a draft's new body cannot draw becomes the first choice it can (#1331): a new character has made
   * no choice the body could keep. Saved characters keep theirs, shown disabled (#635).
   */
  function fitDraftAppearance(sex: CharacterSex): void {
    const supported = appearanceOptions(sex);
    if (!supported) { return; }
    const can = (list: readonly string[], id: string) => list.some((key) => key === id);
    const hat = can(supported.headwear, characterAppearance.hat)
      ? characterAppearance.hat : HAT_OPTIONS.find((option) => can(supported.headwear, option.id))?.id;
    const hair = can(supported.hair, characterAppearance.hair)
      ? characterAppearance.hair : HAIR_OPTIONS.find((option) => can(supported.hair, option.id))?.id;
    const facialHair = can(supported.facialHair, characterAppearance.facialHair) ? characterAppearance.facialHair : "clean-shaven";
    characterAppearance = { ...characterAppearance, ...(hat ? { hat } : {}), ...(hair ? { hair } : {}), facialHair };
  }

  function setCreationMode(active: boolean): void {
    creationPanel.hidden = !active;
    discardAsked = false;
    creationDiscard.hidden = true;
    nameKeyboardPanel.hidden = true;
    padPanel = null;
    characterSelect.classList.remove("pad-panel");
    rosterPanel.hidden = active;
    selectionActions.hidden = active;
    // The one Appearance section (#411) joins the Create form while drafting; its per-character
    // saves stay with the roster, since Create itself saves the drafted look.
    if (active) {
      previousAppearanceExpanded = appearanceToggle.getAttribute("aria-expanded") === "true";
      creationAppearanceSlot.append(appearanceSection);
      appearanceToggle.setAttribute("aria-expanded", "true");
      appearancePanel.hidden = false;
    } else {
      equipmentSection.before(appearanceSection);
      appearanceToggle.setAttribute("aria-expanded", String(previousAppearanceExpanded));
      appearancePanel.hidden = !previousAppearanceExpanded;
    }
    // Outside creation every group's tab shows again; the framing follows the restored section.
    if (!active) {
      for (const tab of creatorTabs) { tab.hidden = false; }
      delete characterSelect.dataset.creationStep;
    }
    closeUpToggled = false;
    headwearPicked = false;
    syncFraming();
  }

  function syncCreationDraft(): void {
    if (!creationDraft) {
      return;
    }
    const classId = classInputs.find((input) => input.checked)?.value;
    const sex = sexInputs.find((input) => input.checked)?.value;
    if (!isCharacterClassId(classId) || !isCharacterSex(sex)) {
      return;
    }
    const start = startInputs.find((input) => input.checked)?.value;
    creationDraft = { name: creationName.value, classId, sex, ...(start === undefined ? {} : { start }) };
    fitDraftAppearance(sex);
    renderCreationReview();
    refreshSelectionPresentation();
  }

  function openCharacterCreation(): void {
    if (host.locked()) {
      return;
    }
    if (characters.length >= MAX_CHARACTER_SLOTS) {
      rosterStatus.textContent = `All ${MAX_CHARACTER_SLOTS} character slots are full.`;
      return;
    }
    rememberAppearance();
    creationDraft = { name: "", classId: "warden", sex: "male", ...(pageZone ? { start: pageZone.name } : {}) };
    characterAppearance = { ...CLASS_APPEARANCE };
    creationForm.reset();
    creationName.value = "";
    creationStatus.textContent = "";
    setCreationMode(true);
    showCreationStep(0);
    refreshSelectionPresentation();
    loadPhysique();
    openLook();
    turntable.cancel();
    host.layoutPreview();
    classInputs.find((input) => input.checked)?.focus();
  }

  function cancelCharacterCreation(): void {
    if (!creationDraft) {
      return;
    }
    creationDraft = null;
    setCreationMode(false);
    showSelected(selectedCharacter());
    createCharacterButton.focus();
  }

  function persistCreatedRoster(): boolean {
    if (!rosterStorageHealthy) {
      return false;
    }
    try {
      saveCreatedCharacters(window.localStorage, characters.filter((character) => character.id.startsWith("local-")));
      return true;
    } catch {
      rosterStorageHealthy = false;
      return false;
    }
  }

  // Storage events are ignored while a draft is open, so another tab may have
  // appended characters since this tab last read the roster. Merge the stored
  // roster before allocating an ID so this write cannot drop or reuse theirs.
  function reconcileStoredRoster(): void {
    if (!rosterStorageHealthy) {
      return;
    }
    let stored: CharacterPreview[];
    try {
      stored = loadCreatedCharacters(window.localStorage);
    } catch {
      rosterStorageHealthy = false;
      return;
    }
    characters = mergeStoredRoster(characters, stored);
  }

  function finishCharacterCreation(): void {
    if (!creationDraft) {
      return;
    }
    syncCreationDraft();
    try {
      reconcileStoredRoster();
      const character = createCharacterPreview(
        creationDraft,
        characters,
        (id) => hasRetainedCharacterSaves(window.localStorage, id) || hasOnlineCharacterId(window.localStorage, id) || hasAccountCharacter(window.localStorage, id),
      );
      characters = [...characters, character];
      const persisted = persistCreatedRoster();
      creationDraft = null;
      setCreationMode(false);
      select(character.id);
      // The drafted appearance becomes the new character's own, saved with it (#411).
      appearanceByCharacterId.set(character.id, { ...characterAppearance });
      try {
        saveCharacter(localStorage, character.id, characterAppearance);
      } catch {
        // Browser storage unavailable: the appearance lasts for this session.
      }
      forgetStoredEntryInputs();
      // The drafted physique too (#634): kept until the first entry creates the record with it.
      const draftedPhysique = physique?.editor.values;
      const storage = browserStorage();
      if (draftedPhysique && storage) {
        try { savePendingPhysique(storage, character.id, draftedPhysique); } catch { /* lasts for this session */ }
      }
      showSelected(character);
      rosterStatus.textContent = persisted
        ? `${character.name} created locally.`
        : `${character.name} created for this session only; browser roster storage is unavailable.`;
      // Ready to play at once (#1528): Enter World takes the focus when it can enter, else the new roster entry.
      const enter = document.querySelector<HTMLButtonElement>("#enter-world");
      (enter && !enter.disabled ? enter : rosterContainer.querySelector<HTMLButtonElement>(`[data-character-id="${character.id}"]`))?.focus();
    } catch (error) {
      creationStatus.textContent = error instanceof Error ? error.message : "Character could not be created.";
      creationName.focus();
    }
  }

  function syncPreviewControls(look: ViewerLook): void {
    physique?.editor.setCapabilities(host.gpu()?.creator(look.sex)?.controls ?? host.view()?.physiqueControls(look.sex) ?? []);
    const features = host.gpu()?.creator(look.sex)?.features ?? host.view()?.faceFeatures(look.sex);
    if (faceFeatures !== features && features !== undefined) { showFaceFeatures(features); }
    faceDetailEditor.show(appearanceOptions(look.sex)?.face, characterAppearance.detail);
    syncCreatorActions();
  }

  /**
   * The viewer's own look for the shared unit presenter: class, sex, headwear, hair, face and
   * physique. The picker preview draws the physique being edited, the world the saved one, and only
   * in local play: online and Battle Royale play do not carry physique yet (#634, #635).
   */
  function viewerLook(preview = false): ViewerLook {
    const character = previewCharacter();
    const local = physique !== null && !host.online() && !host.arena().selected;
    const values = local ? (preview ? physique!.editor.values : physique!.editor.savedValues) : null;
    return {
      // The face close-up shows the head bare (#1374); the chosen headwear is kept.
      classId: character.classId, sex: character.sex,
      headwear: characterAppearance.hat === "none" || (preview && bareHead()) ? null : characterAppearance.hat,
      hair: characterAppearance.hair, hairColor: characterAppearance.hairColor, face: characterAppearance.face,
      facialHair: characterAppearance.facialHair, facialHairColor: characterAppearance.facialHairColor, detail: characterAppearance.detail,
      ...(values ? { physique: physiqueLook(physique!.model, values) } : {}),
    };
  }

  /**
   * The read-only continuation label (#362): the selected local character's committed area, the
   * outpost for a first entry, or neutral copy where the page cannot know it (online, before load).
   * It never chooses where Enter World spawns.
   */
  function continuationLabel(): { area: string; copy: string; place?: string } {
    const neutral = { area: "Your last location", copy: "Continue where you left off" };
    if (host.practice()) { return { area: "Battle Royale practice", copy: "Training targets, nothing saved" }; }
    if (host.arena().selected) { return { area: "Battle Royale", copy: "Join a hosted match" }; }
    const scenario = host.scenario();
    if (scenario) { return { area: `Review scenario ${scenario.name}`, copy: "A fresh, unsaved world" }; }
    const world = host.localWorld();
    if (host.online() || !world || !localCharacters) { return neutral; }
    let committed: number | null = null;
    try {
      committed = creationDraft ? null : storedArea(localCharacters, selectedCharacter().id);
    } catch {
      return neutral;
    }
    const home = homeZone(previewCharacter());
    const area = home && home !== pageZone ? home.title : world.catalog.areas.get(committed ?? home?.area ?? FIRST_AREA);
    if (!area) { return neutral; }
    // `place`: the area Enter World's note names, the same one this label shows (#1331).
    return committed === null ? { area, copy: "Begin your journey", place: area } : { area, copy: "Continue where you left off", place: area };
  }

  /** The area the selected character enters in: its committed location's, else where the page's zone starts. */
  function startArea(): number {
    const scenarioArea = host.scenario()?.area;
    if (scenarioArea !== undefined) { return scenarioArea ?? FIRST_AREA; }
    const first = pageZone?.area ?? FIRST_AREA;
    if (!localCharacters || creationDraft || elsewhere()) {
      return first;
    }
    try {
      return storedArea(localCharacters, selectedCharacter().id) ?? first;
    } catch {
      return first;
    }
  }

  /**
   * Orders art loading by selection intent (#412): the selected character and its entry area first,
   * then the other roster characters' saved areas and the entry area's neighbours in the background.
   */
  function prefetchAreas(area: number): number[] {
    const others: number[] = [];
    if (localCharacters && !host.scenario()) {
      for (const character of characters) {
        if (!creationDraft && character.id === selectedId) { continue; }
        if (homeZone(character) !== pageZone) { continue; }
        try {
          others.push(storedArea(localCharacters, character.id) ?? pageZone?.area ?? FIRST_AREA);
        } catch {
          // An unreadable save enters where the zone starts, which is already planned.
        }
      }
    }
    return [...new Set(others)].filter((id) => id !== area);
  }


  for (const button of hatButtons) {
    button.addEventListener("click", () => {
      const style = button.dataset.hatStyle;
      if (!isHatStyle(style)) {
        return;
      }
      // The picked head style shows over the hair in the portrait until a hair choice (#1528).
      headwearPicked = true;
      applyAppearance({ ...characterAppearance, hat: style }, hatOption(style).name);
    });
  }
  for (const button of hairButtons) {
    button.addEventListener("click", () => {
      const hair = button.dataset.hairStyle;
      if (isHairStyle(hair)) { headwearPicked = false; applyAppearance({ ...characterAppearance, hair }, `${button.textContent} hair`); }
    });
  }
  for (const button of hairColorButtons) {
    button.addEventListener("click", () => {
      const hairColor = button.dataset.hairColor;
      if (isHairColor(hairColor)) { headwearPicked = false; applyAppearance({ ...characterAppearance, hairColor }, `${button.title} hair`); }
    });
  }
  for (const button of facialHairButtons) {
    button.addEventListener("click", () => {
      const facialHair = button.dataset.facialHair;
      if (isFacialHairStyle(facialHair)) { headwearPicked = false; applyAppearance({ ...characterAppearance, facialHair }, button.textContent ?? facialHair); }
    });
  }
  for (const button of facialHairColorButtons) {
    button.addEventListener("click", () => {
      const facialHairColor = button.dataset.facialHairColor;
      if (isFacialHairColor(facialHairColor)) { headwearPicked = false; applyAppearance({ ...characterAppearance, facialHairColor }, `${button.title} brows and beard`); }
    });
  }
  faceCloseUpButton.addEventListener("click", () => {
    closeUpToggled = !closeUpToggled;
    syncFraming();
  });
  // Opening or closing a stored character's Appearance section frames its open group or the whole figure again.
  appearanceToggle.addEventListener("click", () => { closeUpToggled = false; syncFraming(); });

  // The creator's groups (#1374): one tab per group of the shared layout, each with its hint and framing.
  const creatorTabs = [...document.querySelectorAll<HTMLButtonElement>("[data-creator-tab]")];
  const creatorPanels = [...document.querySelectorAll<HTMLElement>("[data-creator-group]")];
  const creatorHint = requireElement<HTMLElement>("#creator-hint");
  const creatorRandom = requireElement<HTMLButtonElement>("#creator-random");
  const creatorUndo = requireElement<HTMLButtonElement>("#creator-undo");
  let creatorGroup = "body";

  /** Opens creator group `group`: its tab, its controls and its framing (the face groups close up on the head). */
  function showCreatorGroup(group: string): void {
    creatorGroup = group;
    for (const tab of creatorTabs) {
      const selected = tab.dataset.creatorTab === group;
      tab.classList.toggle("is-selected", selected);
      tab.setAttribute("aria-selected", String(selected));
    }
    for (const panel of creatorPanels) { panel.hidden = panel.dataset.creatorGroup !== group; }
    const card = creatorLayout?.groups.find((entry) => entry.id === group);
    if (!card) { return; }
    creatorHint.textContent = card.hint;
    closeUpToggled = false;
    headwearPicked = false;
    syncFraming();
  }

  /** Takes the tabs' labels from the shared layout once the WASM module has loaded. */
  function syncCreatorTabs(): void {
    try {
      creatorLayout ??= creatorModel();
    } catch {
      return;
    }
    for (const tab of creatorTabs) {
      const card = creatorLayout.groups.find((entry) => entry.id === tab.dataset.creatorTab);
      if (card) { tab.textContent = card.label; }
    }
    showCreatorGroup(creatorGroup);
  }
  for (const tab of creatorTabs) {
    tab.addEventListener("click", () => showCreatorGroup(tab.dataset.creatorTab ?? "body"));
  }

  function openLook(): void {
    openedLook = { appearance: { ...characterAppearance }, physique: physique?.editor.savedValues ?? null };
  }

  /** Randomize needs the loaded body's options; Undo changes a look that differs from the opened one. */
  function syncCreatorActions(): void {
    const options = appearanceOptions(previewCharacter().sex);
    creatorRandom.disabled = !options?.random;
    // The body's own options arrive after its Ranger figure's: mark what it offers once they do.
    const offered = JSON.stringify([previewCharacter().sex, options?.hair, options?.facialHair, options?.headwear]);
    if (offered !== offeredOptions) {
      offeredOptions = offered;
      syncAppearanceButtons();
    }
    const values = physique?.editor.values;
    creatorUndo.disabled = !openedLook || (JSON.stringify(openedLook.appearance) === JSON.stringify(characterAppearance)
      && (!openedLook.physique || !values || openedLook.physique.every((value, index) => value === values[index])));
  }
  creatorRandom.addEventListener("click", () => {
    const random = appearanceOptions(previewCharacter().sex)?.random;
    if (!random) { return; }
    // The shared random look, only what this body offers; the viewer's headwear stays.
    const look = random(Math.floor(Math.random() * 0x1_0000_0000));
    applyAppearance({
      ...characterAppearance,
      hair: look.hair as CharacterAppearance["hair"],
      hairColor: look.hairColor as CharacterAppearance["hairColor"],
      face: look.face,
      facialHair: look.facialHair as CharacterAppearance["facialHair"],
      facialHairColor: look.facialHairColor as CharacterAppearance["facialHairColor"],
      detail: look.detail,
    }, "Random look");
    physique?.editor.commit(look.physique);
  });
  creatorUndo.addEventListener("click", () => {
    if (!openedLook) { return; }
    applyAppearance({ ...openedLook.appearance }, "Undo changes");
    if (openedLook.physique) { physique?.editor.commit(openedLook.physique); }
  });
  createCharacterButton.addEventListener("click", openCharacterCreation);
  for (const button of cancelCreationButtons) {
    button.addEventListener("click", cancelCharacterCreation);
  }
  creationName.addEventListener("input", syncCreationDraft);
  creationBack.addEventListener("click", retreatCreation);
  creationSkip.addEventListener("click", skipToName);
  creationDiscardConfirm.addEventListener("click", cancelCharacterCreation);
  creationDiscardStay.addEventListener("click", () => askDiscard(false));
  // A physical key press hands the name back to the keyboard: the on-screen one hides until the pad is used again.
  window.addEventListener("keydown", () => {
    if (!padInUse) { return; }
    padInUse = false;
    syncNameKeyboard();
  }, { capture: true });
  creationNext.addEventListener("click", advanceCreation);
  for (const input of [...classInputs, ...sexInputs]) {
    input.addEventListener("change", syncCreationDraft);
    // A radio never submits its form: Enter on a class or sex continues, as it does on the name (#1331).
    input.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" || event.repeat || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) { return; }
      event.preventDefault();
      advanceCreation();
    });
  }
  creationForm.addEventListener("submit", (event) => {
    event.preventDefault();
    if (creationStep < NAME_STEP) { advanceCreation(); }
    else { finishCharacterCreation(); }
  });
  function action(action: GameAction): void {
    switch (action) {
      case "ui.cancelCreation":
        cancelCharacterCreation();
        return;
      case "ui.previousCharacter":
      case "ui.nextCharacter":
        stepCharacter(action === "ui.nextCharacter" ? 1 : -1);
        return;
      case "ui.previousOption":
      case "ui.nextOption":
        if (!discardAsked) { stepCreationChoice(action === "ui.nextOption" ? 1 : -1); }
        return;
      case "ui.creationContinue":
        if (discardAsked) { cancelCharacterCreation(); return; }
        if (creationStep < NAME_STEP) { advanceCreation(); } else { finishCharacterCreation(); }
        return;
      case "ui.creationBack":
        if (discardAsked) {
          askDiscard(false);
        } else if (creationStep > 0) {
          retreatCreation();
        } else {
          // B on the first step asks before discarding the draft (#1331); Escape still cancels outright.
          askDiscard(true);
        }
        return;
      case "ui.keyUp":
      case "ui.keyDown":
      case "ui.keyLeft":
      case "ui.keyRight":
        nameKeyboard.move(action === "ui.keyLeft" ? -1 : action === "ui.keyRight" ? 1 : 0, action === "ui.keyUp" ? -1 : action === "ui.keyDown" ? 1 : 0);
        nameKeyboardView.render();
        return;
      case "ui.keyPress":
        pressNameKey();
        return;
      case "ui.keyDelete":
        deleteNameKey();
        return;
      case "ui.toggleAppearance":
      case "ui.creationAppearance":
        togglePadPanel(appearanceToggle, appearancePanel);
        return;
      case "ui.toggleEquipment":
        togglePadPanel(equipmentToggle, equipmentPanel);
        return;
      case "ui.panelPrevious":
      case "ui.panelNext":
        stepPadControl(action === "ui.panelNext" ? 1 : -1);
        return;
      case "ui.panelLess":
      case "ui.panelMore":
        adjustPadControl(action === "ui.panelMore" ? 1 : -1);
        return;
      case "ui.panelPress":
        pressPadControl();
        return;
      case "ui.panelClose":
        closePadPanel();
        return;
      case "ui.keyDone":
        finishCharacterCreation();
        return;
    }
  }
  window.addEventListener("storage", (event) => {
    if (event.key !== ROSTER_KEY || !rosterStorageHealthy || creationDraft) {
      return;
    }
    try {
      const currentId = selectedId;
      const created = loadCreatedCharacters(window.localStorage);
      const next = [PREVIEW_CHARACTER, ...created];
      if (!next.some((character) => character.id === currentId)) {
        return;
      }
      characters = next;
      renderRoster();
    } catch {
      rosterStorageHealthy = false;
      rosterStatus.textContent = "Saved local roster became invalid; current in-memory characters were retained.";
    }
  });
  characterSelect.addEventListener("scroll", host.layoutPreview, { passive: true });
  new ResizeObserver(host.layoutPreview).observe(previewSurface);

  /** The selected character's look, so its figure and items lead the download (#979); none if it cannot be read yet. */
  function prefetchLook(): ViewerLook | undefined {
    try {
      return viewerLook(true);
    } catch (error) {
      console.info("The selected look is not known yet; the default figure loads first.", error);
      return undefined;
    }
  }

  function start(): void {
    refreshSelectionPresentation();
    renderRoster();
    if (!rosterStorageHealthy) {
      rosterStatus.textContent = "Saved local roster could not be read; new characters will remain in this session only.";
    }
  }

  function bindPicker(characters: LocalCharacters, zones: readonly StartZone[], hosted: StartZone): void {
    localCharacters = characters;
    startZones = zones;
    pageZone = hosted;
    startInputs = zones.map(({ name }) =>
      node("input", { type: "radio", name: "characterStart", value: name, defaultChecked: name === hosted.name }));
    requireElement<HTMLElement>("#creation-start-options").replaceChildren(...zones.map(({ title }, index) =>
      node("label", { className: "sex-option" }, startInputs[index]!, node("span", {}, title))));
    for (const input of startInputs) { input.addEventListener("change", syncCreationDraft); }
    if (creationDraft) { syncCreationDraft(); }
    installPhysiqueEditor();
    renderCharacterDetails(previewCharacter(), characterAppearance);
    if (creationDraft) { renderCreationReview(); }
    renderRoster();
  }

  function afterLeave(): void {
    entryPreviews.clear();
    committedAreas.clear();
    homeZones.clear();
    creationDraft = null;
    setCreationMode(false);
    refreshSelectionPresentation();
    loadPhysique();
    openLook();
    renderRoster();
    characterSelect.scrollTop = 0;
    host.layoutPreview();
    previewSurface.focus({ preventScroll: true });
  }

  function joinCharacter(mode: "local" | "online" | "arena" | "practice" | "scenario"): JoinCharacter {
    const character = selectedCharacter();
    if (mode === "arena" || mode === "practice") { return host.arena().character(character); }
    // A never-stored local character is created with its confirmed physique. Scenarios ignore the player choice.
    const pending = mode === "local" ? pendingPhysique(character.id) : null;
    const saved = savedAppearance(character);
    const look = saved ? lookBytes(saved, pending) : null;
    return {
      id: character.id, name: character.name, classId: character.classId, sex: character.sex,
      ...(pending ? { physique: pending } : {}), ...(look ? { look } : {}),
    };
  }

  function expectedEntry() {
    const characters = localCharacters;
    const zone = pageZone;
    if (!characters || !zone || !selectedEntry()) { return null; }
    const character = selectedCharacter();
    const choice = classChoiceCodes(character);
    const { saved, pending } = storedEntryInputs(character);
    // The draft's appearance is not the selected character's.
    const { hat } = creationDraft ? appearanceByCharacterId.get(character.id) ?? characterAppearance : characterAppearance;
    const key = JSON.stringify([character.id, choice, hat, saved, pending]);
    return { key, headwear: hat, projection: () => entryProjection(characters, character.id, zone.zone, choice.classId, choice.sex,
      saved ? lookBytes(saved, pending) ?? undefined : undefined, pending ? Uint16Array.from(pending) : undefined) };
  }

  return {
    roster: { characters: () => characters, selected: () => selectedId, choose: selectCharacter },
    selectedCharacter, screen: () => ({ creating: creationDraft !== null, nameKeyboard: nameKeyboardShown(), padPanel: padPanel !== null }),
    elsewhere, start, bindPicker, refresh: refreshSelectionPresentation, renderRoster, afterLeave, syncPhysiqueAvailability,
    action, samplePadUse, continuationLabel, startArea, prefetchAreas, selectedEntry, expectedEntry, joinCharacter,
    preview: {
      turntable, closeUp: framingAmount, get framingSettled() { return framingAmount() === framingMove.to; }, get ready() { return physique !== null; },
      look: viewerLook, prefetchLook, syncControls: syncPreviewControls,
      gpuFigure: () => ({ choice: classChoiceCodes(previewCharacter()), appearance: lookBytes(characterAppearance, physique?.editor.values) }),
    },
  };
}

export type EntryController = ReturnType<typeof createEntryController>;
