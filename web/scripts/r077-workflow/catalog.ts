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
const dressToolIds = ["hamlet", "woodland", "groundcover", "hayMeadow"] as const;
export const r077ToolKinds = dressToolIds.map((id) => `r077.${id}` as const);
export const r077NodeKinds = [...r077StageKinds, ...r077ToolKinds, "r077.garden", "r077.growth", "r077.crown", "r077.foliage", "r077.shrubGrowth", "r077.furniture", "r077.number"] as const;
export type R077NodeKind = (typeof r077NodeKinds)[number];

const grassMixOptions = [
  { value: "habitat", label: "Match habitat" },
  { value: "short", label: "Short blades" },
  { value: "tall", label: "Tall blades" },
  { value: "dry", label: "Dry-site blades" },
  { value: "clumps", label: "Clumping blades" },
] as const;

const houseForms = [
  { value: "mixed", label: "Mixed timber houses" },
  { value: "cottage", label: "Cottage" },
  { value: "longhouse", label: "Longhouse" },
  { value: "gabled", label: "Gabled house" },
] as const;

const longhouseLengths = [
  { value: "8m", label: "8 m · Four bays" },
  { value: "10m", label: "10 m · Five bays" },
  { value: "12m", label: "12 m · Six bays" },
] as const;

const houseAttachments = [
  { value: "none", label: "Main house only" },
  { value: "side-porch", label: "Covered work porch" },
  { value: "side-workroom", label: "Enclosed side workroom" },
] as const;
const workroomUses = [
  { value: "empty", label: "Empty workroom" },
  { value: "weaving", label: "Weaving room" },
] as const;

const houseFloors = [
  { value: "earth", label: "Earth" },
  { value: "planks", label: "Timber planks" },
] as const;

const houseFoundations = [
  { value: "stock", label: "Standard stone plinth" },
  { value: "stepped", label: "Stepped hillside stone" },
] as const;

const houseEntries = [
  { value: "family", label: "From house family" },
  { value: "flush", label: "Flush with the façade" },
  { value: "recessed", label: "Recessed doorway" },
] as const;

const houseRoofs = [
  { value: "family", label: "From house family" },
  { value: "shingle", label: "Timber shingles" },
  { value: "slate", label: "Slate" },
] as const;

export type R077NodeData = {
  "r077.terrain": {
    worksSeed: number;
    reliefAmplitude: number;
    quarryCutDepth: number;
    waterBedDepth: number;
    shorelineTrim: number;
  };
  "r077.assets": {
    forestNormalScale: number;
    terrainMaterial: "published" | "rebuild";
    oldGrowthKit: "published" | "rebuild";
  };
  "r077.dress": { vegetationSeed: number; meadowBudget: number };
  "r077.verify": Record<string, never>;
  "r077.viewer": { shingleVariation: number };
  "r077.garden": { bedPairs: number; cropSeed: number };
  "r077.hayMeadow": { hayMeadow: boolean; haystacks: number; meadowSize: number; mownPercent: number };
  "r077.growth": { seedOffset: number; branchAngleMultiplier: number; includeAlders: boolean };
  "r077.crown": { startsAt: number; shiftX: number; shiftY: number; width: number };
  "r077.foliage": { clusterSpread: number; spreadVariation: number; foliageDensity: number; leafDroop: number; droopVariation: number };
  "r077.shrubGrowth": { seedOffset: number; spreadMultiplier: number };
  "r077.furniture": { length: number; width: number; seed: number; runner: boolean };
  "r077.hamlet": {
    houseForm: (typeof houseForms)[number]["value"];
    longhouseLength: (typeof longhouseLengths)[number]["value"];
    houseFloor: (typeof houseFloors)[number]["value"];
    houseFoundation: (typeof houseFoundations)[number]["value"];
    furnishHouses: boolean;
    houseHearth: boolean;
    furnitureSeed: number;
    houseEntry: (typeof houseEntries)[number]["value"];
    houseAttachment: (typeof houseAttachments)[number]["value"];
    workroomUse: (typeof workroomUses)[number]["value"];
    houseRoof: (typeof houseRoofs)[number]["value"];
    houseSeed: number;
    hamletSize: number;
    fencedYards: boolean;
    includeTower: boolean;
    includeHut: boolean;
  };
  "r077.woodland": {
    woodlandDensity: number;
    standVariation: number;
    settlementTreeBudget: number;
    shrubBudget: number;
    streamsideShrubShare: number;
    coniferShare: number;
    coniferDetailBudget: number;
    broadleafDetailBudget: number;
    grownWoodlandCover: number;
    alderCover: number;
    oldGrowthDetailReach: number;
    fernDensity: number;
    forestFloorBudget: number;
  };
  "r077.groundcover": {
    grassDensity: number;
    grassMix: (typeof grassMixOptions)[number]["value"];
    flowersEnabled: boolean;
    grassPatchScale: number;
    woodlandGrassCover: number;
    hillsideGrassCover: number;
    groundEcology: number;
  };
  "r077.number": { value: number };
};

