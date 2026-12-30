// Compose and try on (#1541), apart from the drawn scene so they are tested directly: which look a figure
// part belongs to, where each other part of it comes from (its own candidate, or the accepted
// release), which part level a pane draws, which catalogue items fit each socket and the exact
// transform an item rides its socket by. The game supplies all of it in its geometry export's
// `catalogue` (docs/GAMEPLAY_GEOMETRY_EXPORT.md); the studio interprets nothing else. Choices here
// are viewer state only: they never touch the candidate, its review identity or a decision.

import * as THREE from "three";

// ---------------------------------------------------------------------------------------------
// The game's catalogue

type Vec3 = [number, number, number];
type Quat = [number, number, number, number];

/** A file a released part or item is drawn from: as its glTF names it, and its bytes' digest. */
export type CatalogueFile = { uri: string; path: string; sha256: string; bytes: number };
export type Release = { bundle: string; release: string | null; gltf: string; files: CatalogueFile[] };
export type LookPart = { asset: string; kind: "body" | "garment" | string; slot?: string; mesh?: string; hides?: string[] | null; release: Release | null };
export type Look = {
  id: string;
  label: string;
  class?: string;
  figure: string;
  parts: LookPart[];
  dressed: { item: string; socket: string }[];
  loadout?: string;
};
export type CatalogueSocket = { id: string; joint: string; translation: Vec3; rotation: Quat; accepts?: string[]; attachFrame?: string };
/** A body: its sockets, held-item scale and the rig's shared clip libraries (by digest, as candidates name them). */
export type FigureEntry = { figure: string; body: string; heldItemScale: number; sockets: CatalogueSocket[]; clipLibraries?: CatalogueFile[] };
export type ItemFrame = { name: string; translation: Vec3; rotation: Quat };
export type CatalogueItem = { item: string; roles: string[]; frames: ItemFrame[]; release: Release };
export type Catalogue = {
  rules?: Record<string, string>;
  figures: FigureEntry[];
  looks: Look[];
  items: CatalogueItem[];
  missing?: { what: string; why: string }[];
};

/** Where the catalogue came from: the revision's own export, or the project's reference export (not reviewed). */
export type CatalogueSource = { catalogue: Catalogue; revision: string; origin: "revision" | "reference" } | { catalogue: null; reason: string };

/** The catalogue of a parsed geometry export, or why it has none. */
export function catalogueOf(exported: { catalogue?: unknown; game?: { revision?: string } } | null): Catalogue | null {
  const value = exported?.catalogue as Catalogue | undefined;
  if (!value || !Array.isArray(value.looks) || !Array.isArray(value.items) || !Array.isArray(value.figures)) { return null; }
  return value;
}

// ---------------------------------------------------------------------------------------------
// Compose: the look a part belongs to and where its other parts come from

/** The looks that include `asset` as one of their parts (a body, or a garment fitted to one). */
export function looksWith(catalogue: Catalogue | null, asset: string): Look[] {
  return (catalogue?.looks ?? []).filter((look) => look.parts.some((part) => part.asset === asset));
}

/** The look to offer first: the one whose class the asset names (the Ranger's belts → the Ranger's look), else the first. */
export function preferredLook(looks: Look[], asset: string): Look | null {
  return looks.find((look) => look.class && asset.includes(`.${look.class.toLowerCase()}.`)) ?? looks.find((look) => look.class === "Ranger") ?? looks[0] ?? null;
}

/** A task of the project, as the inbox lists it. */
export type TaskRow = { id: number; asset: string; state: string; revision: number; updated_at: number };

/** Where a part of the look is drawn from. */
export type PartSource =
  | { kind: "self" }
  | { kind: "candidate"; task: number; revision: number; state: string }
  | { kind: "release"; release: Release }
  | { kind: "missing"; reason: string };

/**
 * Each part of `look` and what draws it: the reviewed part itself; another part that is a candidate draws its task's
 * latest revision (the most recently updated task of that asset, rejected ones aside); any other part its accepted
 * release from the catalogue; otherwise the reason it cannot be drawn.
 */
export function partSources(look: Look, asset: string, tasks: TaskRow[]): { part: LookPart; source: PartSource }[] {
  return look.parts.map((part) => {
    if (part.asset === asset) { return { part, source: { kind: "self" } }; }
    const task = tasks
      .filter((row) => row.asset === part.asset && row.state !== "rejected")
      .sort((a, b) => b.updated_at - a.updated_at || b.id - a.id)[0];
    if (task) { return { part, source: { kind: "candidate", task: task.id, revision: task.revision, state: task.state } }; }
    if (part.release) { return { part, source: { kind: "release", release: part.release } }; }
    return { part, source: { kind: "missing", reason: `no task reviews ${part.asset} and the catalogue lists no release files for it` } };
  });
}

/** How a part's source is labelled in the panes and the part list. */
export function sourceLabel(source: PartSource): string {
  switch (source.kind) {
    case "self": return "this candidate";
    case "candidate": return `candidate: task ${source.task} r${source.revision} (${source.state.replace("_", " ")})`;
    case "release": return `accepted release${source.release.release ? ` ${source.release.release}` : ""}`;
    case "missing": return `not drawn: ${source.reason}`;
  }
}

/**
 * The level of a part a pane draws while it shows `wanted`: the same level when the part has it, else its nearest
 * level below (a release has only its one), else its lowest.
 */
