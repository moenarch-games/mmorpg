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
const dressToolIds = ["hamlet", "woodland", "groundcover"] as const;
export const r077ToolKinds = dressToolIds.map((id) => `r077.${id}` as const);
export const r077NodeKinds = [...r077StageKinds, ...r077ToolKinds, "r077.number"] as const;
export type R077NodeKind = (typeof r077NodeKinds)[number];

const grassMixOptions = [
  { value: "habitat", label: "Match habitat" },
  { value: "short", label: "Short turf" },
  { value: "tall", label: "Tall grass" },
  { value: "dry", label: "Dry grass" },
  { value: "clumps", label: "Grass clumps" },
] as const;

export type R077NodeData = {
  "r077.terrain": { worksSeed: number; reliefAmplitude: number };
  "r077.assets": {
    forestNormalScale: number;
    terrainMaterial: "published" | "rebuild";
    meadowKit: "published" | "rebuild";
    grassTallHeightScale: number;
    grassDryness: number;
  };
  "r077.dress": { vegetationSeed: number; meadowBudget: number };
  "r077.verify": Record<string, never>;
  "r077.viewer": Record<string, never>;
  "r077.hamlet": {
    hamletSize: number;
    fencedYards: boolean;
    includeTower: boolean;
    includeHut: boolean;
  };
  "r077.woodland": {
    woodlandDensity: number;
    shrubBudget: number;
    coniferShare: number;
    fernDensity: number;
  };
  "r077.groundcover": {
    grassDensity: number;
    grassMix: (typeof grassMixOptions)[number]["value"];
    flowersEnabled: boolean;
    grassPatchScale: number;
  };
  "r077.number": { value: number };
};

export const r077GroundcoverDefaults = {
  grassDensity: 1,
  grassMix: "habitat",
  flowersEnabled: true,
  grassPatchScale: 1,
} as const satisfies R077NodeData["r077.groundcover"];

export const r077UnwiredDressTools = {
  hamletSize: 0,
  woodlandDensity: 100,
  shrubBudget: 0,
  coniferShare: 25,
  fernDensity: 100,
  ...r077GroundcoverDefaults,
} as const;

const defaults: R077NodeData = {
  "r077.terrain": { worksSeed: 77, reliefAmplitude: 1 },
  "r077.assets": {
    forestNormalScale: 1,
    terrainMaterial: "published",
    meadowKit: "published",
    grassTallHeightScale: 1,
    grassDryness: 0,
  },
  "r077.dress": { vegetationSeed: 733177, meadowBudget: 3200 },
  "r077.verify": {},
  "r077.viewer": {},
  "r077.hamlet": { hamletSize: 2, fencedYards: true, includeTower: true, includeHut: true },
  "r077.woodland": {
    woodlandDensity: r077UnwiredDressTools.woodlandDensity,
    shrubBudget: 160,
    coniferShare: r077UnwiredDressTools.coniferShare,
    fernDensity: r077UnwiredDressTools.fernDensity,
  },
  "r077.groundcover": r077GroundcoverDefaults,
  "r077.number": { value: 1 },
};

const maxSeed = 0xffffffff;
const maxReliefAmplitude = 2;
const maxForestNormalScale = 2;
const maxMeadowBudget = 3200;
const maxHamletSize = 3;
const maxWoodlandDensity = 150;
const maxShrubBudget = 400;
const maxGrassDensity = 2;
const minGrassPatchScale = 0.5;
const maxGrassPatchScale = 1.5;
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
  hamlet: "Hamlet plan",
  woodland: "Woodland plan",
  groundcover: "Grass plan",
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

const optionalDressTools: WorkflowEditorPort[] = dressToolIds.map((id) => ({
  ...port(id),
  optional: true,
  cardinality: { min: 0, max: 1 },
}));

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

