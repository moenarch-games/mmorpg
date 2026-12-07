import { describe, expect, test } from "bun:test";
import { TICK_HZ, type EntityState, type QuestSheet, type ZoneEvent, type ZoneSnapshot } from "../src/replication";
import { decodeCatalog } from "../src/world/catalog";
import {
  defenceStatus,
  evidenceInReach,
  liftInReach,
  mechanismInReach,
  objectiveViews,
  questActionAt,
  QuestState,
  shrineStatus,
} from "../src/world/units/quest-state";
import { catalogJson } from "./support/catalog";
import { HEALTHY_VIEWER, playerEntity, testSnapshot, pageView } from "./support/snapshots";

const catalog = decodeCatalog(JSON.stringify(catalogJson()));
const MARSHAL = 1;
const TANNER = 2;

function sheet(fields: Partial<QuestSheet> = {}): QuestSheet {
  return { completed: [], entries: [], markers: [], ...fields };
}

function projection(tick: number, fields: Partial<ZoneSnapshot> = {}, entities: EntityState[] = []): ZoneSnapshot {
  return pageView(testSnapshot({
    zoneId: 1, tick: BigInt(tick), contentRevision: 3n, acknowledgedSequence: 0, viewerId: 7,
    entities: [playerEntity(7, [0, 90, 0]), ...entities], ...fields,
  }));
}

