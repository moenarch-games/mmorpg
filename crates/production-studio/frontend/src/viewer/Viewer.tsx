// The synchronized 3D review of one revision (#1435): source or previous revision beside the
// candidate, one camera, clock and lighting, colour-coded overlays, the game's shapes from its
// geometry export, measured counts, byte verification and findings at sampled poses. It reads
// through the studio's API like the rest of the inbox and changes nothing.

import { useEffect, useMemo, useRef, useState } from "react";

import { api, type Anchor, type ArtifactRef, type Revision } from "../api";
import {
  anchorFor, candidateFrame, clipLibraries, defaultOverlays, FRAME_SECONDS, gameFrameSteps, gameSequence, LAYERS, layerStates, lodDistances, matchSubject, namedSubject,
  parseGeometryExport, scrub, sequenceDuration, step, timeline, toggle, validateCounts,
  type CameraView, type CandidateManifest, type Finding, type FrameStep, type GeometryExport, type LayerState, type Subject, type Validation,
  type View, type ViewRequest,
} from "./review";
import { ReviewScene, type SceneSnapshot } from "./scene";
import { textureNote } from "./textures";

declare global {
  interface Window { __productionReview?: { snapshot: () => SceneSnapshot; findings: () => Finding[]; layers: () => LayerState[]; ready: boolean } }
}

/** A revision the 3D review has nothing to draw for: said plainly, not raised as an error. */
class Unsupported extends Error {}

type Integrity = { name: string; expected: string; actual: string | null; ok: boolean; note: string };
type Loaded = {
  candidate: CandidateManifest;
  previous: CandidateManifest | null;
  exported: GeometryExport | null;
  exportProblem: string | null;
  subject: Subject | null;
  /** The subject `review_config.subject` names, bound or not. */
  namedSubject: string | null;
  integrity: Integrity[];
  levels: { level: number; bytes: ArrayBuffer }[];
  previousLevels: { level: number; bytes: ArrayBuffer }[];
  /** The verified clip libraries a clip-less candidate names (#1436); both panes play them. */
  clips: ArrayBuffer[];
};

async function sha256(bytes: ArrayBuffer): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/** Fetches a referenced file and checks its bytes against the manifest's digest. */
async function verified(token: string, project: string, ref: ArtifactRef, integrity: Integrity[], also?: { sha256: string; byteLength: number }) {
  const bytes = await (await api.blob(token, project, ref.sha256)).arrayBuffer();
  const actual = await sha256(bytes);
  const problems = [];
  if (actual !== ref.sha256) { problems.push("bytes do not hash to the studio manifest's digest"); }
  if (bytes.byteLength !== ref.bytes) { problems.push(`${bytes.byteLength} bytes, ${ref.bytes} declared`); }
  if (also && also.sha256 !== actual) { problems.push("the candidate manifest names other bytes"); }
  if (also && also.byteLength !== bytes.byteLength) { problems.push("the candidate manifest declares another length"); }
  integrity.push({ name: ref.name, expected: ref.sha256, actual, ok: problems.length === 0, note: problems.join("; ") || (also ? "matches the studio and candidate manifests" : "matches the studio manifest") });
  return { bytes, ok: problems.length === 0 };
}