export const r077GroundcoverDefaults = {
  grassDensity: 1,
  grassMix: "habitat",
  flowersEnabled: true,
  grassPatchScale: 1,
  woodlandGrassCover: 0,
  hillsideGrassCover: 0,
  groundEcology: 0,
} as const satisfies R077NodeData["r077.groundcover"];

export const r077UnwiredDressTools = {
  hamletSize: 0,
  houseHearth: false,
  woodlandDensity: 100,
  standVariation: 0,
  settlementTreeBudget: 0,
  shrubBudget: 0,
  streamsideShrubShare: 0,
  coniferShare: 25,
  coniferDetailBudget: 0,
  broadleafDetailBudget: 0,
  grownWoodlandCover: 0,
  alderCover: 0,
  oldGrowthDetailReach: 0,
  fernDensity: 100,
  forestFloorBudget: 0,
  ...r077GroundcoverDefaults,
} as const;

const defaults: R077NodeData = {
  "r077.terrain": { worksSeed: 77, reliefAmplitude: 1, quarryCutDepth: 0, waterBedDepth: 0, shorelineTrim: 0 },
  "r077.assets": {
    forestNormalScale: 1,
    terrainMaterial: "published",
    oldGrowthKit: "published",
  },
  "r077.dress": { vegetationSeed: 733177, meadowBudget: 3200 },
  "r077.verify": {},
  "r077.viewer": { shingleVariation: 0.6 },
  "r077.garden": { bedPairs: 2, cropSeed: 1402 },
  "r077.hayMeadow": { hayMeadow: true, haystacks: 3, meadowSize: 1, mownPercent: 40 },
  "r077.growth": { seedOffset: 0, branchAngleMultiplier: 1, includeAlders: false },
  "r077.crown": { startsAt: 0.18, shiftX: 0, shiftY: 0, width: 1 },
  "r077.foliage": { clusterSpread: 1, spreadVariation: 0, foliageDensity: 1, leafDroop: 0, droopVariation: 0 },
  "r077.shrubGrowth": { seedOffset: 0, spreadMultiplier: 1 },
  "r077.furniture": { length: 1.4, width: 0.72, seed: 1402, runner: false },
  "r077.hamlet": { houseForm: "mixed", longhouseLength: "10m", houseAttachment: "none", workroomUse: "empty", houseEntry: "flush", houseFloor: "earth", houseFoundation: "stock", furnishHouses: false, houseHearth: false, furnitureSeed: 0, houseRoof: "family", houseSeed: 1402, hamletSize: 2, fencedYards: true, includeTower: true, includeHut: true },
  "r077.woodland": {
    woodlandDensity: r077UnwiredDressTools.woodlandDensity,
    standVariation: r077UnwiredDressTools.standVariation,
    settlementTreeBudget: r077UnwiredDressTools.settlementTreeBudget,
    shrubBudget: 160,
    streamsideShrubShare: r077UnwiredDressTools.streamsideShrubShare,
    coniferShare: r077UnwiredDressTools.coniferShare,
    coniferDetailBudget: r077UnwiredDressTools.coniferDetailBudget,
    broadleafDetailBudget: r077UnwiredDressTools.broadleafDetailBudget,
    grownWoodlandCover: r077UnwiredDressTools.grownWoodlandCover,
    alderCover: r077UnwiredDressTools.alderCover,
    oldGrowthDetailReach: r077UnwiredDressTools.oldGrowthDetailReach,
    fernDensity: r077UnwiredDressTools.fernDensity,
    forestFloorBudget: r077UnwiredDressTools.forestFloorBudget,
  },
  "r077.groundcover": r077GroundcoverDefaults,
  "r077.number": { value: 1 },
};

const maxSeed = 0xffffffff;
const maxReliefAmplitude = 2;
const maxQuarryCutDepth = 6;
const maxWaterBedDepth = 3;
const maxShorelineTrim = 10;
const maxForestNormalScale = 2;
const maxMeadowBudget = 3200;
const maxHaystacks = 5;
const minMeadowSize = 0.8;
const maxMeadowSize = 1.4;
const maxHamletSize = 3;
const tableLengthRange = { min: 1, max: 2.6 };
const tableWidthRange = { min: 0.6, max: 1.2 };
const maxWoodlandDensity = 150;
const maxShrubBudget = 400;
const maxSettlementTreeBudget = 16;
const maxConiferDetailBudget = 64;
const maxBroadleafDetailBudget = 192;
const maxOldGrowthDetailReach = 1000;
const maxForestFloorBudget = 2400;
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
  growth: "Tree growth settings",
  crown: "Crown shape",
  foliage: "Foliage shape",
  shrubGrowth: "Shrub growth settings",
  furniture: "Cottage table recipe",
  candidate: "Baked district",
  verified: "Verified district",
  viewer: "Regional viewer",
  hamlet: "Hamlet plan",
  woodland: "Woodland plan",
  groundcover: "Grass plan",
  hayMeadow: "Hay meadow plan",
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