export function partLevel(levels: number[], wanted: number): number | null {
  if (levels.length === 0) { return null; }
  const sorted = [...levels].sort((a, b) => a - b);
  if (sorted.includes(wanted)) { return wanted; }
  const below = sorted.filter((level) => level < wanted);
  return below.length ? below[below.length - 1] : sorted[0];
}

/** The body region nodes the shown garments hide, as the clients' resolve does. */
export function hiddenRegions(look: Look | null, shown: Record<string, boolean>): Set<string> {
  const hidden = new Set<string>();
  for (const part of look?.parts ?? []) {
    if (part.kind === "garment" && shown[part.asset] !== false) { for (const region of part.hides ?? []) { hidden.add(region); } }
  }
  return hidden;
}

// ---------------------------------------------------------------------------------------------
// Try on: the items each socket accepts, and how an item rides it

/** The figure whose sockets a part is reviewed on: the figure of a look that includes it. */
export function figureFor(catalogue: Catalogue | null, asset: string, look: Look | null): FigureEntry | null {
  const figure = look?.figure ?? looksWith(catalogue, asset)[0]?.figure;
  return catalogue?.figures.find((entry) => entry.figure === figure) ?? null;
}

/** Whether `item` fits `socket`: one of its roles is among the socket's accepts. */
export function fits(item: CatalogueItem, socket: CatalogueSocket): boolean {
  return (socket.accepts ?? []).some((role) => item.roles.includes(role));
}

export type SocketChoice = {
  socket: CatalogueSocket;
  items: CatalogueItem[];
  status: "offered" | "absent" | "unsupported";
  reason: string;
};

/** Every socket of the figure with the catalogue items that fit it, or why none can be tried on it. */
export function socketChoices(catalogue: Catalogue | null, figure: FigureEntry | null, joints: Set<string>): SocketChoice[] {
  if (!catalogue || !figure) { return []; }
  return figure.sockets.map((socket) => {
    const items = catalogue.items.filter((item) => fits(item, socket)).sort((a, b) => a.item.localeCompare(b.item));
    if (!joints.has(socket.joint)) {
      return { socket, items, status: "unsupported", reason: `the candidate's levels have no joint ${socket.joint}` };
    }
    if (items.length === 0) {
      return { socket, items, status: "absent", reason: `no catalogue item has a role this socket accepts (${(socket.accepts ?? []).join(", ") || "none declared"})` };
    }
    return { socket, items, status: "offered", reason: `${items.length} compatible item${items.length === 1 ? "" : "s"} (${(socket.accepts ?? []).join(", ")})` };
  });
}

/** The held-item scale an item takes on `socket`: the figure's, except headwear and hair, which follow the body. */
export function heldScale(figure: FigureEntry, socket: CatalogueSocket): number {
  const accepts = socket.accepts ?? [];
  return accepts.includes("armor") || accepts.includes("hair") ? 1 : figure.heldItemScale;
}

const frameMatrix = (frame: { translation: Vec3; rotation: Quat }, scale = 1) =>
  new THREE.Matrix4().compose(new THREE.Vector3(...frame.translation), new THREE.Quaternion(...frame.rotation), new THREE.Vector3(scale, scale, scale));

/**
 * The item's transform in its socket's joint frame, as both clients attach socket items: the socket's offset, the held
 * scale about the grip, then the item moved so its attach frame (`grip`) lands on the socket.
 */
export function attachMatrix(figure: FigureEntry, socket: CatalogueSocket, item: CatalogueItem): number[] {
  const frameName = socket.attachFrame ?? "grip";
  const frame = item.frames.find((each) => each.name === frameName);
  const matrix = frameMatrix(socket, heldScale(figure, socket));
  if (frame) { matrix.multiply(frameMatrix(frame).invert()); }
  return matrix.elements;
}

/** The try-on choices of a look's class loadout: its dressed items on their sockets, where the figure has them. */
export function dressedChoices(look: Look | null, choices: SocketChoice[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const dressed of look?.dressed ?? []) {
    const choice = choices.find((each) => each.socket.id === dressed.socket);
    if (choice?.status === "offered" && choice.items.some((item) => item.item === dressed.item)) { out[dressed.socket] = dressed.item; }
  }
  return out;
}

/** A released glTF with every relative URI it names rewritten to the URL its verified bytes are served from. */
export function rewriteUris(gltf: { buffers?: { uri?: string }[]; images?: { uri?: string }[] }, urls: Map<string, string>): { text: string; unresolved: string[] } {
  const unresolved: string[] = [];
  const copy = JSON.parse(JSON.stringify(gltf));
  for (const key of ["buffers", "images"] as const) {
    for (const entry of copy[key] ?? []) {
      if (!entry.uri || entry.uri.startsWith("data:")) { continue; }
      const url = urls.get(entry.uri);
      if (url) { entry.uri = url; } else { unresolved.push(entry.uri); }
    }
  }
  return { text: JSON.stringify(copy), unresolved };
}

/** The catalogue's clip library of this digest, which a part names among its sources but its revision did not submit. */
export function catalogueClip(catalogue: Catalogue | null, sha256: string): CatalogueFile | null {
  for (const figure of catalogue?.figures ?? []) {
    const file = figure.clipLibraries?.find((each) => each.sha256 === sha256);
    if (file) { return file; }
  }
  return null;
}
