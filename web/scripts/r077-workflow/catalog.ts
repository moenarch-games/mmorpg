import type {
  WorkflowEditorDocument,
  WorkflowEditorInspectorFieldDefinition,
  WorkflowEditorNodeTemplate,
  WorkflowEditorPort,
} from "@moritzbrantner/workflow-editor/core";

export const r077StageKinds = [
  "r077.terrain",
  "r077.assets",
  "r077.dress",
  "r077.verify",
  "r077.viewer",
] as const;
export const r077NodeKinds = [...r077StageKinds, "r077.number"] as const;
export type R077NodeKind = (typeof r077NodeKinds)[number];

export type R077NodeData = {
  "r077.terrain": { worksSeed: number; reliefAmplitude: number };
  "r077.assets": {
    forestNormalScale: number;
    terrainMaterial: "published" | "rebuild";
    meadowKit: "published" | "rebuild";
    grassTallHeightScale: number;
  };
  "r077.dress": { vegetationSeed: number; meadowBudget: number };
  "r077.verify": Record<string, never>;
  "r077.viewer": Record<string, never>;
  "r077.number": { value: number };
};

const defaults: R077NodeData = {
  "r077.terrain": { worksSeed: 77, reliefAmplitude: 1 },
  "r077.assets": {
    forestNormalScale: 1,
    terrainMaterial: "published",
    meadowKit: "published",
    grassTallHeightScale: 1,
  },
  "r077.dress": { vegetationSeed: 733177, meadowBudget: 3200 },
  "r077.verify": {},
  "r077.viewer": {},
  "r077.number": { value: 1 },
};

const maxSeed = 0xffffffff;
const maxReliefAmplitude = 2;
const maxForestNormalScale = 2;
const maxMeadowBudget = 3200;
const terrainMaterialOptions = [
  { value: "published", label: "Published material" },
  { value: "rebuild", label: "Rebuild from the material recipe" },
] as const;

const artifacts = {
  terrain: "Surveyed terrain",
  assets: "Prepared assets",
  candidate: "Baked district",
  verified: "Verified district",
  viewer: "Regional viewer",
};

function port(id: keyof typeof artifacts): WorkflowEditorPort {
  return {
    id,
    label: artifacts[id],
    type: {
      kind: "object",
      properties: { kind: { type: { kind: "literal", value: `r077.${id}` } } },
    },
  };
}

function inputNumber(id: string, label: string): WorkflowEditorPort {
  return { id, label, type: { kind: "number" }, optional: true, cardinality: { min: 0, max: 1 } };
}

function numberField(
  path: string,
  label: string,
  defaultValue: number,
  max: number,
  description: string,
  min = 0,
): WorkflowEditorInspectorFieldDefinition {
  return { path, label, kind: "number", defaultValue, min, max, required: true, description };
}

