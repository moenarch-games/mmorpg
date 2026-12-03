/**
 * The content catalog from the WASM `catalog()` export (format
 * `mmorpg.catalog`): names and presentation facts for the IDs that
 * projections carry. Creature templates by template ID, NPCs by NPC ID,
 * areas by area ID, items (with equipment slot and stats) by item ID,
 * classes by wire value, abilities by ability ID and quests by quest ID.
 * Combat numbers stay on the server.
 */
export type CreatureFamily = "wolf" | "boar" | "vermin" | "marauder" | "mirefin" | "redbrand" | "prop" | "ogre" | "bear" | "spider" | "lurker" | "lynx" | "adder" | "bat" | "crayfish" | "stag" | "badger" | "ram" | "toad";
export type CreatureBehaviour = "aggressive" | "neutral" | "prop";
/** A breakable prop (#288). */
export type PropKind = "crate" | "barrel" | "explosive_barrel" | "fence" | "heavy_crate" | "boulder" | "training_dummy";
export type NpcRole = "quest_giver" | "vendor" | "spirit_healer" | "guard" | "resident";

export type CreatureTemplate = {
  id: number;
  name: string;
  family: CreatureFamily;
  behaviour: CreatureBehaviour;
  minLevel: number;
  maxLevel: number;
  elite: boolean;
  /** Collision box in units. */
  halfExtents: readonly [number, number, number];
  /** The breakable prop kind, or null for creatures. */
  prop: PropKind | null;
};

/** `wokenLine`: a private-home resident's night greeting (#158); such an NPC offers only turn-ins at night. */
export type NpcRecord = { id: number; name: string; role: NpcRole; level: number; wokenLine: string | null };

export type EquipmentSlotName = "mainHand" | "offHand" | "head" | "chest" | "legs" | "feet";
/** Equipment slot names by wire index (0 main hand … 5 feet). */
export const EQUIPMENT_SLOT_NAMES: readonly EquipmentSlotName[] = ["mainHand", "offHand", "head", "chest", "legs", "feet"];
export type ItemStats = { stamina: number; strength: number; agility: number; intellect: number };
export type ItemRecord = {
  id: number;
  name: string;
  maxStack: number;
  /** The equipment slot the item fits, or null for plain bag items. */
  slot: EquipmentSlotName | null;
  /** Attributes added while equipped. */
  stats: ItemStats;
  /** Copper a vendor pays for one unit. */
  sellPrice: number;
  /** A find's quality, tactical trait and source (#918), or null for a standard item. */
  find: string | null;
  /** Its attributes and find as `mmorpg-client-model`'s `items` words them (#1280); empty for a plain bag item. */
  detail: string;
};

/**
 * One unit of `item` costs `price` copper and, for a smith's recipe (#917), the `materials` taken
 * from the bag; the offer's array index is its wire index. `text` is its row (#1280).
 */
export type VendorOffer = { item: number; price: number; materials: readonly { item: number; quantity: number }[]; text: string };
export type VendorRecord = { npc: number; offers: readonly VendorOffer[] };

export type ClassName = "warden" | "ranger" | "arcanist" | "necromancer" | "rogue" | "cleric" | "druid";
export type ClassRecord = { id: number; name: ClassName; resource: "rage" | "focus" | "mana" | "faith" };

export type AbilityRecord = {
  id: number;
  name: string;
  /** A class name, or `creature`. */
  user: ClassName | "creature";
  /** Unlock level for classes. */
  level: number;
  cost: number;
  /** 0 for instants. */
  castTicks: number;
  channel: boolean;
  cooldown: number;
  /** The tooltip range line from the authoritative range (#1013), e.g. `30 m range, friendly or self`. */
  rangeLabel: string;
  /** Aura kind wire code (1 damage over time … 7 haste), or null. */
  aura: number | null;
};

