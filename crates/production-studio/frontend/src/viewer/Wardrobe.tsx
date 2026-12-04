// Compose and try on (#1541): show a figure part alone or with the other parts of a look on the
// shared rig, each part shown or hidden in both panes, and try every compatible catalogue item on
// each socket the figure declares. What it draws comes from the game's catalogue (the revision's
// geometry export, else the project's published reference export) and the studio's verified
// bytes. Everything here is viewer state: it never changes the candidate, its review identity or a
// decision.

import { useEffect, useMemo, useRef, useState } from "react";

import { api, type Revision } from "../api";
import {
  attachMatrix, dressedChoices, figureFor, hiddenRegions, looksWith, partSources, preferredLook, socketChoices, sourceLabel,
  type CatalogueSource, type Look, type PartSource, type SocketChoice,
} from "./compose";
import { loadRelease, loadRevision, type Levels } from "./load";
import type { PartInput, ReviewScene } from "./scene";

/** One part of the composed look and how far its loading got. */
type PartState = { asset: string; kind: string; source: PartSource; status: "self" | "loading" | "drawn" | "failed"; reason: string };
type TryState = { item: string; status: "loading" | "attached" | "failed"; reason: string };

export type WardrobeState = {
  catalogue: { origin: string; revision: string } | { problem: string } | null;
  looks: string[];
  look: string | null;
  parts: PartState[];
  shown: Record<string, boolean>;
  sockets: { socket: string; joint: string; status: SocketChoice["status"]; reason: string; items: string[] }[];
  tryOn: Record<string, TryState>;
};

declare global {
  interface Window { __productionWardrobe?: WardrobeState }
}

/** What a part draws in each pane: the candidate pane every level, the reference pane its lowest. */
type PartBytes = { label: string; candidate: PartInput["levels"]; reference: PartInput["levels"] };

