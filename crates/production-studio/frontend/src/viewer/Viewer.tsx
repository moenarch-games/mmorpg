// The synchronized 3D review of one revision (#1435): source or previous revision beside the
// candidate, one camera, clock and lighting, colour-coded overlays, the game's shapes from its
// geometry export, measured counts, byte verification and findings at sampled poses. It reads
// through the studio's API like the rest of the inbox and changes nothing.

import { useEffect, useMemo, useRef, useState } from "react";

import { type Anchor, type Revision } from "../api";
import { FieldPanel, Panel } from "../panel";
import { type CatalogueSource } from "./compose";
import { loadCatalogue, loadReference, loadRevision, Unsupported, verified, type Integrity, type LoadedReference } from "./load";
import {
  anchorFor, candidateFrame, defaultOverlays, FRAME_SECONDS, gameFrameSteps, gameSequence, LAYERS, layerStates, lodDistances, matchSubject, namedSubject,
  parseGeometryExport, scrub, sequenceDuration, step, timeline, toggle, validateCounts,
  type CameraView, type CandidateManifest, type Finding, type FrameStep, type GeometryExport, type LayerState, type Subject, type Validation,
  type View, type ViewRequest,
} from "./review";
import { ReviewScene, type SceneSnapshot } from "./scene";
import { textureNote } from "./textures";
import Wardrobe from "./Wardrobe";
import { ViewerFallback, type FallbackKind } from "./Fallback";
import { CONTEXT_LOST, isWebGLError, probeWebGL, WEBGL_DISABLED, type WebGLStatus } from "./webgl";

declare global {
  interface Window { __productionReview?: { snapshot: () => SceneSnapshot; findings: () => Finding[]; layers: () => LayerState[]; ready: boolean } }
}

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
  /** The game's catalogue for compose and try-on (#1541), or why there is none. */
  catalogue: CatalogueSource;
  /** The reference model the revision declares for the ghost layer (#1622), verified, or why it cannot be drawn. */
  reference: LoadedReference | null;
};

async function loadAll(token: string, project: string, revision: Revision, previous: Revision | null): Promise<Loaded> {
  const integrity: Integrity[] = [];
  const exportIntegrity: Integrity[] = [];
  let exported: GeometryExport | null = null;
  let exportProblem: string | null = "this revision names no game geometry export";
  const ref = revision.manifest.geometry_export;
  if (ref) {
    const { bytes, ok } = await verified(token, project, ref, exportIntegrity);
    if (ok) {
      const parsed = parseGeometryExport(new TextDecoder().decode(bytes));
      exported = parsed.export;
      exportProblem = parsed.problem;
    } else {
      exportProblem = "the geometry export failed verification";
    }
  }
  // The game's catalogue (#1541): compose and try-on, and the shared clips a part names but did not submit.
  const catalogue = await loadCatalogue(token, project, exported);
  const { candidate, levels, clips } = await loadRevision(token, project, revision, integrity, catalogue.catalogue);
  integrity.push(...exportIntegrity);
  let previousCandidate: CandidateManifest | null = null;
  let previousLevels: { level: number; bytes: ArrayBuffer }[] = [];
  if (previous) {
    try {
      const earlier = await loadRevision(token, project, previous, [], catalogue.catalogue);
      previousCandidate = earlier.candidate;
      previousLevels = earlier.levels;
    } catch { /* an earlier revision the review cannot draw: compare with the source level only */ }
  }
  return { candidate, previous: previousCandidate, exported, exportProblem, subject: matchSubject(candidate, exported, namedSubject(revision.manifest.review_config)), namedSubject: namedSubject(revision.manifest.review_config), integrity, levels, previousLevels, clips, catalogue, reference: await loadReference(token, project, revision) };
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
    ghost: ghostState(review, loaded.reference),
  });
}