/**
 * `target` is a creature template (kill), an item (collect, dropped by template `source`), an NPC (talk),
 * an area (explore), an item (retrieve, granted by swimming into area `source`, #274) or nothing
 * (victory: Captain Thorn beaten in the Redbrand Depths, target 0) or a quest evidence spot (inspect, #1019).
 * The quest actions and credits of #1019: an item given to NPC `source` (use_item), an NPC led into area
 * `source` (escort), an NPC heard (interview), a creature template slain with the quest's loan
 * (defeat_with_loan) or hit by a boulder (crush), and a structure piece (demolish). A delivery (#1077) names the NPC
 * taking a load from load source `source` (deliver). Farm defence (#1019): a construction site's structure piece (build),
 * the NPC who starts a defence (defend) and an aid chore, 1 mend or 2 tend (aid). The shrine and the ledger (#1019): an
 * evidence spot yielding item `source` (transcribe), a seal's structure piece (unseal) and the NPC hearing a decision
 * (decide). The flock (#1019): a stray NPC (herd), the NPC who starts a watch (watch) and an
 * evidence spot taking item `source` (lay). The missing family and the muster (#1019): an NPC led home to NPC `source`
 * (escort_to) and an NPC won to a muster (recruit). The ring's measure (#1019): a mechanism sequence worked in its
 * order (work_in_order). The Downs road (#1019): the lookout who calls the supply patrol out (sight, ambush). The
 * ford (#1019): the carter whose cart is seen over (crossing) and a creature template killed from outside its front arc
 * (outflank). Westmere (#1019): the NPC who tells where evidence spot `source` lies (lead).
 */
export type QuestObjectiveRecord =
  | {
      kind:
        | "kill"
        | "talk"
        | "explore"
        | "victory"
        | "inspect"
        | "interview"
        | "defeat_with_loan"
        | "crush"
        | "demolish"
        | "build"
        | "defend"
        | "aid"
        | "unseal"
        | "decide"
        | "herd"
        | "watch"
        | "recruit"
        | "work_in_order"
        | "sight"
        | "ambush"
        | "crossing"
        | "drill" | "outflank";
      target: number;
      count: number;
    }
  | {
      kind: "collect" | "retrieve" | "use_item" | "escort" | "escort_to" | "deliver" | "transcribe" | "lay" | "lead";
      target: number;
      source: number;
      count: number;
    };

export type QuestRecord = {
  id: number;
  name: string;
  /** What the giver says. */
  text: string;
  giver: number;
  ender: number;
  prerequisite: number | null;
  /** Objective order is the wire progress index. */
  objectives: readonly QuestObjectiveRecord[];
  experience: number;
  copper: number;
  /** Item IDs; the reward choice is the index into this list. */
  choices: readonly number[];
  /** Quests to turn in beside the prerequisite before it is offered (#1019). */
  requires: readonly number[];
  /** A decide objective's options (#1019); option `index + 1` is sent. */
  decision: readonly string[];
};

export type ContentCatalog = {
  items: ReadonlyMap<number, ItemRecord>;
  /** Equipment slot titles by wire index (0 main hand … 5 feet). */
  equipmentSlots: readonly string[];
  /** The attribute names, in `ItemStats` order (stamina, strength, agility, intellect). */
  attributeNames: readonly string[];
  /** The content hash, never a hand-bumped counter. */
  contentRevision: bigint;
  creatureTemplates: ReadonlyMap<number, CreatureTemplate>;
  npcs: ReadonlyMap<number, NpcRecord>;
  areas: ReadonlyMap<number, string>;
  classes: ReadonlyMap<number, ClassRecord>;
  abilities: ReadonlyMap<number, AbilityRecord>;
  /** Vendor stock by NPC ID. */
  vendors: ReadonlyMap<number, VendorRecord>;
  /** Quests by quest ID, in ID order. */
  quests: ReadonlyMap<number, QuestRecord>;
};

const FORMAT = "mmorpg.catalog";
const OBJECTIVE_KINDS = [
  "kill",
  "collect",
  "talk",
  "explore",
  "retrieve",
  "victory",
  "inspect",
  "use_item",
  "escort",
  "interview",
  "defeat_with_loan",
  "crush",
  "demolish",
  "deliver",
  "build",
  "defend",
  "aid",
  "transcribe",
  "unseal",
  "decide",
  "herd",
  "watch",
  "lay",
  "escort_to",
  "recruit",
  "work_in_order",
  "sight",
  "ambush",
  "crossing",
  "drill", "outflank",
  "lead",
] as const;
const CLASS_NAMES: readonly ClassName[] = ["warden", "ranger", "arcanist", "necromancer", "rogue", "cleric", "druid"];
const RESOURCES = ["rage", "focus", "mana", "faith"] as const;
const USERS: readonly (ClassName | "creature")[] = [...CLASS_NAMES, "creature"];
const FAMILIES: readonly CreatureFamily[] = ["wolf", "boar", "vermin", "marauder", "mirefin", "redbrand", "prop", "ogre", "bear", "spider", "lurker", "lynx", "adder", "bat", "crayfish", "stag", "badger", "ram", "toad"];
const BEHAVIOURS: readonly CreatureBehaviour[] = ["aggressive", "neutral", "prop"];
const PROPS: readonly PropKind[] = ["crate", "barrel", "explosive_barrel", "fence", "heavy_crate", "boulder", "training_dummy"];
const ROLES: readonly NpcRole[] = ["quest_giver", "vendor", "spirit_healer", "guard", "resident"];