describe("quest state", () => {
  test("names inspect objectives and finds the open evidence in reach through the shared rule (#1019)", () => {
    // Hilda's *Cut Sacks, Red Rags* (quest 33) over the hosted Greyhaven content.
    expect(objectiveViews(33, [1, 0, 0]).map((objective) => objective.text)).toEqual([
      "Inspect the cut sacks (done)", "Inspect the bait rack", "Inspect the red-ragged marker",
    ]);
    const open = sheet({ entries: [{ quest: 33, progress: [0, 0, 0] }] });
    // Beside the cut sacks at the Wolfrun cart; projections place the body centre 90 units up.
    const sacks = [-6030, 1036 + 90, 1150];
    expect(evidenceInReach(open, sacks)).toBe(1);
    // Read sacks leave the red-ragged marker beside them.
    expect(evidenceInReach(sheet({ entries: [{ quest: 33, progress: [1, 0, 0] }] }), sacks)).toBe(3);
    expect(evidenceInReach(sheet({ entries: [{ quest: 33, progress: [1, 1, 1] }] }), sacks)).toBeNull();
    expect(evidenceInReach(open, [0, 90, 0])).toBeNull();
    expect(evidenceInReach(null, sacks)).toBeNull();
  });

  test("labels the shrine and ledger quests, finds the rubbing and the glyphs, and heads the tracker with the seal (#1019)", () => {
    expect(objectiveViews(47, [0]).map((objective) => objective.text)).toEqual([
      "Inscription Rubbing of the drowned inscription: 0/1",
    ]);
    expect(objectiveViews(48, [1]).map((objective) => objective.text)).toEqual(["Open the shrine's seal (done)"]);
    expect(objectiveViews(49, [0]).map((objective) => objective.text)).toEqual(["Shrine Warden slain: 0/1"]);
    expect(objectiveViews(50, [1, 1, 0]).map((objective) => objective.text)).toEqual([
      "Speak with Davin Moss (done)",
      "Inspect the Greyfang toll book (done)",
      "Decide what becomes of Watchman Garth",
    ]);
    // The rubbing is taken at the drowned inscription while the bag holds none: on the shrine plaza, 4 m in with its
    // east edge on Greyhaven ground 4 (#1598).
    const inscription = [-8020, 200 + 90, -5400];
    expect(evidenceInReach(sheet({ entries: [{ quest: 47, progress: [0, 0, 0] }] }), inscription)).toBe(9);
    expect(evidenceInReach(sheet({ entries: [{ quest: 47, progress: [1, 0, 0] }] }), inscription)).toBeNull();
    // Garth hears the decision in the dialog, never through Interact's quest action.
    expect(questActionAt(sheet({ entries: [{ quest: 50, progress: [1, 1, 0] }] }), 34)).toBeNull();
    // Any glyph in reach is worked, quest or not.
    expect(mechanismInReach([-8500, 200 + 90, -4960])).toEqual({ id: 1, name: "the lakeward glyph" });
    expect(mechanismInReach([0, 90, 0])).toBeNull();
    const seal = (set: number, open: boolean) => [{ piece: 6, set, open }];
    const ward = (exposedUntil: bigint) => [{ mechanism: 3, exposedUntil }];
    expect(shrineStatus(projection(100, { seals: seal(0, false), wards: ward(0n) }))).toEqual([]);
    expect(shrineStatus(projection(100, { seals: seal(0b01, false), wards: ward(0n) }))).toEqual([
      "The shrine's seal: 1 of 2 glyphs set",
    ]);
    expect(shrineStatus(projection(100, { seals: seal(0, true), wards: ward(100n + BigInt(TICK_HZ) * 12n) }))).toEqual([
      "The shrine's seal stands open",
      "Shrine Warden's weak point bared: 12 s",
    ]);
  });

  test("labels the farmland stories, reads a hidden find's directions and finds the sluice gate (#1019)", () => {
    expect(objectiveViews(51, [1, 0]).map((objective) => objective.text)).toEqual([
      "Inspect the choked millrace (done)", "Open the mill sluice",
    ]);
    expect(objectiveViews(52, [0]).map((objective) => objective.text)).toEqual([
      "Carry a grain sack from Ena's barn to Miller Hanne",
    ]);
    expect(objectiveViews(54, [1, 0, 0]).map((objective) => objective.text)).toEqual([
      "Be heard by Old Bertil (done)", "Inspect the tracks at Lise's gate", "Decide what becomes of Old Bertil",
    ]);
    expect(objectiveViews(56, [0, 1]).map((objective) => objective.text)).toEqual([
      "Raise the fold's north hurdle", "Raise the fold's east hurdle (done)",
    ]);
    expect(objectiveViews(57, [0]).map((objective) => objective.text)).toEqual([
      "Find Bertil's Locket under a stone at the old tower's south-west corner: 0/1",
    ]);
    expect(objectiveViews(58, [0]).map((objective) => objective.text)).toEqual([
      "Carry the sack of loaves to Watchman Dunstan",
    ]);
    // The hidden stone is found only standing at it; the sluice gate is worked by anyone.
    const stone = [700, 907 + 90, 44400];
    expect(evidenceInReach(sheet({ entries: [{ quest: 57, progress: [0, 0, 0] }] }), stone)).toBe(13);
    expect(evidenceInReach(sheet({ entries: [{ quest: 57, progress: [0, 0, 0] }] }), [1700, 990, 44000])).toBeNull();
    expect(mechanismInReach([-535, -19 + 90, 6200])).toEqual({ id: 4, name: "the sluice gate" });
    const seals = (sluice: boolean) => [{ piece: 6, set: 0, open: false }, { piece: 7, set: 0, open: sluice }];
    expect(shrineStatus(projection(100, { seals: seals(false), wards: [] }))).toEqual([]);
    expect(shrineStatus(projection(100, { seals: seals(true), wards: [] }))).toEqual(["The mill sluice stands open"]);
  });

  test("labels the flock's objectives and lays the bait at its gap before the watch (#1019)", () => {
    expect(objectiveViews(53, [1, 1, 0]).map((objective) => objective.text)).toEqual([
      "Inspect wool on the fold's hurdle (done)", "Inspect hoofprints below the barn (done)",
      "Drive Lise's Stray Ewe home into its pen",
    ]);
    expect(objectiveViews(55, [1, 0, 0]).map((objective) => objective.text)).toEqual([
      "Lay Tainted Mutton at the north-east gap in the hedge (done)", "Lay Wolf Snare at the east gap in the hedge",
      "Keep 2 of the 3 ewes standing through the watch",
    ]);
    // Interact at the east gap lays the snare; Lise starts the watch only once both are laid.
    const snare = sheet({ entries: [{ quest: 55, progress: [1, 0, 0] }] });
    expect(evidenceInReach(snare, [15900, 739 + 90, 46700])).toBe(17);
    expect(questActionAt(snare, 39)).toBeNull();
    expect(questActionAt(sheet({ entries: [{ quest: 55, progress: [1, 1, 0] }] }), 39)).toBe(
      "Keep 2 of the 3 ewes standing through the watch",
    );
  });

  test("labels the missing family's quests and lets a muster's recruits come in any order (#1019)", () => {
    expect(objectiveViews(59, [1, 0, 0]).map((objective) => objective.text)).toEqual([
      "Inspect the Tollys' emptied chest (done)", "Inspect a child's shoe by the field lane", "Inspect handcart ruts by the hollow",
    ]);
    // Hal Tolly (NPC 54) leads his family home to Goodwife Ena (NPC 36); Interact at Hal starts it.
    const home = sheet({ entries: [{ quest: 60, progress: [0, 0, 0] }] });
    expect(questActionAt(home, 54)).toBe("Lead Hal Tolly and his family home to Goodwife Ena");
    expect(questActionAt(home, 55)).toBeNull();
    // Ploughman Garr, Farmhand Jory and Watchman Dunstan, each open while the others are not won yet.
    expect(objectiveViews(61, [0, 1, 0]).map((objective) => objective.text)).toEqual([
      "Win Ploughman Garr to the muster", "Win Farmhand Jory to the muster (done)", "Win Watchman Dunstan to the muster",
    ]);
    const muster = sheet({ entries: [{ quest: 61, progress: [0, 0, 0] }] });
    expect(questActionAt(muster, 49)).toBe("Win Watchman Dunstan to the muster");
    expect(questActionAt(muster, 41)).toBe("Win Farmhand Jory to the muster");
    // Ena starts the granary's defence; its status line names the site the viewer stands at.
    expect(questActionAt(sheet({ entries: [{ quest: 62, progress: [0, 0, 0] }] }), 36)).toBe(
      "Hold Ena's granary with 2 of its people standing",
    );
    const raid = { phase: 1, integrity: 100, aid: [], signs: false, warned: false, braced: [], scouted: false, standing: 3 };
    expect(defenceStatus(raid, [-10800, 690, 35600])).toBe(
      "Ena's granary under attack: wave 1 of 3, 3 of 3 of its people standing (2 must stand)",
    );
    expect(defenceStatus(raid, [8000, 1190, 4400])).toBe(
      "Millbrook Farm under attack: wave 1 of 3, 3 of 3 of its people standing (2 must stand)",
    );
  });

  test("names the ring's order once its inscription is read and faces the grave robber again (#1019)", () => {
    // *The Ring's Measure* (quest 64): the order stays hidden until the lintel is read.
    expect(objectiveViews(64, [0, 0]).map((objective) => objective.text)).toEqual([
      "Inspect the lintel's inscription", "Wake the ring's stones in the inscription's order: 0/4",
    ]);
    expect(objectiveViews(64, [1, 2]).map((objective) => objective.text)).toEqual([
      "Inspect the lintel's inscription (done)",
      "Wake the ring's stones in the inscription's order: the dawn stone, the noon stone, the dusk stone, then the night stone: 2/4",
    ]);
    // Beside the dawn stone, Interact works it.
    expect(mechanismInReach([47880, 653 + 90, 60000])).toEqual({ id: 6, name: "the dawn stone" });
    // *The Grave Robber* (quest 65): the choice is made in the dialog; a fight still to win is
    // faced again with Interact at Cobb (NPC 60), and a torc in hand settles it.
    expect(questActionAt(sheet({ entries: [{ quest: 65, progress: [1, 0, 0] }] }), 60)).toBeNull();
    expect(questActionAt(sheet({ entries: [{ quest: 65, progress: [1, 2, 0] }] }), 60)).toBe(
      "Decide what becomes of Cobb the Digger",
    );
    expect(questActionAt(sheet({ entries: [{ quest: 65, progress: [1, 2, 1] }] }), 60)).toBeNull();
    // *A Matter of Belief* (quest 66): Interact at Old Maud asks to be heard.
    expect(questActionAt(sheet({ entries: [{ quest: 66, progress: [0, 0, 0] }] }), 24)).toBe("Be heard by Old Maud");
  });

  test("calls the Downs supply patrol out at the lookout once the beacon is lit (#1019)", () => {
    // *The Roadside Signal* (quest 68): the beacon first, then the watch with Lookout Brenna (NPC 61).
    expect(objectiveViews(68, [0, 0]).map((objective) => objective.text)).toEqual([
      "Lay Signal Tinder at the cold signal beacon",
      "Watch the supply patrol come up the road with Lookout Brenna",
    ]);
    expect(questActionAt(sheet({ entries: [{ quest: 68, progress: [0, 0, 0] }] }), 61)).toBeNull();
    expect(questActionAt(sheet({ entries: [{ quest: 68, progress: [1, 0, 0] }] }), 61)).toBe(
      "Watch the supply patrol come up the road with Lookout Brenna",
    );
    // *The Downs Ambush* (quest 69): Interact at Brenna calls the next patrol out until it is stopped.
    expect(questActionAt(sheet({ entries: [{ quest: 69, progress: [0, 0, 0] }] }), 61)).toBe(
      "Stop the supply patrol before it reaches its camp",
    );
    expect(questActionAt(sheet({ entries: [{ quest: 69, progress: [1, 0, 0] }] }), 61)).toBeNull();
    expect(objectiveViews(69, [1, 0]).map((objective) => objective.text)).toEqual([
      "Stop the supply patrol before it reaches its camp (done)",
      "Redbrand Order Pouch: 0/1",
    ]);
  });

  test("labels Fenford's stories, finds the ford's spots and lifts the crate and the jug (#1019)", () => {
    expect(objectiveViews(71, [1, 0]).map((objective) => objective.text)).toEqual([
      "Inspect the frayed rope at Osk's post (done)",
      "Find Rope Block on the ford's bed, a few paces downstream of its middle stake: 0/1",
    ]);
    expect(objectiveViews(72, [1, 1, 0]).map((objective) => objective.text)).toEqual([
      "Inspect the ford's north stake (done)", "Inspect the ford's middle stake (done)", "Inspect the ford's south stake",
    ]);
    expect(objectiveViews(74, [0]).map((objective) => objective.text)).toEqual(["Raise the mill's brake wheel"]);
    expect(objectiveViews(75, [0]).map((objective) => objective.text)).toEqual([
      "Carry a jug from the alder spring to Innkeeper Hob Ferris",
    ]);
    expect(objectiveViews(77, [1, 1, 0]).map((objective) => objective.text)).toEqual([
      "Find Smuggler's Token in sailcloth among the alder roots, upstream of the boatman's mooring: 1/1",
      "Be heard by Boatman Teague (done)",
      "Tell Watchman Corwin what becomes of the Smuggler's Token",
    ]);
    // Wading on the ford's bed finds the block only there; the stakes are found standing at them.
    const rope = sheet({ entries: [{ quest: 71, progress: [1, 0, 0] }] });
    expect(evidenceInReach(rope, [109000, 9 + 90, 28800])).toBe(27);
    expect(evidenceInReach(rope, [108200, 9 + 90, 28750])).toBeNull();
    const survey = sheet({ entries: [{ quest: 72, progress: [1, 0, 0] }] });
    expect(evidenceInReach(survey, [108200, 9 + 90, 28750])).toBe(29);
    // The crate on the cart and the jug at the spring are lifted for their quests only.
    const wheel = sheet({ entries: [{ quest: 74, progress: [0, 0, 0] }] });
    expect(liftInReach(wheel, [104300, 977 + 90, 19800], false, [])).toBe(6);
    const water = sheet({ entries: [{ quest: 75, progress: [0, 0, 0] }] });
    expect(liftInReach(water, [96100, 815 + 90, 22100], false, [])).toBe(7);
    expect(liftInReach(wheel, [96100, 815 + 90, 22100], false, [])).toBeNull();
  });

  test("labels the ford's crossings, starts the cart at its carter and casts the lure at its stake (#1019)", () => {
    // *A Crossing Under Fire* (quest 73): Interact at Carter Aldo (NPC 64) starts his cart over.
    expect(objectiveViews(73, [0]).map((objective) => objective.text)).toEqual(["See Carter Aldo's cart over the ford"]);
    expect(questActionAt(sheet({ entries: [{ quest: 73, progress: [0, 0, 0] }] }), 64)).toBe(
      "See Carter Aldo's cart over the ford",
    );
    // *The Ford Watch* (quest 79): the barricade first, then the next cart.
    expect(questActionAt(sheet({ entries: [{ quest: 79, progress: [0, 0, 0] }] }), 64)).toBeNull();
    expect(objectiveViews(79, [1, 0]).map((objective) => objective.text)).toEqual([
      "Raise the ford barricade (done)",
      "See Carter Aldo's cart over the ford",
    ]);
    // *The River's Teeth* (quest 76): flank kills count up; the lure is cast at a stake by a crayfish
    // while the quest that supplied it is active.
    expect(objectiveViews(76, [1]).map((objective) => objective.text)).toEqual([
      "Bring down River Crayfish from the side or back: 1/2",
    ]);
    const stake = [93351, 487 + 90, 24371];
    expect(evidenceInReach(sheet({ entries: [{ quest: 76, progress: [0, 0, 0] }] }), stake)).toBe(32);
    expect(evidenceInReach(sheet({ entries: [{ quest: 76, progress: [2, 0, 0] }] }), stake)).toBe(32);
    expect(evidenceInReach(sheet({ entries: [{ quest: 75, progress: [0, 0, 0] }] }), stake)).toBeNull();
    // *Across the Reeds* (quest 78): Interact at Reedcutter Nell (NPC 65) asks her to follow.
    expect(questActionAt(sheet({ entries: [{ quest: 78, progress: [0, 0, 0] }] }), 65)).toBe(
      "Escort Reedcutter Nell to Fenwater Crossing",
    );
  });

  test("labels Westmere's lead, keeps the stash's directions until it is heard and casts Brann's lure (#1019)", () => {
    // *A Familiar Face* (quest 85): Interact at Drifter Ivo (NPC 67) asks for the lead; the stash's
    // landmark directions show only once he told them, though it can be found without them.
    const lead = "Learn where the net-cutters' stash is from Drifter Ivo, or find it yourself";
    expect(objectiveViews(85, [0, 0]).map((objective) => objective.text)).toEqual([lead, "Find Netcutter's Hook: 0/1"]);
    expect(objectiveViews(85, [1, 0]).map((objective) => objective.text)).toEqual([
      `${lead} (done)`,
      "Find Netcutter's Hook wrapped in oilcloth under the alders on the outflow's north bank, below the tarn: 0/1",
    ]);
    expect(questActionAt(sheet({ entries: [{ quest: 85, progress: [0, 0, 0] }] }), 67)).toBe(lead);
    // *Something in the Deep* (quest 82): the lure is cast at the beck mouth's stake.
    const stake = [-80600, -1911 + 90, -2300];
    expect(evidenceInReach(sheet({ entries: [{ quest: 82, progress: [0, 0, 0] }] }), stake)).toBe(38);
    expect(evidenceInReach(sheet({ entries: [{ quest: 81, progress: [0, 0, 0] }] }), stake)).toBeNull();
  });

  test("labels the delivery and finds the load Interact lifts through the shared rule (#1077)", () => {
    // Hilda's *The Last Sack* (quest 43): the sack on the Wolfrun cart, carried to Osric.
    expect(objectiveViews(43, [0]).map((objective) => objective.text)).toEqual([
      "Carry the last sack to Farmer Osric Mill",
    ]);
    const open = sheet({ entries: [{ quest: 43, progress: [0, 0, 0] }] });
    // Beside the cart; projections place the body centre 90 units up.
    const cart = [-6060, 1049 + 90, 1030];
    expect(liftInReach(open, cart, false, [])).toBe(1);
    expect(liftInReach(open, cart, true, [])).toBeNull();
    expect(liftInReach(sheet({ entries: [{ quest: 43, progress: [1, 0, 0] }] }), cart, false, [])).toBeNull();
    expect(liftInReach(open, [0, 90, 0], false, [])).toBeNull();
    // The viewer's own set-down sack comes first; another player's is theirs.
    const sack = (own: boolean) => ({ kind: "sack" as const, own, x: 0, y: 0, z: 50, facing: 0 });
    expect(liftInReach(open, [0, 90, 0], false, [sack(false), sack(true)])).toBe(0);
    expect(liftInReach(open, [0, 90, 0], false, [sack(false)])).toBeNull();
  });

  test("labels Millbrook's defence quests and heads the tracker with a running defence (#1019)", () => {
    expect(objectiveViews(44, [1, 0]).map((objective) => objective.text)).toEqual([
      "Raise the north barricade (done)",
      "Raise the east barricade",
    ]);
    expect(objectiveViews(45, [0]).map((objective) => objective.text)).toEqual([
      "Hold Millbrook Farm with 2 of its people standing",
    ]);
    expect(objectiveViews(46, [1, 0]).map((objective) => objective.text)).toEqual([
      "Breaches mended: 1/1",
      "Wounded tended: 0/1",
    ]);
    // A build's timber comes from Millbrook's pile; the zone checks reach and the site again.
    const pile = [7100, 1100 + 90, 4400];
    expect(liftInReach(sheet({ entries: [{ quest: 44, progress: [0, 0, 0] }] }), pile, false, [])).toBe(2);
    expect(liftInReach(sheet({ entries: [{ quest: 44, progress: [1, 1, 0] }] }), pile, false, [])).toBeNull();
    // Osric starts the defence.
    expect(questActionAt(sheet({ entries: [{ quest: 45, progress: [0, 0, 0] }] }), 4)).toBe(
      "Hold Millbrook Farm with 2 of its people standing",
    );
    const raid = { phase: 2, integrity: 90, aid: [], signs: false, warned: false, braced: [], scouted: false };
    expect(defenceStatus({ ...raid, standing: 3 })).toBe(
      "Millbrook Farm under attack: wave 2 of 3, 3 of 3 of its people standing (2 must stand)",
    );
    expect(defenceStatus({ ...raid, standing: null })).toBeNull();
    expect(defenceStatus(null)).toBeNull();
  });

  test("labels the NPC quest actions and picks the one Interact performs, in the quest's order (#1019)", () => {
    // *A Guard's Last Watch* (quest 35): bandage Tam Hollis (NPC 44), then lead him home.
    expect(objectiveViews(35, [1, 0]).map((objective) => objective.text)).toEqual([
      "Give Clean Bandage to Guardsman Tam Hollis (done)", "Escort Guardsman Tam Hollis to Greyhaven Outpost",
    ]);
    const fresh = sheet({ entries: [{ quest: 35, progress: [0, 0, 0] }] });
    expect(questActionAt(fresh, 44)).toBe("Give Clean Bandage to Guardsman Tam Hollis");
    expect(questActionAt(sheet({ entries: [{ quest: 35, progress: [1, 0, 0] }] }), 44)).toBe(
      "Escort Guardsman Tam Hollis to Greyhaven Outpost",
    );
    expect(questActionAt(sheet({ entries: [{ quest: 35, progress: [1, 1, 0] }] }), 44)).toBeNull();
    // *The Miller's Medicine* (quest 42): Jory gets his draught only after Hanne has the word.
    expect(questActionAt(sheet({ entries: [{ quest: 42, progress: [0, 0, 0] }] }), 41)).toBeNull();
    expect(questActionAt(sheet({ entries: [{ quest: 42, progress: [1, 0, 0] }] }), 41)).toBe("Give Fever Draught to Farmhand Jory");
    expect(questActionAt(null, 44)).toBeNull();
    // Trial kills, boulder hits and the watch post's walls read as counted objectives.
    expect(objectiveViews(37, [1, 0]).map((objective) => objective.text)).toEqual([
      "Redbrand Bandit slain with the loaned weapon: 1/2", "Speak with Smith Wulfric Hale",
    ]);
    expect(objectiveViews(38, [0])[0]?.text).toBe("Redbrand Bandit crushed by a boulder: 0/2");
    expect(objectiveViews(39, [1, 0])[0]?.text).toBe("Bring down the watch post's west wall (done)");
  });

  test("keeps the latest sheet and markers and ignores older ticks", () => {
    const state = new QuestState();
    state.update(pageView(projection(2, { inventory: Array(16).fill(null), quests: sheet({ markers: [{ npc: MARSHAL, marker: "available" }] }) })), catalog);
    expect(state.marker(MARSHAL)).toBe("available");
    expect(state.marker(TANNER)).toBeNull();
    state.update(pageView(projection(1, { inventory: Array(16).fill(null), quests: sheet() })), catalog);
    expect(state.marker(MARSHAL)).toBe("available");
    // A projection without a sheet keeps the received one.
    state.update(pageView(projection(3)), catalog);
    expect(state.sheet?.markers).toEqual([{ npc: MARSHAL, marker: "available" }]);
  });

  test("requests need reach and life; refusals and answers become feedback", () => {
    const state = new QuestState();
    const near = { npc: MARSHAL, name: "Marshal", inReach: true };
    expect(state.accept({ ...near, inReach: false }, 1)).toBeNull();
    expect(state.accept(null, 1)).toBeNull();
    expect(state.abandon(1)).toBeNull();
    expect(state.accept(near, 1)).toEqual({ kind: "accept-quest", npc: MARSHAL, quest: 1 });
    expect(state.feedback).toBe("Accepting…");
    // A pending request blocks repeats until the zone answers.
    expect(state.busy).toBe(true);
    expect(state.accept(near, 1)).toBeNull();
    expect(state.complete(near, 1, 0)).toBeNull();
    const refusal = (tick: number, event: ZoneEvent) => projection(tick, { events: [event] });
    // A refusal about another NPC does not answer it.
    state.update(pageView(refusal(1, { kind: "error", code: "invalid-quest", target: { kind: "npc", id: 3 } })), catalog);
    expect(state.feedback).toBe("Accepting…");
    state.update(pageView(refusal(2, { kind: "error", code: "quest-log-full", target: { kind: "npc", id: MARSHAL } })), catalog);
    expect(state.feedback).toBe("Your quest log is full. Abandon a quest first.");
    expect(state.complete(near, 1, 0)).toEqual({ kind: "complete-quest", npc: MARSHAL, quest: 1, choice: 0 });
    state.update(pageView(refusal(3, { kind: "error", code: "quest-incomplete", target: { kind: "npc", id: MARSHAL } })), catalog);
    expect(state.feedback).toBe("That quest is not complete yet.");

    const bag = Array(16).fill(null);
    state.update(pageView(projection(4, { inventory: bag, quests: sheet() })), catalog);
    state.update(pageView(projection(5, { inventory: bag, quests: sheet({ entries: [{ quest: 1, progress: [0, 0, 0] }] }) })), catalog);
    expect(state.feedback).toBe("Accepted: Trouble in the Woods.");
    state.update(pageView(refusal(6, { kind: "quest-progress", quest: 1, objective: 1, count: 2 })), catalog);
    expect(state.feedback).toBe("Supply Sack: 2/3");
    expect(state.abandon(1)).toEqual({ kind: "abandon-quest", quest: 1 });
    state.update(pageView(projection(7, { inventory: bag, quests: sheet() })), catalog);
    expect(state.feedback).toBe("Abandoned: Trouble in the Woods.");
    state.update(pageView(refusal(8, { kind: "quest-completed", quest: 2 })), catalog);
    expect(state.feedback).toBe("Pelts for the Tanner completed.");
    state.update(pageView(projection(9, { viewer: { ...HEALTHY_VIEWER, health: 0, dead: true } })), catalog);
    expect(state.accept(near, 1)).toBeNull();
    state.reset();
    expect([state.sheet, state.feedback]).toEqual([null, ""]);
  });

  test("a turn-in whose completion event was lost is answered by the next sheet", () => {
    const state = new QuestState();
    const near = { npc: MARSHAL, name: "Marshal", inReach: true };
    const bag = Array(16).fill(null);
    state.update(pageView(projection(1, { inventory: bag, quests: sheet({ entries: [{ quest: 1, progress: [6, 0, 0] }] }) })), catalog);
    expect(state.complete(near, 1, 0)).not.toBeNull();
    expect(state.feedback).toBe("Turning in…");
    // The projection carrying `quest-completed` never arrived; a periodic sheet did.
    state.update(pageView(projection(3, { inventory: bag, quests: sheet({ completed: [1] }) })), catalog);
    expect(state.feedback).toBe("Trouble in the Woods completed.");
    expect(state.busy).toBe(false);
  });

  test("an unanswered request stops blocking after three seconds", () => {
    const state = new QuestState();
    const near = { npc: MARSHAL, name: "Marshal", inReach: true };
    state.update(pageView(projection(10, { inventory: Array(16).fill(null), quests: sheet() })), catalog);
    expect(state.accept(near, 1)).not.toBeNull();
    state.update(pageView(projection(10 + 3 * TICK_HZ)), catalog);
    expect(state.busy).toBe(true);
    state.update(pageView(projection(11 + 3 * TICK_HZ)), catalog);
    expect(state.busy).toBe(false);
    expect(state.accept(near, 1)).not.toBeNull();
  });

  test("confirmed progress highlights its objective once; hydration, repeats and stale sheets do not", () => {
    const state = new QuestState();
    const bag = Array(16).fill(null);
    const wolves = (tick: number, count: number) =>
      projection(tick, { inventory: bag, quests: sheet({ entries: [{ quest: 1, progress: [count, 0, 0] }] }) });
    // The first sheet after a reset (initial load, refetch, reconnect) only synchronizes.
    state.update(pageView(wolves(10, 3)), catalog);
    expect([state.highlighted(1, 0), state.notice]).toEqual([false, ""]);
    state.update(pageView(wolves(11, 4)), catalog);
    expect(state.highlighted(1, 0)).toBe(true);
    expect(state.notice).toBe("");
    // A repeated sheet keeps the cue without renewing it; an older one is ignored.
    state.update(pageView(wolves(12, 4)), catalog);
    state.update(pageView(wolves(9, 2)), catalog);
    expect(state.sheet?.entries[0]?.progress[0]).toBe(4);
    state.update(pageView(wolves(11 + 3 * TICK_HZ, 4)), catalog);
    expect(state.highlighted(1, 0)).toBe(true);
    state.update(pageView(wolves(12 + 3 * TICK_HZ, 4)), catalog);
    expect(state.highlighted(1, 0)).toBe(false);
    state.reset();
    state.update(pageView(wolves(12 + 6 * TICK_HZ, 5)), catalog);
    expect([state.highlighted(1, 0), state.notice]).toEqual([false, ""]);
  });

  test("a confirmed completion shows a short notice and freshens the right turn-in marker", () => {
    const state = new QuestState();
    const bag = Array(16).fill(null);
    state.update(pageView(projection(1, { inventory: bag, quests: sheet({ entries: [{ quest: 1, progress: [1, 2, 0] }], markers: [{ npc: MARSHAL, marker: "in-progress" }] }) })), catalog);
    expect(state.freshlyReady(MARSHAL)).toBe(false);
    state.update(pageView(projection(2, { inventory: bag, quests: sheet({ entries: [{ quest: 1, progress: [1, 3, 0] }], markers: [{ npc: MARSHAL, marker: "complete" }] }) })), catalog);
    expect(state.notice).toBe("Trouble in the Woods ready — return to Marshal Elden Greywatch");
    expect(state.freshlyReady(MARSHAL)).toBe(true);
    expect(state.freshlyReady(TANNER)).toBe(false);
    // The cue expires on its own; dismissal never gates the turn-in.
    state.update(pageView(projection(2 + 7 * TICK_HZ, { inventory: bag, quests: sheet({ entries: [{ quest: 1, progress: [6, 0, 0] }], markers: [{ npc: MARSHAL, marker: "complete" }] }) })), catalog);
    expect([state.notice, state.freshlyReady(MARSHAL)]).toEqual(["", false]);
  });
});
