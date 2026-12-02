import { useEffect, useRef, useState } from "react";

import { api, type Anchor, type Revision, type Task } from "../api";
import { formatRoute } from "../route";
import { approvedStages, reference, STAGES, terrainReview, verifiedBytes, type TerrainReview as Terrain } from "./review";

type View = { pair: number; zoom: number; x: number; y: number };
const INITIAL: View = { pair: 0, zoom: 1, x: 50, y: 50 };

export default function TerrainReview({ token, project, revision, task, onAnchor, request }: {
  token: string; project: string; revision: Revision; task: Task;
  onAnchor: (anchor: Anchor) => void;
  request: { anchor: Anchor; nonce: number } | null;
}) {
  let terrain: Terrain | null = null;
  let invalid: string | null = null;
  try { terrain = terrainReview(revision.manifest); } catch (error) { invalid = (error as Error).message; }
  const [view, setView] = useState<View>(INITIAL);
  const [images, setImages] = useState<Record<string, string>>({});
  const [problem, setProblem] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const drag = useRef<{ x: number; y: number; start: View } | null>(null);

  useEffect(() => {
    let active = true;
    const urls: string[] = [];
    setImages({}); setProblem(null); setLoading(true); setView(INITIAL);
    async function load() {
      const current = terrainReview(revision.manifest);
      if (!current) { return; }
      // Check the source manifest as well as each displayed image. URLs are only local blobs.
      const names = [...new Set([current.source, ...current.pairs.flatMap((p) => [p.baseline, p.candidate])])];
      const loaded = await Promise.all(names.map(async (name) => {
        const ref = reference(revision.manifest, name);
        const bytes = await verifiedBytes(ref, await api.blob(token, project, ref.sha256));
        if (name === current.source) { return [name, ""] as const; }
        if (!["image/png", "image/jpeg"].includes(ref.media_type ?? "")) { throw new Error(`${name}: unsupported terrain image type`); }
        const url = URL.createObjectURL(new Blob([bytes], { type: ref.media_type }));
        urls.push(url);
        if (!active) { URL.revokeObjectURL(url); }
        return [name, url] as const;
      }));
      if (active) { setImages(Object.fromEntries(loaded)); setLoading(false); }
    }
    load().catch((error: Error) => { if (active) { setProblem(error.message); setLoading(false); } });
    return () => { active = false; urls.forEach((url) => URL.revokeObjectURL(url)); };
  }, [token, project, revision.identity]);

  useEffect(() => {
    if (!request?.anchor.camera?.startsWith("terrain ")) { return; }
    const parts = request.anchor.camera.slice(8).split(",").map(Number);
    if (parts.length !== 4 || !parts.every(Number.isFinite)) { return; }
    const [pair, zoom, x, y] = parts;
    if (!Number.isInteger(pair) || pair < 0 || pair >= (terrain?.pairs.length ?? 0)) { return; }
    setView({ pair, zoom: Math.min(8, Math.max(1, zoom)), x: Math.min(100, Math.max(0, x)), y: Math.min(100, Math.max(0, y)) });
  }, [request]);

  if (invalid) { return <section><h3>Terrain review</h3><p role="alert" className="problem">{invalid}</p></section>; }
  if (!terrain) { return null; }
  const pair = terrain.pairs[view.pair];
  const approved = approvedStages(task, revision.number);
  const paneLabel = (side: "baseline" | "candidate") => {
    if (terrain.historical) { return "Historical evidence"; }
    return side === "baseline" ? "Accepted baseline" : "Candidate";
  };
  const move = (dx: number, dy: number) => setView((v) => ({ ...v, x: Math.min(100, Math.max(0, v.x + dx)), y: Math.min(100, Math.max(0, v.y + dy)) }));
  return (
    <section className="terrain-review" aria-labelledby="terrain-heading">
      <h3 id="terrain-heading">{terrain.region} · {terrain.historical ? "adopted reference" : `${terrain.stage} review`}</h3>
      {terrain.historical && <p className="banner ok">Adopted reference · Delving Heights was adopted on 2 December 2026. These are historical comparison sheets, not a new adoption request.</p>}
      {!terrain.historical && <ol className="terrain-stages" aria-label="Landscape review sequence">
        {STAGES.map((stage) => <li key={stage} aria-current={terrain.stage === stage ? "step" : undefined}>{stage}: {approved.has(stage) ? "approved in this snapshot" : "not approved"}</li>)}
      </ol>}
      {loading && <p role="status">Verifying terrain evidence…</p>}
      {problem && <p role="alert" className="problem">{problem}</p>}
      {!loading && !problem && <>
        <div className="terrain-controls">
          <label>Comparison<select value={view.pair} onChange={(e) => setView({ ...INITIAL, pair: Number(e.target.value) })}>{terrain.pairs.map((p, index) => <option key={p.label} value={index}>{p.label}</option>)}</select></label>
          <label>Zoom<input type="range" min={1} max={8} step={0.25} value={view.zoom} onChange={(e) => setView({ ...view, zoom: Number(e.target.value) })} /></label>
          <button type="button" className="quiet" onClick={() => setView({ ...INITIAL, pair: view.pair })}>Fit both views</button>
          <button type="button" className="primary" onClick={() => onAnchor({ component: terrain.region, layer: pair?.label ?? terrain.stage, camera: `terrain ${view.pair},${view.zoom},${view.x},${view.y}` })}>Comment on terrain view</button>
        </div>
        <div className="terrain-panes">
          {pair && (terrain.historical ? ["candidate"] as const : ["baseline", "candidate"] as const).map((side) => <figure key={side} className={terrain.historical ? "terrain-historical" : undefined}>
            <figcaption>{paneLabel(side)}</figcaption>
            <div className="terrain-map" tabIndex={0} role="group" aria-label={`${side} terrain map. Arrow keys pan; plus and minus zoom.`}
              onKeyDown={(e) => {
                const delta: Record<string, [number, number]> = { ArrowLeft: [-5, 0], ArrowRight: [5, 0], ArrowUp: [0, -5], ArrowDown: [0, 5] };
                const d = delta[e.key];
                if (d) { e.preventDefault(); move(...d); }
                if (["+", "=", "-"].includes(e.key)) { e.preventDefault(); setView((v) => ({ ...v, zoom: Math.min(8, Math.max(1, v.zoom + (e.key === "-" ? -0.5 : 0.5))) })); }
              }}
              onPointerDown={(e) => { drag.current = { x: e.clientX, y: e.clientY, start: view }; e.currentTarget.setPointerCapture(e.pointerId); }}
              onPointerMove={(e) => {
                if (!drag.current) { return; }
                const d = drag.current;
                setView({ ...d.start, x: Math.min(100, Math.max(0, d.start.x - (e.clientX - d.x) / 4)), y: Math.min(100, Math.max(0, d.start.y - (e.clientY - d.y) / 4)) });
              }} onPointerUp={() => { drag.current = null; }} onPointerCancel={() => { drag.current = null; }}>
              <img src={images[pair[side]]} alt={`${pair.label}: ${side}`} draggable={false} style={{ width: `${view.zoom * 100}%`, height: `${view.zoom * 100}%`, left: `${-(view.zoom - 1) * view.x}%`, top: `${-(view.zoom - 1) * view.y}%` }} />
            </div>
          </figure>)}
        </div>
        {pair && <p className="small">{pair.note}</p>}
      </>}
      {([ ["Parameters", terrain.settings], ["Seed hierarchy", terrain.seeds], ["Input identity and generator versions", terrain.inputs], ["Protected areas and conflicts", terrain.conflicts], ["Terrain checks", terrain.checks] ] as const).map(([label, value]) => <details key={label}><summary>{label}</summary><pre>{JSON.stringify(value, null, 2)}</pre></details>)}
      <details><summary>Region review history</summary><ul>{task.revisions.map((r) => {
        let config: Terrain | null;
        try { config = terrainReview(r.manifest); } catch { return <li key={r.number}>r{r.number} · unsupported terrain configuration</li>; }
        if (!config) { return null; }
        const decision = task.decisions.find((d) => d.revision === r.number);
        return <li key={r.number}><a href={formatRoute({ project, task: task.id, revision: r.number })}>r{r.number} · {config.stage}</a> · {decision?.verdict ?? "awaiting decision"}{config.snapshot !== terrain.snapshot && " · superseded inputs"}</li>;
      })}</ul></details>
    </section>
  );
}