const cropSeedInput = inputNumber("cropSeed", "Crop seed");
const mownAreaInput = inputNumber("mownPercent", "Mown area (%)");
const quarryDepthInput = inputNumber("quarryCutDepth", "Quarry cut depth");
const waterBedDepthInput = inputNumber("waterBedDepth", "Water bed depth");
const shorelineTrimLabel = "Shoreline trim (m)";
const shorelineTrimInput = inputNumber("shorelineTrim", shorelineTrimLabel);

const growthInput: WorkflowEditorPort = { ...port("growth"), optional: true, cardinality: { min: 0, max: 1 } };
const broadleafInputs: WorkflowEditorPort[] = [
  { ...port("crown"), id: "oakCrown", label: "Oak crown", optional: true, cardinality: { min: 0, max: 1 } },
  { ...port("crown"), id: "beechCrown", label: "Beech crown", optional: true, cardinality: { min: 0, max: 1 } },
  { ...port("foliage"), id: "oakFoliage", label: "Oak foliage", optional: true, cardinality: { min: 0, max: 1 } },
  { ...port("foliage"), id: "beechFoliage", label: "Beech foliage", optional: true, cardinality: { min: 0, max: 1 } },
];

const shrubGrowthInput: WorkflowEditorPort = { ...port("shrubGrowth"), optional: true, cardinality: { min: 0, max: 1 } };
const cottageTableInput: WorkflowEditorPort = { ...port("furniture"), optional: true, cardinality: { min: 0, max: 1 } };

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
      quarryDepthInput,
      waterBedDepthInput,
      shorelineTrimInput,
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
      numberField(
        "quarryCutDepth",
        "Quarry cut depth (m)",
        defaults["r077.terrain"].quarryCutDepth,
        maxQuarryCutDepth,
        "Cut two working levels into the surveyed hillside. Zero keeps the original quarry pads.",
      ),
      numberField(
        "waterBedDepth",
        "Water bed depth (m)",
        defaults["r077.terrain"].waterBedDepth,
        maxWaterBedDepth,
        "Lower the terrain beneath streams and pools. Zero keeps the original bed.",
      ),
      numberField(
        "shorelineTrim",
        shorelineTrimLabel,
        defaults["r077.terrain"].shorelineTrim,
        maxShorelineTrim,
        "Trim shoreline corners with quadratic curves. Zero keeps the original atlas outline.",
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
    inputs: [inputNumber("forestNormalScale", "Forest normal scale"), growthInput, shrubGrowthInput],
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
        path: "oldGrowthKit",
        label: "Ancient trees and forest floor",
        kind: "select",
        defaultValue: defaults["r077.assets"].oldGrowthKit,
        options: [
          { value: "published", label: "Published old-growth kit" },
          { value: "rebuild", label: "Rebuild in Blender" },
        ],
        required: true,
        description: "Use the Asset Tooling old-growth recipe for ancient oak, beech, yew and forest-floor assets.",
      },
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
    data: defaults["r077.viewer"],
    inspectorFields: [numberField("shingleVariation", "Shingle variation", 0.6, 1, "Vary the tone of individual timber shingles. Zero uses the original material.")],
    inputs: [port("verified")],
    outputs: [port("viewer")],
  },
  "r077.growth": {
    id: "r077.growth",
    kind: "r077.growth",
    label: "Grow broadleaf trees",
    category: "Asset tools",
    data: defaults["r077.growth"],
    inputs: [inputNumber("seedOffset", "Growth seed offset"), ...broadleafInputs],
    outputs: [port("growth")],
    inspectorFields: [
      numberField("seedOffset", "Growth seed offset", 0, 1000000, "Change individual trees while preserving their species recipes."),
      numberField("branchAngleMultiplier", "Branch angle multiplier", 1, 1.2, "Multiply each species' branching angle during seasonal growth.", 0.6),
      booleanField("includeAlders", "Include alders", defaults["r077.growth"].includeAlders),
    ],
  },
  "r077.crown": {
    id: "r077.crown",
    kind: "r077.crown",
    label: "Shape a tree crown",
    category: "Asset tools",
    data: defaults["r077.crown"],
    inputs: [],
    outputs: [port("crown")],
    inspectorFields: [
      numberField("startsAt", "Start height fraction", 0.18, 0.9, "The part of the tree below this height stays in place."),
      numberField("shiftX", "Crown shift X (m)", 0, 20, "Shift the upper crown along local X.", -20),
      numberField("shiftY", "Crown shift Y (m)", 0, 20, "Shift the upper crown along local Y in Blender.", -20),
      numberField("width", "Crown width scale", 1, 1.7, "Scale the width of the crown around the trunk.", 0.5),
    ],
  },
  "r077.foliage": {
    id: "r077.foliage",
    kind: "r077.foliage",
    label: "Shape leaf clusters",
    category: "Asset tools",
    data: defaults["r077.foliage"],
    inputs: [],
    outputs: [port("foliage")],
    inspectorFields: [
      numberField("clusterSpread", "Cluster spread", 1, 3, "Scale each cluster around the bud where it grew.", 0.1),
      numberField("spreadVariation", "Spread variation", 0, 0.9, "Vary the spread by up to this fraction in either direction."),
      numberField("foliageDensity", "Foliage density", 1, 1, "Keep a seeded share of whole leaf clusters.", 0.25),
      numberField("leafDroop", "Leaf droop (°)", 0, 90, "Tilt each cluster around its bud. Positive angles tilt down.", -90),
      numberField("droopVariation", "Droop variation (°)", 0, 90, "Vary the tilt independently for each cluster."),
    ],
  },
  "r077.shrubGrowth": {
    id: "r077.shrubGrowth",
    kind: "r077.shrubGrowth",
    label: "Grow woodland shrubs",
    category: "Asset tools",
    data: defaults["r077.shrubGrowth"],
    inputs: [inputNumber("seedOffset", "Growth seed offset")],
    outputs: [port("shrubGrowth")],
    inspectorFields: [
      numberField("seedOffset", "Growth seed offset", 0, 10000, "Vary shrub growth seeds.", -10000),
      numberField("spreadMultiplier", "Spread multiplier", 1, 1.35, "Scale the shrub canopy spread.", 0.75),
    ],
  },
  "r077.garden": {
    id: "r077.garden",
    kind: "r077.garden",
    label: "Fit a kitchen garden",
    category: "District tools",
    data: defaults["r077.garden"],
    inputs: [port("hamlet"), inputNumber("bedPairs", "Bed pairs"), cropSeedInput],
    outputs: [port("hamlet")],
    inspectorFields: [
      numberField("bedPairs", "Bed pairs", 2, 3, "Place one vegetable bed on each side of the garden path per pair. Zero omits the garden."),
      numberField("cropSeed", cropSeedInput.label, defaults["r077.garden"].cropSeed, maxSeed, "Vary the crops in each bed while keeping the fitted bed positions."),
    ],
  },
  "r077.furniture": {
    id: "r077.furniture",
    kind: "r077.furniture",
    label: "Make a plank table",
    category: "Asset tools",
    data: defaults["r077.furniture"],
    inputs: [inputNumber("length", "Table length (m)"), inputNumber("width", "Table width (m)"), inputNumber("seed", "Timber seed")],
    outputs: [port("furniture")],
    inspectorFields: [
      numberField("length", "Table length (m)", defaults["r077.furniture"].length, tableLengthRange.max,
        "The cottage fitter checks floor clearance around the resulting mesh.", tableLengthRange.min),
      numberField("width", "Table width (m)", defaults["r077.furniture"].width, tableWidthRange.max,
        "Measure across the planks.", tableWidthRange.min),
      numberField("seed", "Timber seed", defaults["r077.furniture"].seed, maxSeed, "Vary plank edges and joinery."),
      booleanField("runner", "Woven runner", defaults["r077.furniture"].runner),
    ],
  },
  "r077.hayMeadow": {
    id: "r077.hayMeadow",
    kind: "r077.hayMeadow",
    label: "Fit a hay meadow",
    category: "District tools",
    data: defaults["r077.hayMeadow"],
    inputs: [inputNumber("haystacks", "Haystacks"), inputNumber("meadowSize", "Meadow size scale"), mownAreaInput],
    outputs: [port("hayMeadow")],
    inspectorFields: [
      booleanField("hayMeadow", "Include hay meadow", defaults["r077.hayMeadow"].hayMeadow),
      numberField("haystacks", "Haystacks", defaults["r077.hayMeadow"].haystacks, maxHaystacks, "Number of haystacks inside the fitted meadow.", 1),
      numberField("meadowSize", "Meadow size scale", defaults["r077.hayMeadow"].meadowSize, maxMeadowSize, "Scale the length and width of the field before fitting it to the terrain.", minMeadowSize),
      numberField("mownPercent", mownAreaInput.label, defaults["r077.hayMeadow"].mownPercent, 100, "Percent of the field to mow into strips. Use 0 for standing grass and 100 to cut the whole field."),
    ],
  },
  "r077.hamlet": {
    id: "r077.hamlet",
    kind: "r077.hamlet",
    label: "Plan the hamlet",
    category: "District tools",
    data: defaults["r077.hamlet"],
    inputs: [cottageTableInput],
    outputs: [port("hamlet")],
    inspectorFields: [
      numberField(
        "hamletSize",
        "Hamlet size",
        defaults["r077.hamlet"].hamletSize,
        maxHamletSize,
        "Number of buildings to add to the outlying hamlet. Set to 0 to omit the hamlet.",
      ),
      { path: "houseForm", label: "House form", kind: "select", defaultValue: "mixed", options: [...houseForms], required: true },
      { path: "longhouseLength", label: "Longhouse length", kind: "select", defaultValue: defaults["r077.hamlet"].longhouseLength,
        options: [...longhouseLengths], required: true, description: "Change the number of 2 m wall and roof bays on longhouses, including in mixed hamlets." },
      { path: "houseAttachment", label: "House footprint", kind: "select", defaultValue: "none", options: [...houseAttachments], required: true },
      { path: "workroomUse", label: "Side workroom use", kind: "select", defaultValue: "empty", options: [...workroomUses],
        required: true, description: "Fit a loom and spinning wheel in an enclosed side workroom with timber planks." },
      { path: "houseFloor", label: "Interior floor", kind: "select", defaultValue: "earth", options: [...houseFloors], required: true },
      booleanField("furnishHouses", "Furnish the houses", defaults["r077.hamlet"].furnishHouses),
      { ...booleanField("houseHearth", "Fit a cooking hearth", defaults["r077.hamlet"].houseHearth),
        description: "Add a cooking hearth to each furnished house." },
      numberField("furnitureSeed", "Furniture seed", 0, maxSeed, "Vary furniture placement. Zero uses the house seed."),
      { path: "houseFoundation", label: "House foundation", kind: "select", defaultValue: "stock",
        options: [...houseFoundations], required: true, description: "Fit deeper stone courses where the terrain drops away from the house." },
      { path: "houseEntry", label: "Front entrance", kind: "select", defaultValue: "flush", options: [...houseEntries], required: true },
      { path: "houseRoof", label: "Roof covering", kind: "select", defaultValue: "family", options: [...houseRoofs], required: true },
      numberField("houseSeed", "House seed", 1402, maxSeed, "Vary framing and openings independently of the terrain and trees."),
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
        "standVariation",
        "Woodland stand variation (%)",
        defaults["r077.woodland"].standVariation,
        100,
        "Shape ordinary mixed woodland into patches of young trees, established trees and openings. Zero uses the original distribution.",
      ),
      numberField(
        "settlementTreeBudget",
        "Grown trees per occupied place",
        defaults["r077.woodland"].settlementTreeBudget,
        maxSettlementTreeBudget,
        "Use grown oak and beech around the hamlet, garden and hay meadow where their crowns fit. Requires Grow broadleaf trees.",
      ),
      numberField(
        "shrubBudget",
        "Shrub budget",
        defaults["r077.woodland"].shrubBudget,
        maxShrubBudget,
        "Maximum number of shrub placements. Set to 0 to omit shrubs.",
      ),
      numberField(
        "streamsideShrubShare",
        "Streamside shrub share (%)",
        defaults["r077.woodland"].streamsideShrubShare,
        100,
        "Request this share of the shrub budget in pockets near fitted alders and the water. Any placements that do not fit there stay inland.",
      ),
      numberField(
        "coniferShare",
        "Conifer share (%)",
        defaults["r077.woodland"].coniferShare,
        100,
        "Share of woodland trees to dress as conifers.",
      ),
      numberField(
        "coniferDetailBudget",
        "Detailed conifers near routes",
        defaults["r077.woodland"].coniferDetailBudget,
        maxConiferDetailBudget,
        "Use grown Scots pine and spruce at this many existing stems. Requires the staged Greyhaven pines kit.",
      ),
      numberField(
        "broadleafDetailBudget",
        "Detailed broadleaves near routes",
        defaults["r077.woodland"].broadleafDetailBudget,
        maxBroadleafDetailBudget,
        "Fit grown oak and beech at existing stems around paths. Requires Grow broadleaf trees.",
      ),
      numberField(
        "grownWoodlandCover",
        "Grown woodland cover (%)",
        defaults["r077.woodland"].grownWoodlandCover,
        100,
        "Upgrade existing ordinary broadleaf stems with grown oaks and beeches where their crowns fit. Requires Grow broadleaf trees.",
      ),
      numberField(
        "alderCover",
        "Streamside alder cover (%)",
        defaults["r077.woodland"].alderCover,
        100,
        "Use grown alders at suitable wet streamside sites. Enable Include alders in Grow broadleaf trees.",
      ),
      numberField(
        "oldGrowthDetailReach",
        "Leafy old-growth reach (m)",
        defaults["r077.woodland"].oldGrowthDetailReach,
        maxOldGrowthDetailReach,
        "Use the published leafy crowns within this distance of a route where the larger trees fit. Zero keeps the coarse crowns.",
      ),
      numberField(
        "fernDensity",
        "Fern density (%)",
        defaults["r077.woodland"].fernDensity,
        100,
        "Legacy fern density with a forest-floor budget of zero.",
      ),
      numberField(
        "forestFloorBudget",
        "Forest-floor patch budget",
        defaults["r077.woodland"].forestFloorBudget,
        maxForestFloorBudget,
        "Grow the understory in trailside drifts from the staged Forest Floor kit. Zero uses the legacy ferns.",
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
        "Scale the density of procedural grass fields. Set to 0 to omit grass blades.",
      ),
      numberField(
        "woodlandGrassCover",
        "Woodland grass cover",
        r077GroundcoverDefaults.woodlandGrassCover,
        100,
        "Fill suitable woodland within 30 m of haul routes and cave trails.",
      ),
      numberField(
        "hillsideGrassCover",
        "Hillside grass cover",
        r077GroundcoverDefaults.hillsideGrassCover,
        100,
        "Grow grass in openings farther from the routes. The terrain carries the same grass cover in distant views.",
      ),
      numberField(
        "groundEcology",
        "Woodland ground blend (%)",
        r077GroundcoverDefaults.groundEcology,
        100,
        "Fit grassy patches and shaded litter to the canopy, slopes, and paths. This changes the ground material.",
      ),
      {
        path: "grassMix",
        label: "Grass mix",
        kind: "select",
        required: true,
        defaultValue: r077GroundcoverDefaults.grassMix,
        options: [...grassMixOptions],
        description:
          "Choose the blade profile for the procedural grass, or match the local habitat.",
      },
      booleanField("flowersEnabled", "Include flowers", r077GroundcoverDefaults.flowersEnabled),
      numberField(
        "grassPatchScale",
        "Grass patch scale",
        r077GroundcoverDefaults.grassPatchScale,
        maxGrassPatchScale,
        "Scale the field footprint and the dimensions of its blades.",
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

const obsoleteMeadowSettings = new Set(["meadowKit", "grassTallHeightScale", "grassDryness"]);
const obsoleteMeadowInput = "grassTallHeightScale";

export function upgradeR077WorkflowDocument<EdgeData>(
  document: WorkflowEditorDocument<Record<string, unknown>, EdgeData>,
): WorkflowEditorDocument<Record<string, unknown>, EdgeData> {
  const assetNodes = new Set<string>();
  const nodes = document.nodes.map((node) => {
    if (node.kind === "r077.assets") {
      assetNodes.add(node.id);
      const inputs = node.inputs ?? [];
      const currentInputs = inputs.filter((input) => input.id !== obsoleteMeadowInput);
      const missingGrowth = !currentInputs.some((input) => input.id === "growth");
      if (missingGrowth) currentInputs.push(growthInput);
      const missingShrubGrowth = !currentInputs.some((input) => input.id === "shrubGrowth");
      if (missingShrubGrowth) currentInputs.push(shrubGrowthInput);
      const entries = node.data && typeof node.data === "object" ? Object.entries(node.data) : [];
      const currentSettings = entries.filter(([key]) => !obsoleteMeadowSettings.has(key));
      if (missingGrowth || missingShrubGrowth || currentInputs.length !== inputs.length || currentSettings.length !== entries.length) {
        return {
          ...node,
          inputs: currentInputs,
          ...(currentSettings.length !== entries.length
            ? { data: Object.fromEntries(currentSettings) }
            : {}),
        };
      }
      return node;
    }
    let optionalInputs: readonly WorkflowEditorPort[];
    switch (node.kind) {
      case "r077.terrain":
        optionalInputs = [quarryDepthInput, waterBedDepthInput, shorelineTrimInput];
        break;
      case "r077.hayMeadow":
        optionalInputs = [mownAreaInput];
        break;
      case "r077.garden":
        optionalInputs = [cropSeedInput];
        break;
      case "r077.hamlet":
        optionalInputs = [cottageTableInput];
        break;
      case "r077.dress":
        optionalInputs = optionalDressTools;
        break;
      case "r077.growth":
        optionalInputs = broadleafInputs;
        break;
      default:
        return node;
    }
    const inputs = node.inputs ?? [];
    const missing = optionalInputs.filter(
      (port) => !inputs.some((input) => input.id === port.id),
    );
    return missing.length ? { ...node, inputs: [...inputs, ...missing] } : node;
  });
  const edges = document.edges.filter(
    (edge) => !(assetNodes.has(edge.targetNodeId) && edge.targetPortId === obsoleteMeadowInput),
  );
  return edges.length !== document.edges.length ||
    nodes.some((node, index) => node !== document.nodes[index])
    ? { ...document, nodes, edges }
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
    quarryCutDepth: numberValue(data.quarryCutDepth, "Quarry cut depth", maxQuarryCutDepth),
    waterBedDepth: numberValue(data.waterBedDepth, "Water bed depth", maxWaterBedDepth),
    shorelineTrim: numberValue(data.shorelineTrim, shorelineTrimLabel, maxShorelineTrim),
  }),
  "r077.assets": (data) => {
    const { terrainMaterial, oldGrowthKit } = data;
    if (terrainMaterial !== "published" && terrainMaterial !== "rebuild") {
      throw new RangeError("Choose a forest earth material source.");
    }
    const forestNormalScale = numberValue(
      data.forestNormalScale,
      "Forest normal scale",
      maxForestNormalScale,
    );
    if (terrainMaterial === "published" && forestNormalScale !== 1) {
      throw new RangeError(
        "Select Rebuild from the material recipe to change forest normal scale.",
      );
    }
    if (oldGrowthKit !== "published" && oldGrowthKit !== "rebuild") {
      throw new RangeError("Choose an old-growth kit source.");
    }
    return { terrainMaterial, forestNormalScale, oldGrowthKit };
  },
  "r077.dress": (data) => ({
    vegetationSeed: numberValue(data.vegetationSeed, "Vegetation seed", maxSeed, true),
    meadowBudget: numberValue(data.meadowBudget, "Meadow budget", maxMeadowBudget, true),
  }),
  "r077.verify": () => ({}),
  "r077.viewer": (data) => ({ shingleVariation: numberValue(data.shingleVariation, "Shingle variation", 1) }),
  "r077.growth": (data) => ({
    seedOffset: numberValue(data.seedOffset, "Growth seed offset", 1000000, true),
    branchAngleMultiplier: numberValue(data.branchAngleMultiplier, "Branch angle multiplier", 1.2, false, 0.6),
    includeAlders: booleanValue(data.includeAlders, "Include alders"),
  }),
  "r077.crown": (data) => ({
    startsAt: numberValue(data.startsAt, "Start height fraction", 0.9),
    shiftX: numberValue(data.shiftX, "Crown shift X", 20, false, -20),
    shiftY: numberValue(data.shiftY, "Crown shift Y", 20, false, -20),
    width: numberValue(data.width, "Crown width scale", 1.7, false, 0.5),
  }),
  "r077.foliage": (data) => ({
    clusterSpread: numberValue(data.clusterSpread, "Cluster spread", 3, false, 0.1),
    spreadVariation: numberValue(data.spreadVariation, "Spread variation", 0.9),
    foliageDensity: numberValue(data.foliageDensity, "Foliage density", 1, false, 0.25),
    leafDroop: numberValue(data.leafDroop, "Leaf droop", 90, false, -90),
    droopVariation: numberValue(data.droopVariation, "Droop variation", 90),
  }),
  "r077.shrubGrowth": (data) => ({
    seedOffset: numberValue(data.seedOffset, "Shrub growth seed offset", 10000, true, -10000),
    spreadMultiplier: numberValue(data.spreadMultiplier, "Spread multiplier", 1.35, false, 0.75),
  }),
  "r077.furniture": (data) => ({
    length: numberValue(data.length, "Table length", tableLengthRange.max, false, tableLengthRange.min),
    width: numberValue(data.width, "Table width", tableWidthRange.max, false, tableWidthRange.min),
    seed: numberValue(data.seed, "Timber seed", maxSeed, true),
    runner: booleanValue(data.runner, "Woven runner"),
  }),
  "r077.garden": (data) => ({
    bedPairs: numberValue(data.bedPairs, "Bed pairs", 3, true),
    cropSeed: numberValue(data.cropSeed, "Crop seed", maxSeed, true),
  }),
  "r077.hayMeadow": (data) => ({
    hayMeadow: booleanValue(data.hayMeadow, "Include hay meadow"),
    haystacks: numberValue(data.haystacks, "Haystacks", maxHaystacks, true, 1),
    meadowSize: numberValue(data.meadowSize, "Meadow size scale", maxMeadowSize, false, minMeadowSize),
    mownPercent: numberValue(data.mownPercent, "Mown area", 100, true),
  }),
  "r077.hamlet": (data) => {
    const form = houseForms.find(option => option.value === data.houseForm);
    if (!form) throw new RangeError("Choose a house form.");
    const length = longhouseLengths.find(option => option.value === data.longhouseLength);
    if (!length) {
      throw new RangeError("Choose a longhouse length of 8, 10 or 12 metres.");
    }
    const attachment = houseAttachments.find(option => option.value === data.houseAttachment);
    if (!attachment) throw new RangeError("Choose a house footprint.");
    const floor = houseFloors.find(option => option.value === data.houseFloor);
    if (!floor) throw new RangeError("Choose an interior floor.");
    if (attachment.value === "side-workroom" && floor.value !== "planks") {
      throw new RangeError("Choose timber planks for the enclosed side workroom.");
    }
    const workroomUse = workroomUses.find(option => option.value === data.workroomUse);
    if (!workroomUse) throw new RangeError("Choose a side workroom use.");
    if (workroomUse.value === "weaving" && attachment.value !== "side-workroom") {
      throw new RangeError("Choose an enclosed side workroom to fit the weaving stations.");
    }
    const furnishHouses = booleanValue(data.furnishHouses, "Furnish the houses");
    if (furnishHouses && floor.value !== "planks") {
      throw new RangeError("Choose timber planks to furnish the houses.");
    }
    const foundation = houseFoundations.find(option => option.value === data.houseFoundation);
    if (!foundation) throw new RangeError("Choose a house foundation.");
    const entry = houseEntries.find(option => option.value === data.houseEntry);
    if (!entry) throw new RangeError("Choose a front entrance.");
    const roof = houseRoofs.find(option => option.value === data.houseRoof);
    if (!roof) throw new RangeError("Choose a roof covering.");
    return {
      houseForm: form.value,
      longhouseLength: length.value,
      houseRoof: roof.value,
      houseFloor: floor.value,
      furnishHouses,
      houseHearth: booleanValue(data.houseHearth, "Fit a cooking hearth"),
      furnitureSeed: numberValue(data.furnitureSeed, "Furniture seed", maxSeed, true),
      houseFoundation: foundation.value,
      houseEntry: entry.value,
      houseAttachment: attachment.value,
      workroomUse: workroomUse.value,
      houseSeed: numberValue(data.houseSeed, "House seed", maxSeed, true),
      hamletSize: numberValue(data.hamletSize, "Hamlet size", maxHamletSize, true),
      fencedYards: booleanValue(data.fencedYards, "Fenced yards"),
      includeTower: booleanValue(data.includeTower, "Include tower"),
      includeHut: booleanValue(data.includeHut, "Include hut"),
    };
  },
  "r077.woodland": (data) => ({
    woodlandDensity: numberValue(
      data.woodlandDensity,
      "Woodland density",
      maxWoodlandDensity,
      true,
    ),
    standVariation: numberValue(data.standVariation, "Woodland stand variation", 100, true),
    settlementTreeBudget: numberValue(data.settlementTreeBudget, "Grown trees per occupied place", maxSettlementTreeBudget, true),
    shrubBudget: numberValue(data.shrubBudget, "Shrub budget", maxShrubBudget, true),
    streamsideShrubShare: numberValue(data.streamsideShrubShare, "Streamside shrub share", 100, true),
    coniferShare: numberValue(data.coniferShare, "Conifer share", 100, true),
    coniferDetailBudget: numberValue(data.coniferDetailBudget, "Detailed conifers near routes", maxConiferDetailBudget, true),
    broadleafDetailBudget: numberValue(data.broadleafDetailBudget, "Detailed broadleaves near routes", maxBroadleafDetailBudget, true),
    grownWoodlandCover: numberValue(data.grownWoodlandCover, "Grown woodland cover", 100, true),
    alderCover: numberValue(data.alderCover, "Streamside alder cover", 100, true),
    oldGrowthDetailReach: numberValue(data.oldGrowthDetailReach, "Leafy old-growth reach", maxOldGrowthDetailReach, true),
    fernDensity: numberValue(data.fernDensity, "Fern density", 100, true),
    forestFloorBudget: numberValue(data.forestFloorBudget, "Forest-floor patch budget", maxForestFloorBudget, true),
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
      woodlandGrassCover: numberValue(data.woodlandGrassCover, "Woodland grass cover", 100, true),
      hillsideGrassCover: numberValue(data.hillsideGrassCover, "Hillside grass cover", 100, true),
      groundEcology: numberValue(data.groundEcology, "Woodland ground blend", 100, true),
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

export function foliageShapeSettings(data: R077NodeData["r077.foliage"]) {
  const radiansPerDegree = Math.PI / 180;
  return {
    "Cluster spread": data.clusterSpread,
    "Spread variation": data.spreadVariation,
    "Foliage density": data.foliageDensity,
    "Leaf droop": data.leafDroop * radiansPerDegree,
    "Droop variation": data.droopVariation * radiansPerDegree,
  };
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
      node("r077.number", "relief", 24, 30, { value: 1 }, "Relief amplitude"),
      node("r077.number", "shoreline-trim", 24, 150, { value: maxShorelineTrim }, shorelineTrimLabel),
      node("r077.terrain", "terrain", 368, 30, { waterBedDepth: 2.4 }),
      node("r077.growth", "growth", 24, 268, { includeAlders: true }),
      node("r077.shrubGrowth", "shrub-growth", 24, 450),
      node("r077.assets", "assets", 368, 267),
      node("r077.hamlet", "hamlet", 24, 628, { houseAttachment: "side-porch", houseEntry: "family", houseFloor: "planks", houseHearth: true }),
      node("r077.garden", "garden", 368, 504),
      node("r077.woodland", "woodland", 368, 680, { standVariation: 100, alderCover: 100, streamsideShrubShare: 40 }),
      node("r077.groundcover", "groundcover", 368, 856, { groundEcology: 100 }),
      node("r077.number", "meadow", 368, 1032, { value: maxMeadowBudget }, "Meadow budget"),
      node("r077.hayMeadow", "hay-meadow", 368, 1208),
      node("r077.dress", "dress", 712, 249),
      node("r077.verify", "verify", 1056, 249),
      node("r077.viewer", "viewer", 1400, 249),
    ],
    edges: [
      { id: "shrub-growth-to-assets", sourceNodeId: "shrub-growth", sourcePortId: "shrubGrowth", targetNodeId: "assets", targetPortId: "shrubGrowth" },
      { id: "growth-to-assets", sourceNodeId: "growth", sourcePortId: "growth", targetNodeId: "assets", targetPortId: "growth" },
      {
        id: "relief-to-terrain",
        sourceNodeId: "relief",
        sourcePortId: "value",
        targetNodeId: "terrain",
        targetPortId: "reliefAmplitude",
      },
      {
        id: "shoreline-trim-to-terrain",
        sourceNodeId: "shoreline-trim",
        sourcePortId: "value",
        targetNodeId: "terrain",
        targetPortId: "shorelineTrim",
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
        id: "hamlet-to-garden",
        sourceNodeId: "hamlet",
        sourcePortId: "hamlet",
        targetNodeId: "garden",
        targetPortId: "hamlet",
      },
      {
        id: "garden-to-dress",
        sourceNodeId: "garden",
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
        id: "hay-meadow-to-dress",
        sourceNodeId: "hay-meadow",
        sourcePortId: "hayMeadow",
        targetNodeId: "dress",
        targetPortId: "hayMeadow",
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