const templates: Record<R077NodeKind, WorkflowEditorNodeTemplate> = {
  "r077.terrain": {
    id: "r077.terrain",
    kind: "r077.terrain",
    label: "Survey terrain",
    category: "Region",
    data: defaults["r077.terrain"],
    outputs: [port("terrain")],
    inputs: [
      inputNumber("worksSeed", "Workings seed"),
      inputNumber("reliefAmplitude", "Relief amplitude"),
    ],
    inspectorFields: [
      numberField(
        "worksSeed",
        "Workings seed",
        defaults["r077.terrain"].worksSeed,
        maxSeed,
        "Whole-number seed for the quarry workings and haul network.",
      ),
      numberField(
        "reliefAmplitude",
        "Relief amplitude",
        defaults["r077.terrain"].reliefAmplitude,
        maxReliefAmplitude,
        "Scale the additional rocky relief on the slopes.",
      ),
    ],
  },
  "r077.assets": {
    id: "r077.assets",
    kind: "r077.assets",
    label: "Prepare assets",
    category: "Region",
    data: defaults["r077.assets"],
    outputs: [port("assets")],
    inputs: [
      inputNumber("forestNormalScale", "Forest normal scale"),
      inputNumber("grassTallHeightScale", "Tall grass height scale"),
    ],
    inspectorFields: [
      {
        path: "terrainMaterial",
        label: "Forest earth material",
        kind: "select",
        defaultValue: defaults["r077.assets"].terrainMaterial,
        options: [...terrainMaterialOptions],
        required: true,
      },
      numberField(
        "forestNormalScale",
        "Forest normal scale",
        defaults["r077.assets"].forestNormalScale,
        maxForestNormalScale,
        "Scale the forest normal map when rebuilding. Published material requires 1.",
      ),
      {
        path: "meadowKit",
        label: "Meadow kit",
        kind: "select",
        defaultValue: defaults["r077.assets"].meadowKit,
        required: true,
        options: [
          { value: "published", label: "Published meadow kit" },
          { value: "rebuild", label: "Rebuild from the meadow recipe" },
        ],
      },
      numberField(
        "grassTallHeightScale",
        "Tall grass height scale",
        defaults["r077.assets"].grassTallHeightScale,
        1.5,
        "Scale tall grass geometry when rebuilding. Published meadow kit requires 1.",
        0.5,
      ),
    ],
  },
  "r077.dress": {
    id: "r077.dress",
    kind: "r077.dress",
    label: "Dress the district",
    category: "Region",
    data: defaults["r077.dress"],
    outputs: [port("candidate")],
    inputs: [
      port("terrain"),
      port("assets"),
      inputNumber("vegetationSeed", "Vegetation seed"),
      inputNumber("meadowBudget", "Meadow budget"),
    ],
    inspectorFields: [
      numberField(
        "vegetationSeed",
        "Vegetation seed",
        defaults["r077.dress"].vegetationSeed,
        maxSeed,
        "Whole-number seed for vegetation placement.",
      ),
      numberField(
        "meadowBudget",
        "Meadow budget",
        defaults["r077.dress"].meadowBudget,
        maxMeadowBudget,
        "Maximum number of meadow placements along the district verges.",
      ),
    ],
  },
  "r077.verify": {
    id: "r077.verify",
    kind: "r077.verify",
    label: "Verify the district",
    category: "Region",
    data: {},
    inputs: [port("candidate")],
    outputs: [port("verified")],
  },
  "r077.viewer": {
    id: "r077.viewer",
    kind: "r077.viewer",
    label: "Build the viewer",
    category: "Region",
    data: {},
    inputs: [port("verified")],
    outputs: [port("viewer")],
  },
  "r077.number": {
    id: "r077.number",
    kind: "r077.number",
    label: "Number",
    category: "Parameters",
    data: defaults["r077.number"],
    inputs: [],
    outputs: [{ id: "value", label: "Value", type: { kind: "number" } }],
    inspectorFields: [
      numberField(
        "value",
        "Value",
        defaults["r077.number"].value,
        maxSeed,
        "Connected numbers override the stage’s own settings.",
      ),
    ],
  },
};

export const r077NodeTemplates = r077NodeKinds.map((kind) => templates[kind]);

function numberValue(value: unknown, label: string, max: number, integer = false, min = 0): number {
  if (
    typeof value !== "number" ||
    !Number.isFinite(value) ||
    value < min ||
    value > max ||
    (integer && !Number.isInteger(value))
  ) {
    throw new RangeError(
      `${label} must be ${integer ? "a whole number" : "a number"} from ${min} to ${max}.`,
    );
  }
  return value;
}

