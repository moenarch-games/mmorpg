import { completeProjection, standInView, wireCatalog, type ChatLine, type EntityFlags, type EntityState, type ProjectionView, type QuestSheet, type ViewerState, type Vector3, type ZoneEvent, type ZoneSnapshot } from "../../src/replication";

export const NO_FLAGS: EntityFlags = {
  dead: false, inCombat: false, weaponDrawn: false, hostile: false, attackable: false, tappedByOther: false, evading: false, targetsViewer: false, lootable: false,
  traversal: "free",
  posture: "free",
};

/** A healthy level-1 player record. */
export function playerEntity(entityId: number, position: Vector3, velocity: Vector3 = [0, 0, 0], facing = 0): EntityState {
  return { kind: "player", entityId, appearance: 0, position, velocity, facing, level: 1, healthPercent: 100, flags: NO_FLAGS };
}

export const HEALTHY_VIEWER: ViewerState = {
  copper: 0, health: 50, maxHealth: 50, experience: 0, experienceToNextLevel: 100, level: 1, dead: false, inCombat: false, weaponDrawn: false, target: null,
  classChoice: null, resource: null, cast: null, globalCooldown: 0, globalCooldownTotal: 0, resetCooldown: 0, damage: { min: 3, max: 6 },
  guard: { raised: null, protecting: false, broken: 0 },
  stance: null,
  combo: null,
  breath: wireCatalog().breathMaxTicks,
  reckoning: 0,
  swordMastery: 0,
  swordPractice: 0,
  swordPracticeToNext: 30,
  spearMastery: 0,
  spearPractice: 0,
  spearPracticeToNext: 30,
  waystones: [],
  discoveries: [],
  rares: [],
  vendorLimits: [],
  training: null,
  claimedEncounter: null,
  trainerAccess: [0, 0],
};

/** Nothing equipped. */
export const NO_EQUIPMENT: readonly null[] = Array<null>(6).fill(null);
export const NO_STATS = { stamina: 0, strength: 0, agility: 0, intellect: 0 } as const;
/** No active, turned-in or marked quests. */
export const NO_QUESTS: QuestSheet = { completed: [], entries: [], markers: [] };

/** A projection with a healthy viewer, no target and no events. */
export function testSnapshot(
  fields: Pick<ZoneSnapshot, "zoneId" | "tick" | "contentRevision" | "acknowledgedSequence" | "viewerId" | "entities"> &
    Partial<Pick<ZoneSnapshot, "viewer" | "targetOfTarget" | "events" | "chat" | "inventoryRevision" | "inventory" | "equipment" | "stats" | "loot" | "cooldowns" | "auras" | "targetDetail" | "quests" | "doors" | "pieces" | "raid" | "projectiles" | "debris">>,
): ZoneSnapshot {
  return {
    loot: null, inventoryRevision: 0n, inventory: null, equipment: null, stats: null, viewer: HEALTHY_VIEWER, targetOfTarget: null, events: [], chat: [],
    cooldowns: [], auras: [], targetDetail: { cast: null, auras: [] }, doors: [], pieces: [], depletedVeins: [], seals: [], wards: [], summoned: [], traps: [], raid: null, projectiles: [], debris: [], loads: [], looks: [],
    // The quest sheet travels exactly with the bag sheet.
    quests: fields.inventory ? NO_QUESTS : null, ...fields,
  };
}

/**
 * `snapshot` as the page's view of it (#1084): its units packed as an ingest packs them and its events as the
 * view's `feedback`. It carries no `frame`, so the client rules read it by deserialising the complete projection it
 * still is, like any projection no session ingested.
 */
export function pageView(snapshot: ZoneSnapshot): ProjectionView {
  // A fresh copy each time: tests change their fixtures between views.
  return standInView({ ...snapshot });
}

/** Every unit of `view` as a whole record, for assertions; the page itself reads the packed records. */
export function entitiesOf(view: ProjectionView): EntityState[] {
  return Array.from({ length: view.units.count }, (_, index) => view.units.record(index));
}

/** Every event of `view`'s projection, in order: the view itself carries only its panels' `feedback` (#1084). */
export function eventsOf(view: ProjectionView | null | undefined): ZoneEvent[] | undefined {
  return view ? completeProjection(view).events : undefined;
}

/** The chat lines of `view`'s projection: the view leaves them in WASM, where the chat log reads them (#1084). */
export function chatOf(view: ProjectionView | null | undefined): ChatLine[] | undefined {
  return view ? completeProjection(view).chat : undefined;
}