export default function Wardrobe({ token, project, asset, source, review, referenceLabel }: {
  token: string;
  project: string;
  /** The candidate's logical asset. */
  asset: string;
  /** The game's catalogue, read with the revision. */
  source: CatalogueSource;
  /** The scene once both panes are loaded; a new scene is dressed again from what was loaded. */
  review: ReviewScene | null;
  referenceLabel: string;
}) {
  const [lookId, setLookId] = useState<string>("");
  const [parts, setParts] = useState<PartState[]>([]);
  const [shown, setShown] = useState<Record<string, boolean>>({});
  const [choices, setChoices] = useState<Record<string, string>>({});
  const [tries, setTries] = useState<Record<string, TryState>>({});
  // Verified bytes, kept so a rebuilt scene (another reference pane) is dressed without fetching again.
  const partBytes = useRef(new Map<string, PartBytes>());
  const itemText = useRef(new Map<string, string>());
  const urls = useRef<string[]>([]);

  useEffect(() => () => { for (const url of urls.current) { URL.revokeObjectURL(url); } }, []);

  const catalogue = source.catalogue;
  const looks = useMemo(() => looksWith(catalogue, asset), [catalogue, asset]);
  const look: Look | null = looks.find((each) => each.id === lookId) ?? null;
  const figure = figureFor(catalogue, asset, look ?? preferredLook(looks, asset));
  const sockets = useMemo(() => (review ? socketChoices(catalogue, figure, review.jointNames()) : []), [review, catalogue, figure]);

  // Load the other parts of the chosen look, then draw them in both panes.
  useEffect(() => {
    if (!look) { setParts([]); return; }
    let alive = true;
    (async () => {
      let tasks: Awaited<ReturnType<typeof api.tasks>> = [];
      try { tasks = await api.tasks(token, project); } catch { /* the look draws releases only */ }
      const sources = partSources(look, asset, tasks);
      const states: PartState[] = sources.map(({ part, source: from }) => ({
        asset: part.asset,
        kind: part.kind,
        source: from,
        status: from.kind === "self" ? "self" : from.kind === "missing" ? "failed" : "loading",
        reason: sourceLabel(from),
      }));
      if (alive) { setParts(states); }
      for (const [i, { part, source: from }] of sources.entries()) {
        if (from.kind === "self" || from.kind === "missing") { continue; }
        try {
          if (!partBytes.current.has(part.asset)) { partBytes.current.set(part.asset, await fetchPart(token, project, from, sourceLabel(from), urls.current)); }
          states[i] = { ...states[i], status: "drawn" };
        } catch (error) {
          states[i] = { ...states[i], status: "failed", reason: `${sourceLabel(from)}: ${(error as Error).message}` };
        }
        if (alive) { setParts([...states]); }
      }
    })();
    return () => { alive = false; };
  }, [look?.id, asset, token, project]); // eslint-disable-line react-hooks/exhaustive-deps

  // Draw the loaded parts in the scene (again after the scene is rebuilt).
  useEffect(() => {
    if (!review) { return; }
    let alive = true;
    (async () => {
      const wanted = new Set(parts.filter((part) => part.status === "drawn").map((part) => part.asset));
      for (const pane of [0, 1]) {
        for (const existing of review.panes[pane].parts.map((part) => part.asset)) {
          if (!wanted.has(existing)) { review.removePart(pane, existing); }
        }
      }
      for (const assetId of wanted) {
        const bytes = partBytes.current.get(assetId);
        if (!bytes) { continue; }
        for (const pane of [1, 0]) {
          if (!alive || review.panes[pane].parts.some((part) => part.asset === assetId)) { continue; }
          await review.addPart(pane, { asset: assetId, label: bytes.label, levels: pane === 1 ? bytes.candidate : bytes.reference });
        }
      }
      if (alive) { review.setParts(shown, hiddenRegions(look, shown)); }
    })();
    return () => { alive = false; };
  }, [review, parts]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => { review?.setParts(shown, hiddenRegions(look, shown)); }, [review, shown, look]);

  // Put the chosen items on their sockets (again after the scene is rebuilt).
  useEffect(() => {
    if (!review || !catalogue || !figure) { return; }
    let alive = true;
    (async () => {
      for (const choice of sockets) {
        const socket = choice.socket;
        const itemId = choices[socket.id];
        if (!itemId) { review.setTryOn(socket.id, null); continue; }
        const item = catalogue.items.find((each) => each.item === itemId);
        if (!item) { continue; }
        setTries((current) => ({ ...current, [socket.id]: { item: itemId, status: "loading", reason: "" } }));
        try {
          let text = itemText.current.get(itemId);
          if (!text) {
            const released = await loadRelease(token, project, item.release);
            urls.current.push(...released.urls);
            text = released.text;
            itemText.current.set(itemId, text);
          }
          const { scene: model } = await review.parseModel(text);
          if (!alive) { return; }
          const lacking = review.setTryOn(socket.id, { socket: socket.id, item: itemId, joint: socket.joint, matrix: attachMatrix(figure, socket, item), model });
          setTries((current) => ({ ...current, [socket.id]: { item: itemId, status: "attached", reason: lacking ? `${lacking} level${lacking === 1 ? "" : "s"} lack joint ${socket.joint}` : `on ${socket.joint}, by its grip` } }));
        } catch (error) {
          review.setTryOn(socket.id, null);
          setTries((current) => ({ ...current, [socket.id]: { item: itemId, status: "failed", reason: (error as Error).message } }));
        }
      }
    })();
    return () => { alive = false; };
  }, [review, choices, catalogue, figure]); // eslint-disable-line react-hooks/exhaustive-deps

  const state: WardrobeState = {
    catalogue: source.catalogue ? { origin: source.origin, revision: source.revision } : { problem: source.reason },
    looks: looks.map((each) => each.id),
    look: look?.id ?? null,
    parts,
    shown,
    sockets: sockets.map((choice) => ({ socket: choice.socket.id, joint: choice.socket.joint, status: choice.status, reason: choice.reason, items: choice.items.map((item) => item.item) })),
    tryOn: Object.fromEntries(Object.entries(tries).filter(([socket]) => choices[socket])),
  };
  useEffect(() => { window.__productionWardrobe = state; });

  if (!source.catalogue || !catalogue) {
    return <section className="wardrobe" data-testid="wardrobe"><h4>Compose and try on</h4><p className="small layer-reason" data-catalogue-problem>No catalogue: {source.catalogue === null ? source.reason : ""}</p></section>;
  }
  const visible = (id: string) => shown[id] !== false;
  const offered = sockets.filter((choice) => choice.status === "offered");
  const unoffered = sockets.filter((choice) => choice.status !== "offered");

  return (
    <section className="wardrobe" data-testid="wardrobe" aria-labelledby="wardrobe-heading">
      <h4 id="wardrobe-heading">Compose and try on <span className="small">(viewer only: never changes the candidate, its identity or a decision)</span></h4>
      <p className="small">
        Catalogue: game {source.revision}, {source.origin === "revision" ? "from this revision's geometry export" : "from the project's published reference export (context only, not part of this revision's review)"}.
      </p>
      <div className="controls">
        <fieldset>
          <legend>Look</legend>
          <label><span>Compose</span>
            <select aria-label="Look" value={lookId} onChange={(event) => { setLookId(event.target.value); setShown({}); }}>
              <option value="">Alone: this part only</option>
              {looks.map((each) => <option key={each.id} value={each.id}>{each.label} ({each.parts.length} parts)</option>)}
            </select>
          </label>
          {looks.length === 0 && <p className="small layer-reason">No look of the catalogue includes {asset}; it is shown alone.</p>}
          {look && (
            <ul className="parts" aria-label="Parts of the look">
              {parts.map((part) => (
                <li key={part.asset} data-part={part.asset} data-part-status={part.status}>
                  <label className="inline">
                    <input type="checkbox" data-part-toggle={part.asset} checked={visible(part.asset) && part.status !== "failed"} disabled={part.status === "failed" || part.status === "loading"}
                      onChange={() => setShown({ ...shown, [part.asset]: !visible(part.asset) })} />
                    {part.asset}
                  </label>
                  <span className="small layer-reason"> — {part.status === "loading" ? `loading ${part.reason}…` : part.reason}</span>
                </li>
              ))}
            </ul>
          )}
          {look && <p className="small">Both panes draw every shown part: {referenceLabel} at its lowest level, the candidate pane at the level it shows (a part without that level its nearest below). Shown garments hide the body regions they cover, as the clients do.</p>}
        </fieldset>
        <fieldset className="sockets">
          <legend>Sockets{figure ? ` (${figure.body})` : ""}</legend>
          {!figure && <p className="small layer-reason">No look of the catalogue includes {asset}, so its figure's sockets are unknown.</p>}
          {figure && (
            <p>
              <button type="button" className="quiet" disabled={!look && !preferredLook(looks, asset)} onClick={() => setChoices(dressedChoices(look ?? preferredLook(looks, asset), sockets))}>
                Dress the class loadout
              </button>{" "}
              <button type="button" className="quiet" onClick={() => setChoices({})}>Take everything off</button>
            </p>
          )}
          {offered.map((choice) => {
            const tried = tries[choice.socket.id];
            return (
              <div key={choice.socket.id} className="socket" data-socket={choice.socket.id} data-socket-status={choice.status}>
                <label><span>{choice.socket.id} <span className="small">({choice.socket.joint})</span></span>
                  <select aria-label={`Item on ${choice.socket.id}`} data-socket-select={choice.socket.id} value={choices[choice.socket.id] ?? ""}
                    onChange={(event) => setChoices({ ...choices, [choice.socket.id]: event.target.value })}>
                    <option value="">nothing</option>
                    {choice.items.map((item) => <option key={item.item} value={item.item}>{item.item}</option>)}
                  </select>
                </label>
                {choices[choice.socket.id] && tried && <span className={`small ${tried.status === "failed" ? "problem" : "layer-reason"}`} data-try-status={tried.status}>{tried.status}: {tried.reason}</span>}
              </div>
            );
          })}
          {unoffered.length > 0 && (
            <details>
              <summary className="small">{unoffered.length} socket{unoffered.length === 1 ? "" : "s"} without an item to try</summary>
              <ul className="small">
                {unoffered.map((choice) => <li key={choice.socket.id} data-socket={choice.socket.id} data-socket-status={choice.status}><code>{choice.socket.id}</code> — {choice.status}: {choice.reason}</li>)}
              </ul>
            </details>
          )}
          {(catalogue.missing ?? []).length > 0 && (
            <details>
              <summary className="small">What the catalogue does not cover</summary>
              <ul className="small">{catalogue.missing!.map((entry) => <li key={entry.what}><strong>{entry.what}</strong>: {entry.why}</li>)}</ul>
            </details>
          )}
        </fieldset>
      </div>
    </section>
  );
}

/** A part's verified bytes: another candidate's latest revision (every level), or its accepted release (one level). */
async function fetchPart(token: string, project: string, source: PartSource, label: string, urls: string[]): Promise<PartBytes> {
  if (source.kind === "candidate") {
    const task = await api.task(token, project, source.task);
    const latest: Revision = task.revisions[task.revisions.length - 1];
    const { levels } = await loadRevision(token, project, latest, []);
    if (levels.length === 0) { throw new Error("none of its levels passed verification"); }
    const asInput = (each: Levels) => each.map(({ level, bytes }) => ({ level, source: bytes }));
    const lowest = Math.min(...levels.map((each) => each.level));
    return { label, candidate: asInput(levels), reference: asInput(levels.filter((each) => each.level === lowest)) };
  }
  if (source.kind === "release") {
    const released = await loadRelease(token, project, source.release);
    urls.push(...released.urls);
    return { label, candidate: [{ level: 0, source: released.text }], reference: [{ level: 0, source: released.text }] };
  }
  throw new Error("nothing to draw");
}