function booleanField(
  path: string,
  label: string,
  defaultValue: boolean,
): WorkflowEditorInspectorFieldDefinition {
  return { path, label, kind: "boolean", defaultValue };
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
      numberField(
        "grassDryness",
        "Grass dryness",
        defaults["r077.assets"].grassDryness,
        1,
        "Blend the grass palette toward straw when rebuilding. Published meadow kit requires 0.",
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
      ...optionalDressTools,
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
  "r077.hamlet": {
    id: "r077.hamlet",
    kind: "r077.hamlet",
    label: "Plan the hamlet",
    category: "District tools",
    data: defaults["r077.hamlet"],
    inputs: [],
    outputs: [port("hamlet")],
    inspectorFields: [
      numberField(
        "hamletSize",
        "Hamlet size",
        defaults["r077.hamlet"].hamletSize,
        maxHamletSize,
        "Number of buildings to add to the outlying hamlet. Set to 0 to omit the hamlet.",
      ),
      booleanField("fencedYards", "Fenced yards", defaults["r077.hamlet"].fencedYards),
      booleanField("includeTower", "Include tower", defaults["r077.hamlet"].includeTower),
      booleanField("includeHut", "Include hut", defaults["r077.hamlet"].includeHut),
    ],
  },
  "r077.woodland": {
    id: "r077.woodland",
    kind: "r077.woodland",
    label: "Plan the woodland",
    category: "District tools",
    data: defaults["r077.woodland"],
    inputs: [],
    outputs: [port("woodland")],
    inspectorFields: [
      numberField(
        "woodlandDensity",
        "Woodland density (%)",
        defaults["r077.woodland"].woodlandDensity,
        maxWoodlandDensity,
        "100% keeps the original woodland population. Higher values add trees at suitable sites.",
      ),
      numberField(
        "shrubBudget",
        "Shrub budget",
        defaults["r077.woodland"].shrubBudget,
        maxShrubBudget,
        "Maximum number of shrub placements. Set to 0 to omit shrubs.",
      ),
      numberField(
        "coniferShare",
        "Conifer share (%)",
        defaults["r077.woodland"].coniferShare,
        100,
        "Share of woodland trees to dress as conifers.",
      ),
      numberField(
        "fernDensity",
        "Fern density (%)",
        defaults["r077.woodland"].fernDensity,
        100,
        "100% keeps the original fern density. Lower values leave more ground clear.",
      ),
    ],
  },
  "r077.groundcover": {
    id: "r077.groundcover",
    kind: "r077.groundcover",
    label: "Plan the grass",
    category: "District tools",
    data: defaults["r077.groundcover"],
    inputs: [],
    outputs: [port("groundcover")],
    inspectorFields: [
      numberField(
        "grassDensity",
        "Grass density",
        r077GroundcoverDefaults.grassDensity,
        maxGrassDensity,
        "Multiply the usual number of grass placements. Set to 0 to omit grass.",
      ),
      {
        path: "grassMix",
        label: "Grass mix",
        kind: "select",
        required: true,
        defaultValue: r077GroundcoverDefaults.grassMix,
        options: [...grassMixOptions],
      },
      booleanField("flowersEnabled", "Include flowers", r077GroundcoverDefaults.flowersEnabled),
      numberField(
        "grassPatchScale",
        "Grass patch scale",
        r077GroundcoverDefaults.grassPatchScale,
        maxGrassPatchScale,
        "Scale the spread of a grass patch.",
        minGrassPatchScale,
      ),
    ],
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

export function upgradeR077WorkflowDocument<NodeData, EdgeData>(
  document: WorkflowEditorDocument<NodeData, EdgeData>,
): WorkflowEditorDocument<NodeData, EdgeData> {
  const nodes = document.nodes.map((node) => {
    if (node.kind !== "r077.dress") {
      return node;
    }
    const inputs = node.inputs ?? [];
    const missing = optionalDressTools.filter(
      (port) => !inputs.some((input) => input.id === port.id),
    );
    return missing.length ? { ...node, inputs: [...inputs, ...missing] } : node;
  });
  return nodes.some((node, index) => node !== document.nodes[index])
    ? { ...document, nodes }
    : document;
}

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

function booleanValue(value: unknown, label: string): boolean {
  if (typeof value !== "boolean") {
    throw new TypeError(`${label} must be true or false.`);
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
    const grassDryness = numberValue(data.grassDryness, "Grass dryness", 1);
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
    if (meadowKit === "published" && grassDryness !== 0) {
      throw new RangeError("Select Rebuild from the meadow recipe to change grass dryness.");
    }
    return { terrainMaterial, forestNormalScale, meadowKit, grassTallHeightScale, grassDryness };
  },
  "r077.dress": (data) => ({
    vegetationSeed: numberValue(data.vegetationSeed, "Vegetation seed", maxSeed, true),
    meadowBudget: numberValue(data.meadowBudget, "Meadow budget", maxMeadowBudget, true),
  }),
  "r077.verify": () => ({}),
  "r077.viewer": () => ({}),
  "r077.hamlet": (data) => ({
    hamletSize: numberValue(data.hamletSize, "Hamlet size", maxHamletSize, true),
    fencedYards: booleanValue(data.fencedYards, "Fenced yards"),
    includeTower: booleanValue(data.includeTower, "Include tower"),
    includeHut: booleanValue(data.includeHut, "Include hut"),
  }),
  "r077.woodland": (data) => ({
    woodlandDensity: numberValue(
      data.woodlandDensity,
      "Woodland density",
      maxWoodlandDensity,
      true,
    ),
    shrubBudget: numberValue(data.shrubBudget, "Shrub budget", maxShrubBudget, true),
    coniferShare: numberValue(data.coniferShare, "Conifer share", 100, true),
    fernDensity: numberValue(data.fernDensity, "Fern density", 100, true),
  }),
  "r077.groundcover": (data) => {
    const mix = grassMixOptions.find((option) => option.value === data.grassMix);
    if (!mix) {
      throw new RangeError("Choose a grass mix.");
    }
    return {
      grassDensity: numberValue(data.grassDensity, "Grass density", maxGrassDensity),
      grassMix: mix.value,
      flowersEnabled: booleanValue(data.flowersEnabled, "Include flowers"),
      grassPatchScale: numberValue(
        data.grassPatchScale,
        "Grass patch scale",
        maxGrassPatchScale,
        false,
        minGrassPatchScale,
      ),
    };
  },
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
    if (port.optional && port.type.kind === "number" && inputs[port.id] !== undefined) {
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
      node("r077.terrain", "terrain", 368, 30),
      node("r077.assets", "assets", 368, 267),
      node("r077.hamlet", "hamlet", 368, 504),
      node("r077.woodland", "woodland", 368, 680),
      node("r077.groundcover", "groundcover", 368, 856),
      node("r077.number", "meadow", 368, 1032, { value: maxMeadowBudget }, "Meadow budget"),
      node("r077.dress", "dress", 712, 249),
      node("r077.verify", "verify", 1056, 249),
      node("r077.viewer", "viewer", 1400, 249),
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
        id: "hamlet-to-dress",
        sourceNodeId: "hamlet",
        sourcePortId: "hamlet",
        targetNodeId: "dress",
        targetPortId: "hamlet",
      },
      {
        id: "woodland-to-dress",
        sourceNodeId: "woodland",
        sourcePortId: "woodland",
        targetNodeId: "dress",
        targetPortId: "woodland",
      },
      {
        id: "groundcover-to-dress",
        sourceNodeId: "groundcover",
        sourcePortId: "groundcover",
        targetNodeId: "dress",
        targetPortId: "groundcover",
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
    viewport: { x: 8, y: 8, zoom: 0.55 },
  };
}