type Json = Record<string, unknown>;

function fail(message: string): never {
  throw new Error(`Invalid catalog: ${message}.`);
}

function object(value: unknown, keys: readonly string[], name: string): Json {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    fail(`${name} must be an object`);
  }
  const record = value as Json;
  if (Object.keys(record).length !== keys.length || keys.some((key) => !Object.hasOwn(record, key))) {
    fail(`${name} must have exactly ${keys.join(", ")}`);
  }
  return record;
}

function int(value: unknown, name: string, min: number, max: number): number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < min || value > max) {
    fail(`${name} must be an integer in [${min}, ${max}]`);
  }
  return value;
}

/** An array of at most `maximum` entries, or of any length without one (content counts such as quests, Atlas 2.2.i882). */
function list(value: unknown, name: string, maximum?: number): readonly unknown[] {
  if (!Array.isArray(value)) {
    fail(`${name} must be an array`);
  }
  if (maximum !== undefined && value.length > maximum) {
    fail(`${name} must be an array of at most ${maximum} entries`);
  }
  return value;
}

/** Dialog text of at most 240 bytes, like quest text. */
function prose(value: unknown, name: string): string {
  if (typeof value !== "string" || value.trim().length === 0 || value.length > 240) {
    fail(`${name} must be non-empty text of at most 240 characters`);
  }
  return value;
}

/** A line that may be empty, at most `limit` characters. */
function line(value: unknown, name: string, limit = 300): string {
  if (typeof value !== "string" || value.length > limit) {
    fail(`${name} must be text of at most ${limit} characters`);
  }
  return value;
}

function text(value: unknown, name: string, limit = 64): string {
  if (typeof value !== "string" || value.trim().length === 0 || value.length > limit) {
    fail(`${name} must be non-empty text`);
  }
  return value;
}

function oneOf<T extends string>(value: unknown, options: readonly T[], name: string): T {
  const match = options.find((option) => option === value);
  if (match === undefined) {
    fail(`${name} must be one of ${options.join(", ")}`);
  }
  return match;
}

/** Indexes records by ID; duplicate IDs fail closed. */
function byId<T extends { id: number }>(records: readonly T[], name: string): ReadonlyMap<number, T> {
  const map = new Map(records.map((record) => [record.id, record]));
  if (map.size !== records.length) {
    fail(`${name} IDs must be unique`);
  }
  return map;
}