/** The ghost layer's state (#1622): the declared reference drawn and how it is posed, or why it is not drawn. */
function ghostState(review: ReviewScene, reference: LoadedReference | null): { status: LayerState["status"]; reason: string } | undefined {
  if (!reference) { return undefined; }
  if (reference.problem) { return { status: "invalid", reason: reference.problem }; }
  const ghost = review.ghostSummary();
  if (review.ghostProblem || !ghost || ghost.meshes === 0) {
    return { status: "invalid", reason: review.ghostProblem ?? `${reference.label} has no mesh to draw` };
  }
  const posed = ghost.joints === 0
    ? "it has no joints, so it stands at its own rest pose"
    : ghost.anchor && ghost.posed === 0
      ? `at its rest pose, placed so that its ${ghost.anchor} is the piece's ${ghost.anchor}, where the figure's socket puts the piece`
    : ghost.posed === ghost.joints
      ? `posed by the candidate's skeleton (all ${ghost.joints} joints) and clip`
      : `posed by the candidate's skeleton and clip on ${ghost.posed} of its ${ghost.joints} joints; the candidate lacks the others, which stay at rest`;
  return { status: "shown", reason: `${reference.label}, translucent and context only (never part of the candidate, its counts or checks): ${posed}` };
}

/** A pane label's note of the look's other parts it draws (#1541) and of the ghost (#1622). */
function composed(pane: SceneSnapshot["panes"][number] | undefined): string {
  const drawn = pane?.parts.filter((part) => part.drawn).length ?? 0;
  const parts = drawn ? ` + ${drawn} part${drawn === 1 ? "" : "s"}${pane?.candidateDrawn === false ? " (candidate hidden)" : ""}` : "";
  return parts + (pane?.ghost?.drawn ? " + ghost" : "");
}

const LAYER_STATUS: Record<LayerState["status"], string> = { shown: "", absent: "absent", "not-applicable": "not applicable", invalid: "invalid" };

const STATUS_LABEL: Record<Finding["status"], string> = {
  match: "match",
  mismatch: "mismatch",
  "by-design": "differs by design",
  unsupported: "unsupported",
  info: "info",
};

type ViewerProps = {
  token: string;
  project: string;
  revision: Revision;
  previous: Revision | null;
  onAnchor: (anchor: Anchor) => void;
  request: { anchor: ViewRequest; nonce: number } | null;
};

/**
 * The review, or the fallback when this browser cannot draw it (#1620): WebGL is asked for before
 * anything is fetched, a renderer that still fails to build and a lost context show the same panel,
 * and Retry asks again and builds the review from scratch.
 */
export default function Viewer(props: ViewerProps & { probe?: () => WebGLStatus }) {
  const { probe = probeWebGL, ...rest } = props;
  const [failure, setFailure] = useState<{ kind: FallbackKind; reason: string } | null>(() => {
    const status = probe();
    return status.ok ? null : { kind: "webgl", reason: status.reason };
  });
  const [attempt, setAttempt] = useState(0);
  const retry = () => {
    const status = probe();
    setFailure(status.ok ? null : { kind: "webgl", reason: status.reason });
    setAttempt((n) => n + 1);
  };
  if (failure) {
    return <ViewerFallback token={rest.token} project={rest.project} revision={rest.revision} kind={failure.kind} reason={failure.reason} onRetry={retry} />;
  }
  return <ReviewViewer key={attempt} {...rest} onFailure={(kind, reason) => setFailure({ kind, reason })} />;
}

