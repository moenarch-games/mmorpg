/**
 * The content catalog from the WASM `catalog()` export (format
 * `mmorpg.catalog`): names and presentation facts for the IDs that
 * projections carry. Creature templates by template ID, NPCs by NPC ID,
 * areas by area ID, items (with equipment slot) by item ID,
 * classes by wire value, abilities by ability ID and quests by quest ID.
 * Combat numbers stay on the server.
 */
import { strictDecoder } from "./strict-json";

export type CreatureFamily = "wolf" | "boar" | "vermin" | "marauder" | "mirefin" | "redbrand" | "prop" | "ogre" | "bear" | "spider" | "lurker" | "lynx" | "adder" | "bat" | "crayfish" | "stag" | "badger" | "ram" | "toad";
export type NpcRole = "quest_giver" | "vendor" | "spirit_healer" | "guard" | "resident";

export type CreatureTemplate = {
  id: number;
  name: string;
  family: CreatureFamily;
};

export type NpcRecord = { id: number; name: string; role: NpcRole };

export type EquipmentSlotName = "mainHand" | "offHand" | "head" | "chest" | "legs" | "feet";
/** Equipment slot names by wire index (0 main hand … 5 feet). */
export const EQUIPMENT_SLOT_NAMES: readonly EquipmentSlotName[] = ["mainHand", "offHand", "head", "chest", "legs", "feet"];
export type ItemRecord = {
  id: number;
  name: string;
  /** The equipment slot the item fits, or null for plain bag items. */
  slot: EquipmentSlotName | null;
  /** A find's quality, tactical trait and source (#918), or null for a standard item. */
  find: string | null;
  /** Its attributes and find as `mmorpg-client-model`'s `items` words them (#1280); empty for a plain bag item. */
  detail: string;
};

/**
 * One unit of `item` costs `price` copper; the offer's array index is its wire index. `text` is its row, a smith's
 * recipe's materials included (#917, #1280).
 */
export type VendorOffer = { item: number; price: number; text: string };
export type VendorRecord = { npc: number; offers: readonly VendorOffer[] };

export type ClassName = "warden" | "ranger" | "arcanist" | "necromancer" | "rogue" | "cleric" | "druid";
export type ClassRecord = { id: number; name: ClassName; resource: "rage" | "focus" | "mana" | "faith" };

export type AbilityRecord = {
  id: number;
  name: string;
  /** A class name, `creature`, or `status` for a combo's shared aura (#1771). */
  user: ClassName | "creature" | "status" | "fight";
  /** Unlock level for classes. */
  level: number;
  cost: number;
  /** 0 for instants. */
  castTicks: number;
  channel: boolean;
  cooldown: number;
  /** The tooltip range line from the authoritative range (#1013), e.g. `30 m range, friendly or self`. */
  rangeLabel: string;
};

export type QuestRecord = {
  id: number;
  name: string;
  /** What the giver says. */
  text: string;
  giver: number;
  ender: number;
  experience: number;
  copper: number;
  /** Item IDs; the reward choice is the index into this list. */
  choices: readonly number[];
};

export type ContentCatalog = {
  items: ReadonlyMap<number, ItemRecord>;
  /** Equipment slot titles by wire index (0 main hand … 5 feet). */
  equipmentSlots: readonly string[];
  /** The attribute names, in stat order (stamina, strength, agility, intellect). */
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
const CLASS_NAMES: readonly ClassName[] = ["warden", "ranger", "arcanist", "necromancer", "rogue", "cleric", "druid"];
const RESOURCES = ["rage", "focus", "mana", "faith"] as const;
const USERS: readonly (ClassName | "creature" | "status" | "fight")[] = [...CLASS_NAMES, "creature", "status", "fight"];
const FAMILIES: readonly CreatureFamily[] = ["wolf", "boar", "vermin", "marauder", "mirefin", "redbrand", "prop", "ogre", "bear", "spider", "lurker", "lynx", "adder", "bat", "crayfish", "stag", "badger", "ram", "toad"];
const ROLES: readonly NpcRole[] = ["quest_giver", "vendor", "spirit_healer", "guard", "resident"];

const decoder = strictDecoder("catalog");
const { object, int, list, text } = decoder;
const fail: (message: string) => never = decoder.fail;

/** A line that may be empty, at most `limit` characters. */
function line(value: unknown, name: string, limit = 300): string {
  if (typeof value !== "string" || value.length > limit) {
    fail(`${name} must be text of at most ${limit} characters`);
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
  const contentRevision = decoder.revision(root.contentRevision);
  const templates = list(root.creatureTemplates, "creature templates", 256).map((value, index) => {
    const name = `creature template ${index}`;
    const record = object(value, ["id", "name", "family"], name);
    return {
      id: int(record.id, `${name} id`, 0, 0xffff),
      name: text(record.name, `${name} name`),
      family: oneOf(record.family, FAMILIES, `${name} family`),
    };
  });
  const npcs = list(root.npcs, "npcs", 256).map((value, index) => {
    const name = `npc ${index}`;
    const record = object(value, ["id", "name", "role"], name);
    return {
      id: int(record.id, `${name} id`, 0, 0xffff),
      name: text(record.name, `${name} name`),
      role: oneOf(record.role, ROLES, `${name} role`),
    };
  });
  const areas = list(root.areas, "areas", 64).map((value, index) => {
    const record = object(value, ["id", "name"], `area ${index}`);
    return { id: int(record.id, `area ${index} id`, 0, 0xffff), name: text(record.name, `area ${index} name`) };
  });
  const items = list(root.items, "items", 256).map((value, index): ItemRecord => {
    const name = `item ${index}`;
    const record = object(value, ["id", "name", "slot", "find", "detail"], name);
    return {
      id: int(record.id, `${name} id`, 1, 0xffff),
      name: text(record.name, `${name} name`),
      slot: record.slot === null ? null : oneOf(record.slot, EQUIPMENT_SLOT_NAMES, `${name} slot`),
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
      const entry = object(offer, ["item", "price", "text"], `${name} offer ${slot}`);
      const item = int(entry.item, `${name} offer ${slot} item`, 1, 0xffff);
      if (!itemsById.has(item)) {
        fail(`${name} offer ${slot} names an unknown item`);
      }
      return {
        item, price: int(entry.price, `${name} offer ${slot} price`, 1, 0xffff_ffff),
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
      "id", "name", "user", "level", "cost", "castTicks", "channel", "cooldown", "rangeLabel",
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
    };
  });
  const npcsById = byId(npcs, "npc");
  const quests = list(root.quests, "quests").map((value, index): QuestRecord => {
    const name = `quest ${index}`;
    const record = object(value, [
      "id", "name", "text", "giver", "ender", "experience", "copper", "choices",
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
    const choices = list(record.choices, `${name} choices`, 4).map((item, slot) => {
      const id = int(item, `${name} choice ${slot}`, 1, 0xffff);
      if (!itemsById.has(id)) {
        fail(`${name} choice ${slot} names an unknown item`);
      }
      return id;
    });
    return {
      id: int(record.id, `${name} id`, 1, 0xffff_ffff),
      name: text(record.name, `${name} name`),
      text: record.text,
      giver: npc(record.giver, "giver"),
      ender: npc(record.ender, "ender"),
      experience: int(record.experience, `${name} experience`, 0, 0xffff_ffff),
      copper: int(record.copper, `${name} copper`, 0, 0xffff_ffff),
      choices,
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