/** Strictly decodes the export at the WASM boundary; unknown shapes fail closed. */
export function decodeCatalog(json: string): ContentCatalog {
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    fail("not JSON");
  }
  const root = object(parsed, [
    "format", "contentRevision", "creatureTemplates", "npcs", "areas", "items", "equipmentSlots", "attributeNames", "classes",
    "abilities", "vendors", "quests",
  ], "export");
  const equipmentSlots = list(root.equipmentSlots, "equipment slots", EQUIPMENT_SLOT_NAMES.length)
    .map((value, index) => text(value, `equipment slot ${index}`));
  const attributeNames = list(root.attributeNames, "attribute names", 4).map((value, index) => text(value, `attribute ${index}`));
  if (equipmentSlots.length !== EQUIPMENT_SLOT_NAMES.length || attributeNames.length !== 4) {
    fail("the export needs every equipment slot title and four attribute names");
  }
  if (root.format !== FORMAT) {
    fail(`unsupported format ${String(root.format)}`);
  }
  if (typeof root.contentRevision !== "string" || !/^(0|[1-9][0-9]{0,19})$/.test(root.contentRevision)) {
    fail("content revision must be a canonical decimal u64");
  }
  const contentRevision = BigInt(root.contentRevision);
  if (contentRevision > 0xffff_ffff_ffff_ffffn) {
    fail("content revision exceeds u64");
  }
  const templates = list(root.creatureTemplates, "creature templates", 256).map((value, index) => {
    const name = `creature template ${index}`;
    const record = object(value, [
      "id", "name", "family", "behaviour", "minLevel", "maxLevel", "elite", "halfExtents", "prop",
    ], name);
    const minLevel = int(record.minLevel, `${name} minimum level`, 1, 255);
    const maxLevel = int(record.maxLevel, `${name} maximum level`, minLevel, 255);
    const extents = list(record.halfExtents, `${name} half extents`, 3);
    if (extents.length !== 3 || typeof record.elite !== "boolean") {
      fail(`${name} needs three half extents and an elite flag`);
    }
    const [x = 0, y = 0, z = 0] = extents.map((extent, axis) => int(extent, `${name} half extent ${axis}`, 1, 10_000));
    return {
      id: int(record.id, `${name} id`, 0, 0xffff),
      name: text(record.name, `${name} name`),
      family: oneOf(record.family, FAMILIES, `${name} family`),
      behaviour: oneOf(record.behaviour, BEHAVIOURS, `${name} behaviour`),
      minLevel,
      maxLevel,
      elite: record.elite,
      halfExtents: [x, y, z] as const,
      prop: record.prop === null ? null : oneOf(record.prop, PROPS, `${name} prop`),
    };
  });
  const npcs = list(root.npcs, "npcs", 256).map((value, index) => {
    const name = `npc ${index}`;
    const record = object(value, ["id", "name", "role", "level", "wokenLine"], name);
    return {
      id: int(record.id, `${name} id`, 0, 0xffff),
      name: text(record.name, `${name} name`),
      role: oneOf(record.role, ROLES, `${name} role`),
      level: int(record.level, `${name} level`, 1, 255),
      wokenLine: record.wokenLine === null ? null : prose(record.wokenLine, `${name} woken line`),
    };
  });
  const areas = list(root.areas, "areas", 64).map((value, index) => {
    const record = object(value, ["id", "name"], `area ${index}`);
    return { id: int(record.id, `area ${index} id`, 0, 0xffff), name: text(record.name, `area ${index} name`) };
  });
  const items = list(root.items, "items", 256).map((value, index): ItemRecord => {
    const name = `item ${index}`;
    const record = object(value, ["id", "name", "maxStack", "slot", "stats", "sellPrice", "find", "detail"], name);
    const stats = object(record.stats, ["stamina", "strength", "agility", "intellect"], `${name} stats`);
    return {
      id: int(record.id, `${name} id`, 1, 0xffff),
      name: text(record.name, `${name} name`),
      maxStack: int(record.maxStack, `${name} stack limit`, 1, 0xffff),
      slot: record.slot === null ? null : oneOf(record.slot, EQUIPMENT_SLOT_NAMES, `${name} slot`),
      stats: {
        stamina: int(stats.stamina, `${name} stamina`, 0, 255),
        strength: int(stats.strength, `${name} strength`, 0, 255),
        agility: int(stats.agility, `${name} agility`, 0, 255),
        intellect: int(stats.intellect, `${name} intellect`, 0, 255),
      },
      sellPrice: int(record.sellPrice, `${name} sale value`, 0, 0xffff_ffff),
      find: record.find === null ? null : text(record.find, `${name} find`, 200),
      detail: line(record.detail, `${name} detail`),
    };
  });
  const itemsById = byId(items, "item");
  const vendors = list(root.vendors, "vendors", 256).map((value, index): VendorRecord & { id: number } => {
    const name = `vendor ${index}`;
    const record = object(value, ["npc", "offers"], name);
    const npc = int(record.npc, `${name} npc`, 0, 0xffff_ffff);
    if (npcs.find((candidate) => candidate.id === npc)?.role !== "vendor") {
      fail(`${name} must name a vendor npc`);
    }
    // Vendor offers have no fixed cap (Atlas 2.2.i882); the bound only rejects malformed input.
    const offers = list(record.offers, `${name} offers`, 0xffff).map((offer, slot) => {
      const entry = object(offer, ["item", "price", "materials", "text"], `${name} offer ${slot}`);
      const item = int(entry.item, `${name} offer ${slot} item`, 1, 0xffff);
      if (!itemsById.has(item)) {
        fail(`${name} offer ${slot} names an unknown item`);
      }
      const materials = list(entry.materials, `${name} offer ${slot} materials`, 16).map((pair, at) => {
        const [material, quantity] = list(pair, `${name} offer ${slot} material ${at}`, 2);
        const id = int(material, `${name} offer ${slot} material ${at} item`, 1, 0xffff);
        if (!itemsById.has(id)) {
          fail(`${name} offer ${slot} material ${at} names an unknown item`);
        }
        return { item: id, quantity: int(quantity, `${name} offer ${slot} material ${at} quantity`, 1, 0xffff) };
      });
      return {
        item, price: int(entry.price, `${name} offer ${slot} price`, 1, 0xffff_ffff), materials,
        text: text(entry.text, `${name} offer ${slot} text`, 300),
      };
    });
    if (offers.length === 0) {
      fail(`${name} must offer at least one item`);
    }
    return { id: npc, npc, offers };
  });
  const classes = list(root.classes, "classes", 7).map((value, index) => {
    const record = object(value, ["id", "name", "resource"], `class ${index}`);
    return {
      id: int(record.id, `class ${index} id`, 0, 6),
      name: oneOf(record.name, CLASS_NAMES, `class ${index} name`),
      resource: oneOf(record.resource, RESOURCES, `class ${index} resource`),
    };
  });
  const abilities = list(root.abilities, "abilities", 255).map((value, index) => {
    const name = `ability ${index}`;
    const record = object(value, [
      "id", "name", "user", "level", "cost", "castTicks", "channel", "cooldown", "rangeLabel", "aura",
    ], name);
    if (typeof record.channel !== "boolean") {
      fail(`${name} channel must be a flag`);
    }
    return {
      id: int(record.id, `${name} id`, 1, 255),
      name: text(record.name, `${name} name`),
      user: oneOf(record.user, USERS, `${name} user`),
      level: int(record.level, `${name} level`, 1, 255),
      cost: int(record.cost, `${name} cost`, 0, 0xffff),
      castTicks: int(record.castTicks, `${name} cast ticks`, 0, 0xffff),
      channel: record.channel,
      cooldown: int(record.cooldown, `${name} cooldown`, 0, 0xffff),
      rangeLabel: text(record.rangeLabel, `${name} range label`),
      aura: record.aura === null ? null : int(record.aura, `${name} aura`, 1, 9),
    };
  });
  const npcsById = byId(npcs, "npc");
  const quests = list(root.quests, "quests").map((value, index): QuestRecord => {
    const name = `quest ${index}`;
    const record = object(value, [
      "id", "name", "text", "giver", "ender", "prerequisite", "objectives", "experience", "copper", "choices", "requires",
      "decision",
    ], name);
    const npc = (field: unknown, label: string) => {
      const id = int(field, `${name} ${label}`, 0, 0xffff);
      if (npcsById.get(id)?.role !== "quest_giver") {
        fail(`${name} ${label} must be a quest giver`);
      }
      return id;
    };
    if (typeof record.text !== "string" || record.text.trim().length === 0 || record.text.length > 240) {
      fail(`${name} text must be non-empty text`);
    }
    const objectives = list(record.objectives, `${name} objectives`, 3).map((entry, slot): QuestObjectiveRecord => {
      const label = `${name} objective ${slot}`;
      const objective = object(entry, ["kind", "target", "source", "count"], label);
      const kind = oneOf(objective.kind, OBJECTIVE_KINDS, `${label} kind`);
      const target = int(objective.target, `${label} target`, 0, 0xffff_ffff);
      const count = int(objective.count, `${label} count`, 1, 255);
      if (kind === "collect") {
        if (!itemsById.has(target)) {
          fail(`${label} names an unknown item`);
        }
        return { kind, target, source: int(objective.source, `${label} source`, 0, 0xffff), count };
      }
      if (kind === "retrieve") {
        const area = int(objective.source, `${label} area`, 0, 0xffff);
        if (!itemsById.has(target) || !areas.some((candidate) => candidate.id === area)) {
          fail(`${label} names an unknown item or area`);
        }
        return { kind, target, source: area, count };
      }
      // The NPC actions of #1019: an item given to an NPC, an NPC led into an area.
      if (kind === "use_item") {
        const npc = int(objective.source, `${label} npc`, 0, 0xffff_ffff);
        if (!itemsById.has(target) || !npcsById.has(npc)) {
          fail(`${label} names an unknown item or NPC`);
        }
        return { kind, target, source: npc, count };
      }
      if (kind === "escort") {
        const area = int(objective.source, `${label} area`, 0, 0xffff);
        if (!npcsById.has(target) || !areas.some((candidate) => candidate.id === area)) {
          fail(`${label} names an unknown NPC or area`);
        }
        return { kind, target, source: area, count };
      }
      // A homecoming (#1019): an NPC led home to NPC `source`.
      if (kind === "escort_to") {
        const to = int(objective.source, `${label} destination`, 0, 0xffff_ffff);
        if (!npcsById.has(target) || !npcsById.has(to)) {
          fail(`${label} names an unknown NPC`);
        }
        return { kind, target, source: to, count };
      }
      // A rubbing (#1019): an evidence spot and the item it yields; bait or a snare (#1019): an evidence spot and the item
      // laid there.
      if (kind === "transcribe" || kind === "lay") {
        const item = int(objective.source, `${label} item`, 1, 0xffff_ffff);
        if (!itemsById.has(item)) {
          fail(`${label} names an unknown item`);
        }
        return { kind, target, source: item, count };
      }
      // A lead (#1019): the NPC who tells where evidence spot `source` lies.
      if (kind === "lead") {
        const spot = int(objective.source, `${label} spot`, 1, 0xffff_ffff);
        if (!npcsById.has(target)) {
          fail(`${label} names an unknown NPC`);
        }
        return { kind, target, source: spot, count };
      }
      // A delivery (#1077): the NPC taking a load from a load source.
      if (kind === "deliver") {
        const source = int(objective.source, `${label} load source`, 1, 0xffff_ffff);
        if (!npcsById.has(target)) {
          fail(`${label} names an unknown NPC`);
        }
        return { kind, target, source, count };
      }
      if (objective.source !== null) {
        fail(`${label} has a source only when it collects, retrieves, gives an item, escorts, leads home, delivers, transcribes, lays or leads`);
      }
      // Farm defence (#1019): a defence starts at a known NPC; an aid chore is 1 mend or 2 tend.
      // The flock (#1019): a stray is herded, a watch starts at a known NPC.
      if ((kind === "drill" || kind === "defend" || kind === "decide" || kind === "herd" || kind === "watch" || kind === "recruit") && !npcsById.has(target)) {
        fail(`${label} names an unknown NPC`);
      }
      if (kind === "aid" && target !== 1 && target !== 2) {
        fail(`${label} names an unknown aid chore`);
      }
      return { kind, target, count };
    });
    if (objectives.length === 0) {
      fail(`${name} needs an objective`);
    }
    const choices = list(record.choices, `${name} choices`, 4).map((item, slot) => {
      const id = int(item, `${name} choice ${slot}`, 1, 0xffff);
      if (!itemsById.has(id)) {
        fail(`${name} choice ${slot} names an unknown item`);
      }
      return id;
    });
    // Further required quests and a decision's options (#1019).
    const requires = list(record.requires, `${name} requires`, 3).map((quest, slot) =>
      int(quest, `${name} required quest ${slot}`, 1, 0xffff_ffff),
    );
    const decision = list(record.decision, `${name} decision`, 3).map((option, slot) =>
      text(option, `${name} decision option ${slot}`),
    );
    if ((decision.length > 0) !== objectives.some((objective) => objective.kind === "decide")) {
      fail(`${name} has a decision exactly when it has a decide objective`);
    }
    return {
      id: int(record.id, `${name} id`, 1, 0xffff_ffff),
      name: text(record.name, `${name} name`),
      text: record.text,
      giver: npc(record.giver, "giver"),
      ender: npc(record.ender, "ender"),
      prerequisite: record.prerequisite === null ? null : int(record.prerequisite, `${name} prerequisite`, 1, 0xffff_ffff),
      objectives,
      experience: int(record.experience, `${name} experience`, 0, 0xffff_ffff),
      copper: int(record.copper, `${name} copper`, 0, 0xffff_ffff),
      choices,
      requires,
      decision,
    };
  });
  return {
    quests: byId(quests, "quest"),
    classes: byId(classes, "class"),
    abilities: byId(abilities, "ability"),
    items: itemsById,
    equipmentSlots,
    attributeNames,
    vendors: new Map([...byId(vendors, "vendor")].map(([id, { npc, offers }]) => [id, { npc, offers }])),
    contentRevision,
    creatureTemplates: byId(templates, "creature template"),
    npcs: npcsById,
    areas: new Map([...byId(areas, "area")].map(([id, area]) => [id, area.name])),
  };
}