function ReviewViewer({ token, project, revision, previous, onAnchor, request, onFailure }: ViewerProps & {
  onFailure: (kind: FallbackKind, reason: string) => void;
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
  // The scene once both panes are loaded, for compose and try-on (#1541).
  const [ready, setReady] = useState<ReviewScene | null>(null);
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
    const element = canvas.current;
    let review: ReviewScene;
    try {
      review = new ReviewScene(element, view);
    } catch (error) {
      // The probe passed but the renderer still could not get a context (#1620).
      onFailure(isWebGLError(error) ? "webgl" : "error", isWebGLError(error) ? WEBGL_DISABLED : (error as Error).message);
      return;
    }
    scene.current = review;
    // A lost context (GPU reset, too many contexts) shows the fallback rather than a frozen view.
    const lost = (event: Event) => { event.preventDefault(); onFailure("lost", CONTEXT_LOST); };
    element.addEventListener("webglcontextlost", lost);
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
        // The ghost is context: one that cannot be read is said under its layer, never refuses the review (#1622).
        if (loaded.reference?.bytes) {
          try { await review.setGhost(loaded.reference.bytes); } catch (error) { review.ghostProblem = `${loaded.reference.label} could not be read as glTF: ${(error as Error).message}`; }
        }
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
      setReady(review);
    })();
    const unsubscribe = review.subscribe(() => { setView(review.view); setSnapshot(review.snapshot()); });
    return () => {
      alive = false;
      element.removeEventListener("webglcontextlost", lost);
      unsubscribe();
      review.dispose();
      scene.current = null;
      setReady(null);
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
        <span className="pane-label left">{panes[0]?.label} · LOD{panes[0]?.lod}{composed(panes[0])}</span>
        <span className="pane-label right">{panes[1]?.label} · LOD{panes[1]?.lod} {view.forcedLod === null ? "(automatic)" : "(forced)"}{composed(panes[1])}</span>
        <span className="pane-time">{t.clip ?? (t.mode === "game" ? `game: ${t.state}` : "bind pose")} · {time.toFixed(3)} s · frame {frameNumber}{tick !== null ? ` · tick ${tick}${tick === contactTick ? " (contact)" : ""}` : ""} · {snapshot?.camera.distance.toFixed(1)} m</span>
      </div>

      <div className="controls">
        <FieldPanel id="viewer.compare" title="Compare">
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
        </FieldPanel>

        <FieldPanel id="viewer.camera" title="Camera">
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
        </FieldPanel>

        <FieldPanel id="viewer.time" title="Time">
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
        </FieldPanel>

        <FieldPanel id="viewer.lighting" title="Lighting" defaultOpen="wide" aside={`${light.azimuth}° · ${light.elevation}° · ×${light.intensity.toFixed(2)}`}>
          <label><span>Sun azimuth {light.azimuth}°</span><input type="range" aria-label="Sun azimuth" min={0} max={360} value={light.azimuth} onChange={(event) => setLight({ ...light, azimuth: Number(event.target.value) })} /></label>
          <label><span>Sun elevation {light.elevation}°</span><input type="range" aria-label="Sun elevation" min={5} max={90} value={light.elevation} onChange={(event) => setLight({ ...light, elevation: Number(event.target.value) })} /></label>
          <label><span>Intensity {light.intensity.toFixed(2)}</span><input type="range" aria-label="Light intensity" min={0.2} max={2} step={0.05} value={light.intensity} onChange={(event) => setLight({ ...light, intensity: Number(event.target.value) })} /></label>
        </FieldPanel>

        <FieldPanel id="viewer.overlays" title="Overlays" className="overlays" defaultOpen="wide" aside={`${LAYERS.filter((layer) => view.overlays[layer.id]).length} of ${LAYERS.length} on`}>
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
                {state && (!shown || layer.side !== "candidate" || layer.id === "sockets") && <span className="small layer-reason">{state.reason}</span>}
              </div>
            );
          })}
        </FieldPanel>
      </div>

      <Wardrobe token={token} project={project} asset={candidate.logicalAssetId} source={loaded.catalogue} review={ready} referenceLabel={panes[0]?.label ?? "the reference pane"} />

      <p>
        <button type="button" className="primary" onClick={() => onAnchor(anchorFor(view))}>Comment on this view</button>{" "}
        <span className="small">fills the comment's anchor with this LOD, clip and time, camera and overlays.</span>
      </p>

      <div className="readouts">
        <Panel level={4} id="viewer.counts" title="Counts" aside="(measured from the loaded bytes)" defaultOpen="wide">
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
        </Panel>

        <Panel level={4} id="viewer.validation" title="Technical validation" aside={validations.every((row) => row.ok) ? `all ${validations.length} pass` : `${validations.filter((row) => !row.ok).length} of ${validations.length} failing`}>
          <ul className="checks-list">
            {validations.map((row, i) => (
              <li key={`${row.what}-${i}`} className={row.ok ? "pass" : "fail"}>
                <span className="mark" aria-hidden="true">{row.ok ? "✓" : "✗"}</span><strong>{row.what}</strong> <span className="small">— {row.detail}</span>
              </li>
            ))}
          </ul>
        </Panel>

        <Panel level={4} id="viewer.frame" title="Common frame" defaultOpen="wide">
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
        </Panel>

        <Panel level={4} id="viewer.findings" title="Findings at sampled poses" aside={`(review evidence; nothing is changed) · ${findings.filter((f) => f.status === "mismatch").length} mismatch`} defaultOpen="wide">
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
        </Panel>
      </div>
    </section>
  );
}