async function loadRevision(token: string, project: string, revision: Revision, integrity: Integrity[]) {
  const manifest = revision.manifest;
  const { bytes, ok } = await verified(token, project, manifest.candidate, integrity);
  if (!ok) { throw new Error(`candidate manifest ${manifest.candidate.name} failed verification`); }
  let candidate: CandidateManifest;
  try { candidate = JSON.parse(new TextDecoder().decode(bytes)); } catch { throw new Error("the candidate manifest is not JSON"); }
  if (candidate.kind !== "asset-tooling.production-candidate" || !Array.isArray(candidate.lods)) {
    throw new Unsupported("The candidate manifest is not asset-tooling's production-candidate-v1, so there is nothing to draw in 3D. Compare the artifacts by hash above.");
  }
  const levels: { level: number; bytes: ArrayBuffer }[] = [];
  for (const lod of candidate.lods) {
    const ref = manifest.artifacts.find((artifact) => artifact.name === lod.path);
    const declared = candidate.artifacts.find((artifact) => artifact.path === lod.path);
    if (!ref) {
      integrity.push({ name: lod.path, expected: declared?.sha256 ?? "—", actual: null, ok: false, note: "the candidate names this level; the revision did not submit it" });
      continue;
    }
    const level = await verified(token, project, ref, integrity, declared);
    if (level.ok) { levels.push({ level: lod.level, bytes: level.bytes }); }
  }
  // A figure without clips of its own (asset-tooling#896's Ranger) names the clip libraries it was built for among its
  // sources; the revision submits them by the same digest, and every level plays them by joint name (#1436). The
  // review configuration may add the game's own (`clip_libraries`, artifact names), such as the clip a game sample plays.
  const clips: ArrayBuffer[] = [];
  for (const library of clipLibraries(candidate, manifest.artifacts, manifest.review_config)) {
    const ref = manifest.artifacts.find((artifact) => artifact.sha256 === library.sha256);
    if (!ref) {
      integrity.push({ name: `clip library ${library.source.slice(0, 40)}`, expected: library.source, actual: null, ok: false, note: "a clip library the candidate names; the revision did not submit it, so its clips are not played" });
      continue;
    }
    const verifiedLibrary = await verified(token, project, ref, integrity);
    if (verifiedLibrary.ok) { clips.push(verifiedLibrary.bytes); }
  }
  return { candidate, levels, clips };
}

async function loadAll(token: string, project: string, revision: Revision, previous: Revision | null): Promise<Loaded> {
  const integrity: Integrity[] = [];
  const { candidate, levels, clips } = await loadRevision(token, project, revision, integrity);
  let exported: GeometryExport | null = null;
  let exportProblem: string | null = "this revision names no game geometry export";
  const ref = revision.manifest.geometry_export;
  if (ref) {
    const { bytes, ok } = await verified(token, project, ref, integrity);
    if (ok) {
      const parsed = parseGeometryExport(new TextDecoder().decode(bytes));
      exported = parsed.export;
      exportProblem = parsed.problem;
    } else {
      exportProblem = "the geometry export failed verification";
    }
  }
  let previousCandidate: CandidateManifest | null = null;
  let previousLevels: { level: number; bytes: ArrayBuffer }[] = [];
  if (previous) {
    try {
      const earlier = await loadRevision(token, project, previous, []);
      previousCandidate = earlier.candidate;
      previousLevels = earlier.levels;
    } catch { /* an earlier revision the review cannot draw: compare with the source level only */ }
  }
  return { candidate, previous: previousCandidate, exported, exportProblem, subject: matchSubject(candidate, exported, namedSubject(revision.manifest.review_config)), namedSubject: namedSubject(revision.manifest.review_config), integrity, levels, previousLevels, clips };
}

/** Each overlay's state for this revision: drawn, or absent, inapplicable or invalid with its reason (#1536). */
function layersOf(review: ReviewScene, loaded: Loaded): LayerState[] {
  return layerStates({
    candidate: loaded.candidate,
    exported: loaded.exported,
    exportProblem: loaded.exportProblem,
    subject: loaded.subject,
    namedSubject: loaded.namedSubject,
    counts: review.layerCounts(),
  });
}

const LAYER_STATUS: Record<LayerState["status"], string> = { shown: "", absent: "absent", "not-applicable": "not applicable", invalid: "invalid" };

const STATUS_LABEL: Record<Finding["status"], string> = {
  match: "match",
  mismatch: "mismatch",
  "by-design": "differs by design",
  unsupported: "unsupported",
  info: "info",
};