const decoders: {
  [Kind in R077NodeKind]: (record: Record<string, unknown>) => R077NodeData[Kind];
} = {
  "r077.terrain": (data) => ({
    worksSeed: numberValue(data.worksSeed, "Workings seed", maxSeed, true),
    reliefAmplitude: numberValue(data.reliefAmplitude, "Relief amplitude", maxReliefAmplitude),
  }),
  "r077.assets": (data) => {
    const { terrainMaterial, meadowKit } = data;
    if (terrainMaterial !== "published" && terrainMaterial !== "rebuild") {
      throw new RangeError("Choose a forest earth material source.");
    }
    if (meadowKit !== "published" && meadowKit !== "rebuild") {
      throw new RangeError("Choose a meadow kit source.");
    }
    const forestNormalScale = numberValue(
      data.forestNormalScale,
      "Forest normal scale",
      maxForestNormalScale,
    );
    const grassTallHeightScale = numberValue(
      data.grassTallHeightScale,
      "Tall grass height scale",
      1.5,
      false,
      0.5,
    );
    if (terrainMaterial === "published" && forestNormalScale !== 1) {
      throw new RangeError(
        "Select Rebuild from the material recipe to change forest normal scale.",
      );
    }
    if (meadowKit === "published" && grassTallHeightScale !== 1) {
      throw new RangeError(
        "Select Rebuild from the meadow recipe to change tall grass height scale.",
      );
    }
    return { terrainMaterial, forestNormalScale, meadowKit, grassTallHeightScale };
  },
  "r077.dress": (data) => ({
    vegetationSeed: numberValue(data.vegetationSeed, "Vegetation seed", maxSeed, true),
    meadowBudget: numberValue(data.meadowBudget, "Meadow budget", maxMeadowBudget, true),
  }),
  "r077.verify": () => ({}),
  "r077.viewer": () => ({}),
  "r077.number": (data) => ({ value: numberValue(data.value, "Value", maxSeed) }),
};

export function readR077NodeData<Kind extends R077NodeKind>(
  kind: Kind,
  data: unknown,
  inputs: Readonly<Record<string, unknown>> = {},
): R077NodeData[Kind] {
  if (data === null || typeof data !== "object" || Array.isArray(data)) {
    throw new TypeError(`${templates[kind].label} requires node settings.`);
  }
  for (const key of Object.keys(data)) {
    if (!Object.hasOwn(defaults[kind], key)) {
      throw new RangeError(`${templates[kind].label} has an unknown setting: ${key}.`);
    }
  }
  const resolved: Record<string, unknown> = { ...defaults[kind], ...data };
  for (const port of templates[kind].inputs ?? []) {
    if (port.optional && inputs[port.id] !== undefined) {
      resolved[port.id] = inputs[port.id];
    }
  }
  return decoders[kind](resolved);
}

export function createR077WorkflowDocument(): WorkflowEditorDocument {
  const node = (
    kind: R077NodeKind,
    id: string,
    x: number,
    y: number,
    data: Record<string, unknown> = {},
    label?: string,
  ) => {
    const template = templates[kind];
    return {
      id,
      kind,
      label: label ?? template.label,
      x,
      y,
      inputs: template.inputs ?? [],
      outputs: template.outputs ?? [],
      data: { ...defaults[kind], ...data },
    };
  };
  return {
    nodes: [
      node("r077.number", "relief", 24, 96, { value: 1 }, "Relief amplitude"),
      node("r077.number", "meadow", 368, 608, { value: maxMeadowBudget }, "Meadow budget"),
      node("r077.terrain", "terrain", 368, 82),
      node("r077.assets", "assets", 368, 355),
      node("r077.dress", "dress", 712, 190),
      node("r077.verify", "verify", 1056, 190),
      node("r077.viewer", "viewer", 1400, 190),
    ],
    edges: [
      {
        id: "relief-to-terrain",
        sourceNodeId: "relief",
        sourcePortId: "value",
        targetNodeId: "terrain",
        targetPortId: "reliefAmplitude",
      },
      {
        id: "meadow-to-dress",
        sourceNodeId: "meadow",
        sourcePortId: "value",
        targetNodeId: "dress",
        targetPortId: "meadowBudget",
      },
      {
        id: "terrain-to-dress",
        sourceNodeId: "terrain",
        sourcePortId: "terrain",
        targetNodeId: "dress",
        targetPortId: "terrain",
      },
      {
        id: "assets-to-dress",
        sourceNodeId: "assets",
        sourcePortId: "assets",
        targetNodeId: "dress",
        targetPortId: "assets",
      },
      {
        id: "dress-to-verify",
        sourceNodeId: "dress",
        sourcePortId: "candidate",
        targetNodeId: "verify",
        targetPortId: "candidate",
      },
      {
        id: "verified-to-viewer",
        sourceNodeId: "verify",
        sourcePortId: "verified",
        targetNodeId: "viewer",
        targetPortId: "verified",
      },
    ],
    viewport: { x: 8, y: 24, zoom: 0.72 },
  };
}
