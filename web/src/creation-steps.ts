import type { CreationStepCard, CreatorFraming } from "./world/character-picker";

/**
 * The five creation steps (#1528, `mmorpg_client_model::creator::CreationStep`): the class, the body, the face, the hair,
 * then the name with a review. The page reads the shared layout's (`creatorModel().steps`) once the WASM module has
 * loaded; this same list serves before, and `tests/creation-steps.test.ts` keeps the two equal.
 */
export const CREATION_STEPS: readonly CreationStepCard[] = [
  { id: "class", label: "Class", title: "Choose your class", hint: "Your calling sets your abilities and starter gear", groups: [], framing: "full-body", optional: false },
  { id: "body", label: "Body", title: "Choose your body", hint: "Same stature for everyone; shape is cosmetic only", groups: ["body"], framing: "full-body", optional: true },
  { id: "face", label: "Face", title: "Shape the face", hint: "A close-up of the head; drag to turn it", groups: ["face", "eyes", "nose-mouth", "skin"], framing: "face", optional: true },
  { id: "hair", label: "Hair", title: "Hair & facial hair", hint: "Hidden under hood and helm; beards stay", groups: ["hair"], framing: "portrait", optional: true },
  { id: "review", label: "Name", title: "Begin your story", hint: "Name your hero and check the look", groups: [], framing: "full-body", optional: false },
];

/** The shared close-up amounts (`creator::Framing::close_up`): the whole figure 0, the face 1. */
export const FRAMING_AMOUNT: Readonly<Record<CreatorFraming, number>> = { "full-body": 0, portrait: 0.7, face: 1 };