export default function Viewer({ token, project, revision, previous, onAnchor, request }: {
  token: string;
  project: string;
  revision: Revision;
  previous: Revision | null;
  onAnchor: (anchor: Anchor) => void;
  request: { anchor: ViewRequest; nonce: number } | null;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const scene = useRef<ReviewScene | null>(null);
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [problem, setProblem] = useState<{ message: string; unsupported: boolean } | null>(null);
  const [reference, setReference] = useState<"source" | "previous">("source");
  const [view, setView] = useState<View>(() => ({
    lod: 0,
    forcedLod: null,
    camera: { kind: "orbit", distance: 4, fov: 50, azimuth: 30, elevation: 15 },
    timeline: timeline(),
    sampleId: null,
    overlays: defaultOverlays(),
  }));
  const [light, setLight] = useState({ azimuth: 215, elevation: 50, intensity: 1 });
  const [findings, setFindings] = useState<Finding[]>([]);
  const [snapshot, setSnapshot] = useState<SceneSnapshot | null>(null);
  // The bytes under review, not the periodically refreshed task, decide when to load again.
  const key = useMemo(() => JSON.stringify([revision.identity, previous?.identity ?? null]), [revision.identity, previous?.identity]);

  useEffect(() => {
    let alive = true;
    setLoaded(null);
    setProblem(null);
    loadAll(token, project, revision, previous).then((result) => { if (alive) { setLoaded(result); } }, (error: Error) => { if (alive) { setProblem({ message: error.message, unsupported: error instanceof Unsupported }); } });
    return () => { alive = false; };
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps

  // Build the scene once the bytes are in.
  useEffect(() => {
    if (!loaded || !canvas.current) { return; }
    const review = new ReviewScene(canvas.current, view);
    scene.current = review;
    let alive = true;
    review.setGame(loaded.exported, loaded.subject);
    const usePrevious = reference === "previous" && loaded.previous && loaded.previousLevels.length > 0;
    const left = usePrevious
      ? { candidate: loaded.previous!, levels: loaded.previousLevels, label: `Revision ${previous!.number}`, clips: loaded.clips }
      : { candidate: loaded.candidate, levels: loaded.levels.filter((level) => level.level === Math.min(...loaded.levels.map((l) => l.level))), label: "Source (LOD0)", clips: loaded.clips };
    (async () => {
      try {
        await review.load(1, { candidate: loaded.candidate, levels: loaded.levels, label: `Candidate r${revision.number}`, clips: loaded.clips });
        await review.load(0, left);
      } catch (error) {
        if (alive) { setProblem({ message: `The models could not be read: ${(error as Error).message}`, unsupported: false }); }
        return;
      }
      if (!alive) { return; }
      const distances = lodDistances(loaded.candidate.lods, loaded.candidate.review?.views ?? []);
      const clips = review.clipNames();
      const humanoid = loaded.subject?.kind === "humanoid";
      const first: View = {
        ...review.view,
        camera: { ...review.view.camera, kind: loaded.exported ? "game" : "orbit", distance: humanoid ? loaded.exported!.camera.startDistanceMetres : distances.near },
        timeline: humanoid
          ? { ...timeline({ mode: "game", state: "attack", duration: sequenceDuration(gameSequence(loaded.subject, "attack")), loop: true }) }
          : timeline({ mode: "clip", clip: clips[0] ?? null, duration: clips[0] ? review.clipDuration(clips[0]) : 0 }),
      };
      review.setView(first);
      setFindings(review.compare());
      review.update();
      setView(review.view);
      setSnapshot(review.snapshot());
      window.__productionReview = { snapshot: () => review.snapshot(), findings: () => review.compare(), layers: () => layersOf(review, loaded), ready: true };
    })();
    const unsubscribe = review.subscribe(() => { setView(review.view); setSnapshot(review.snapshot()); });
    return () => {
      alive = false;
      unsubscribe();
      review.dispose();
      scene.current = null;
      if (window.__productionReview) { window.__productionReview.ready = false; }
    };
  }, [loaded, reference]); // eslint-disable-line react-hooks/exhaustive-deps

  const apply = (next: View) => {
    setView(next);
    if (scene.current) {
      scene.current.setView(next);
      setView(scene.current.view);
      setSnapshot(scene.current.snapshot());
    }
  };
  useEffect(() => { scene.current?.setLight(light); }, [light]);

  // A comment's "show" asks for its anchored view.
  useEffect(() => {
    if (!request || !scene.current) { return; }
    const r = request.anchor;
    let next = { ...view };
    if (r.lod !== null) { next.forcedLod = r.lod; }
    if (r.camera) { next.camera = { ...next.camera, ...r.camera } as CameraView; }
    if (r.layers) { next.overlays = Object.fromEntries(LAYERS.map((layer) => [layer.id, layer.id === "mesh" || r.layers!.includes(layer.id)])) as View["overlays"]; }
    if (r.gameState && loaded?.subject) {
      next.timeline = timeline({ mode: "game", state: r.gameState, duration: sequenceDuration(gameSequence(loaded.subject, r.gameState)), time: r.time ?? 0 });
    } else if (r.clip) {
      next.timeline = timeline({ mode: "clip", clip: r.clip, duration: scene.current.clipDuration(r.clip), time: r.time ?? 0 });
    }
    next = { ...next, timeline: scrub(next.timeline, next.timeline.time) };
    apply(next);
  }, [request?.nonce]); // eslint-disable-line react-hooks/exhaustive-deps

  if (problem) {
    return (
      <section className="review3d" aria-labelledby="viewer-heading">
        <h3 id="viewer-heading">3D review</h3>
        {problem.unsupported ? <p className="small">{problem.message}</p> : <p className="problem" role="alert">{problem.message}</p>}
      </section>
    );
  }
  if (!loaded) {
    return <section className="review3d" aria-labelledby="viewer-heading" aria-busy="true"><h3 id="viewer-heading">3D review</h3><p>Loading and verifying the candidate's bytes…</p></section>;
  }

  const candidate = loaded.candidate;
  const distances = lodDistances(candidate.lods, candidate.review?.views ?? []);
  const t = view.timeline;
  const clips = scene.current?.clipNames() ?? [];
  const states = [...new Set((loaded.subject?.samples ?? []).map((sample) => sample.state))];
  const contactTick = loaded.exported?.checks?.contactTick;
  const attack = gameSequence(loaded.subject, "attack");
  const steps: FrameStep[] = [...candidateFrame(candidate).steps, ...(loaded.exported ? gameFrameSteps(loaded.exported, loaded.subject) : [])];
  const measured = scene.current?.measured(1) ?? [];
  const layers = scene.current && snapshot ? layersOf(scene.current, loaded) : [];
  const validations: Validation[] = [
    ...loaded.integrity.map((row) => ({ ok: row.ok, what: `bytes of ${row.name}`, detail: `${row.note} (${(row.actual ?? "missing").slice(0, 12)})` })),
    ...validateCounts(candidate, measured),
    ...(candidate.technicalChecks ?? []).map((check) => ({ ok: check.status === "pass" || check.status === "waived", what: `producer check ${check.id}`, detail: check.status + (check.reason ? `: ${check.reason}` : "") })),
  ];
  const panes = snapshot?.panes ?? [];
  const sample = snapshot?.sample ?? null;
  const time = t.time;
  const frameNumber = Math.round(time / FRAME_SECONDS);
  const tick = t.mode === "game" && loaded.subject ? (gameSequence(loaded.subject, t.state ?? "")[0]?.tick ?? 0) + frameNumber : null;
  const setCamera = (camera: Partial<CameraView>) => apply({ ...view, camera: { ...view.camera, ...camera } });
  const setTimeline = (next: typeof t) => apply({ ...view, timeline: next });

  return (
    <section className="review3d" aria-labelledby="viewer-heading">
      <h3 id="viewer-heading">3D review</h3>
      {candidate.review?.instructions?.map((line) => <p key={line} className="instructions">{line}</p>)}
      {snapshot && textureNote(snapshot.textures) && <p className="problem texture-note" role="status">{textureNote(snapshot.textures)}</p>}
      <div className="stage">
        <canvas ref={canvas} aria-label={`3D comparison: ${panes[0]?.label ?? "reference"} on the left, ${panes[1]?.label ?? "candidate"} on the right`} data-testid="review-canvas" />
        <span className="pane-label left">{panes[0]?.label} · LOD{panes[0]?.lod}</span>
        <span className="pane-label right">{panes[1]?.label} · LOD{panes[1]?.lod} {view.forcedLod === null ? "(automatic)" : "(forced)"}</span>
        <span className="pane-time">{t.clip ?? (t.mode === "game" ? `game: ${t.state}` : "bind pose")} · {time.toFixed(3)} s · frame {frameNumber}{tick !== null ? ` · tick ${tick}${tick === contactTick ? " (contact)" : ""}` : ""} · {snapshot?.camera.distance.toFixed(1)} m</span>
      </div>

      <div className="controls">
        <fieldset>
          <legend>Compare</legend>
          <label><span>Left pane</span>
            <select value={reference} onChange={(event) => setReference(event.target.value as typeof reference)}>
              <option value="source">Source level (LOD0) of this revision</option>
              {loaded.previous && <option value="previous">Revision {previous?.number} at the same LOD</option>}
            </select>
          </label>
          <span className="small">LOD</span>
          <div className="segmented" role="radiogroup" aria-label="Candidate LOD">
            <button type="button" role="radio" aria-checked={view.forcedLod === null} onClick={() => apply({ ...view, forcedLod: null })}>Auto</button>
            {candidate.lods.map((lod) => (
              <button key={lod.level} type="button" role="radio" aria-checked={view.forcedLod === lod.level} onClick={() => apply({ ...view, forcedLod: lod.level })}>LOD{lod.level}</button>
            ))}
          </div>
        </fieldset>

        <fieldset>
          <legend>Camera</legend>
          <div className="segmented" role="radiogroup" aria-label="Camera mode">
            <button type="button" role="radio" aria-checked={view.camera.kind === "game"} disabled={!loaded.exported} onClick={() => setCamera({ kind: "game" })}>Game</button>
            <button type="button" role="radio" aria-checked={view.camera.kind === "orbit"} onClick={() => setCamera({ kind: "orbit" })}>Orbit</button>
          </div>
          <div className="presets">
            <button type="button" className="quiet" onClick={() => setCamera({ distance: distances.near })}>Near {distances.near.toFixed(1)} m</button>
            <button type="button" className="quiet" onClick={() => setCamera({ distance: distances.switch })}>Switch {distances.switch.toFixed(1)} m</button>
            <button type="button" className="quiet" onClick={() => setCamera({ distance: distances.far })}>Far {distances.far.toFixed(1)} m</button>
          </div>
          <label><span>Distance {view.camera.distance.toFixed(1)} m</span>
            <input type="range" aria-label="Camera distance" min={Math.log(0.5)} max={Math.log(200)} step={0.01} value={Math.log(view.camera.distance)} onChange={(event) => setCamera({ distance: Math.exp(Number(event.target.value)) })} />
          </label>
          <label><span>Field of view {Math.round(view.camera.fov)}°</span>
            <input type="range" aria-label="Field of view" min={5} max={90} step={1} value={view.camera.fov} onChange={(event) => setCamera({ fov: Number(event.target.value) })} />
          </label>
          <div className="presets">
            {([["Front", 180], ["Side", 90], ["Back", 0]] as const).map(([name, azimuth]) => (
              <button key={name} type="button" className="quiet" onClick={() => setCamera({ kind: "orbit", azimuth, elevation: 10 })}>{name}</button>
            ))}
          </div>
          {loaded.exported && view.camera.kind === "game" && (view.camera.distance < loaded.exported.camera.distanceRangeMetres[0] || view.camera.distance > loaded.exported.camera.distanceRangeMetres[1]) && (
            <p className="small">Beyond the player camera's {loaded.exported.camera.distanceRangeMetres.join("–")} m: the game rig seen from another player's distance.</p>
          )}
        </fieldset>

        <fieldset>
          <legend>Time</legend>
          <label><span>Plays</span>
            <select aria-label="Timeline source" value={t.mode === "game" ? `state:${t.state}` : `clip:${t.clip ?? ""}`} onChange={(event) => {
              const [kind, name] = event.target.value.split(/:(.*)/s);
              setTimeline(kind === "state"
                ? timeline({ mode: "game", state: name, duration: sequenceDuration(gameSequence(loaded.subject, name)), speed: t.speed })
                : timeline({ mode: "clip", clip: name || null, duration: name ? scene.current?.clipDuration(name) ?? 0 : 0, speed: t.speed }));
            }}>
              {states.length > 0 && <optgroup label="Game samples (the presenter's clips)">{states.map((state) => <option key={state} value={`state:${state}`}>{state}</option>)}</optgroup>}
              <optgroup label="Candidate clips">
                <option value="clip:">bind pose</option>
                {clips.map((clip) => <option key={clip} value={`clip:${clip}`}>{clip}</option>)}
              </optgroup>
            </select>
          </label>
          <div className="transport">
            <button type="button" aria-label="Previous frame" onClick={() => setTimeline(step(t, -1))}>⏮</button>
            <button type="button" aria-label={t.playing ? "Pause" : "Play"} onClick={() => setTimeline({ ...t, playing: !t.playing })}>{t.playing ? "⏸" : "▶"}</button>
            <button type="button" aria-label="Next frame" onClick={() => setTimeline(step(t, 1))}>⏭</button>
            <select aria-label="Speed" value={t.speed} onChange={(event) => setTimeline({ ...t, speed: Number(event.target.value) })}>
              {[0.1, 0.25, 0.5, 1, 2].map((speed) => <option key={speed} value={speed}>{speed}×</option>)}
            </select>
            {t.mode === "game" && t.state === "attack" && contactTick !== undefined && attack.length > 0 && (
              <button type="button" className="quiet" onClick={() => setTimeline(scrub({ ...t, playing: false }, (contactTick - attack[0].tick) * FRAME_SECONDS))}>Contact frame</button>
            )}
          </div>
          <label><span>Scrub</span>
            <input type="range" aria-label="Scrub" min={0} max={Math.max(t.duration, 0)} step={FRAME_SECONDS} value={t.time} disabled={t.duration <= 0} onChange={(event) => setTimeline(scrub({ ...t, playing: false }, Number(event.target.value)))} />
          </label>
          {sample && <p className="small">Game sample <code>{sample}</code></p>}
        </fieldset>

        <fieldset>
          <legend>Lighting</legend>
          <label><span>Sun azimuth {light.azimuth}°</span><input type="range" aria-label="Sun azimuth" min={0} max={360} value={light.azimuth} onChange={(event) => setLight({ ...light, azimuth: Number(event.target.value) })} /></label>
          <label><span>Sun elevation {light.elevation}°</span><input type="range" aria-label="Sun elevation" min={5} max={90} value={light.elevation} onChange={(event) => setLight({ ...light, elevation: Number(event.target.value) })} /></label>
          <label><span>Intensity {light.intensity.toFixed(2)}</span><input type="range" aria-label="Light intensity" min={0.2} max={2} step={0.05} value={light.intensity} onChange={(event) => setLight({ ...light, intensity: Number(event.target.value) })} /></label>
        </fieldset>

        <fieldset className="overlays">
          <legend>Overlays</legend>
          {LAYERS.map((layer) => {
            const state = layers.find((each) => each.id === layer.id);
            const shown = !state || state.status === "shown";
            return (
              <div key={layer.id} className={`layer ${state?.status ?? "shown"}`} data-layer-state={state?.status ?? "shown"} data-layer-id={layer.id}>
                <label className="inline" title={state?.reason}>
                  <input type="checkbox" checked={shown && view.overlays[layer.id]} disabled={!shown} onChange={() => apply({ ...view, overlays: toggle(view.overlays, layer.id) })} data-layer={layer.id} />
                  <span className="swatch" data-colour={layer.colour} ref={(el) => { if (el) { el.style.background = layer.colour; } }} aria-hidden="true" />
                  {layer.label}
                  {!shown && state && <span className="layer-status"> — {LAYER_STATUS[state.status]}</span>}
                </label>
                {state && (!shown || layer.side === "game" || layer.id === "sockets") && <span className="small layer-reason">{state.reason}</span>}
              </div>
            );
          })}
        </fieldset>
      </div>

      <p>
        <button type="button" className="primary" onClick={() => onAnchor(anchorFor(view))}>Comment on this view</button>{" "}
        <span className="small">fills the comment's anchor with this LOD, clip and time, camera and overlays.</span>
      </p>

      <div className="readouts">
        <section aria-labelledby="counts-heading">
          <h4 id="counts-heading">Counts (measured from the loaded bytes)</h4>
          <table className="readout">
            <thead><tr><th scope="col">Level</th><th scope="col">Triangles</th><th scope="col">Vertices</th><th scope="col">Materials</th><th scope="col">Bones</th><th scope="col">Switch</th></tr></thead>
            <tbody>
              {measured.map((m) => {
                const declared = candidate.lods.find((lod) => lod.level === m.level);
                return (
                  <tr key={m.level} className={panes[1]?.lod === m.level ? "current-lod" : undefined}>
                    <td>LOD{m.level}</td><td>{m.triangles}</td><td>{m.vertices}</td><td>{m.materials.length} <span className="small">{m.materials.join(", ")}</span></td><td>{m.bones}</td>
                    <td>{declared?.switchDistanceM ? `${declared.switchDistanceM} m` : "—"}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </section>

        <section aria-labelledby="validation-heading">
          <h4 id="validation-heading">Technical validation</h4>
          <ul className="checks-list">
            {validations.map((row, i) => (
              <li key={`${row.what}-${i}`} className={row.ok ? "pass" : "fail"}>
                <span className="mark" aria-hidden="true">{row.ok ? "✓" : "✗"}</span><strong>{row.what}</strong> <span className="small">— {row.detail}</span>
              </li>
            ))}
          </ul>
        </section>

        <section aria-labelledby="frame-heading">
          <h4 id="frame-heading">Common frame</h4>
          <ul className="frame-steps">
            {steps.map((s) => <li key={s.what} className={s.supported ? undefined : "problem"}><strong>{s.side}</strong>: {s.what}</li>)}
            {snapshot && loaded.subject?.kind === "humanoid" && <li><strong>presentation</strong>: figure scaled ×{snapshot.scale} to the collision height, as the clients draw it</li>}
            {loaded.exportProblem && <li className="problem">{loaded.exportProblem}</li>}
            {loaded.exported && (
              <li className={loaded.subject ? undefined : "problem"}><strong>game</strong>: {loaded.exported.game.revision}{loaded.subject
                ? `, subject ${loaded.subject.id}${loaded.namedSubject ? " (named by review_config.subject)" : ` (drawn as ${loaded.candidate.logicalAssetId})`}`
                : loaded.namedSubject
                  ? `: review_config.subject ${loaded.namedSubject} is not among the export's subjects (${loaded.exported.subjects.map((s) => s.id).join(", ")}); game layers are not shown`
                  : `: no subject is drawn as ${loaded.candidate.logicalAssetId} (the export has ${loaded.exported.subjects.map((s) => s.id).join(", ")}) and review_config names none; game layers are not shown`}</li>
            )}
          </ul>
        </section>

        <section aria-labelledby="findings-heading">
          <h4 id="findings-heading">Findings at sampled poses <span className="small">(review evidence; nothing is changed)</span></h4>
          <p className="small">
            {(["mismatch", "match", "by-design", "unsupported", "info"] as const).map((status) => `${findings.filter((f) => f.status === status).length} ${STATUS_LABEL[status]}`).join(" · ")}
          </p>
          <table className="readout findings">
            <thead><tr><th scope="col">Status</th><th scope="col">Layer</th><th scope="col">Pose</th><th scope="col">Compared</th><th scope="col">Result</th></tr></thead>
            <tbody>
              {findings.map((finding, i) => (
                <tr key={i} className={`finding ${finding.status}`}>
                  <td><span className={`status ${finding.status}`}>{STATUS_LABEL[finding.status]}</span></td>
                  <td>{finding.layer}</td><td>{finding.pose}</td><td>{finding.what}</td><td>{finding.detail}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      </div>
    </section>
  );
}
