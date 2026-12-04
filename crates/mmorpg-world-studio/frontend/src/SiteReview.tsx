import { useEffect, useState, type FormEvent } from "react";

type Stage = "site" | "layout";
type Profile = {
  seed: number;
  purpose?: string;
  maxGradePercent?: number;
  targetMetres?: number;
  padReliefCm?: number;
  pin?: [number, number] | null;
  benchSide?: string;
};
type Plan = {
  site: [number, number]; road: string; distanceCm: number; totalRiseAndFallCm: number;
  padReliefCm: number; steepestRiseCmPerStep: number; stepCm: number;
};
type Diff = {
  add: Plan | { placements: { asset: string; collision: unknown[] }[] };
  alternatives?: { suitable: number; rejected: { reason: string; count: number; exampleCm: number[] }[] };
};
type Revision = { hash: string; stale: string | null; profile: Profile; diff: Diff };
type Layer = { draft: Revision | null; accepted: Revision | null };
type Review = {
  version: number; problem: string | null; terrain: { terrain: string; fixture: string } | null;
  site: Layer; layout: Layer; history: { version: number; stage: Stage; action: string; hash: string }[];
};

const revisionPath = (hash: string) => `/site-revisions/${hash}`;

function CandidateForm({ stage, current, busy, bake }: {
  stage: Stage; current?: Profile; busy: boolean;
  bake: (profile: Record<string, unknown>) => void;
}) {
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const values = new FormData(event.currentTarget);
    const profile: Record<string, unknown> = {};
    for (const [key, value] of values) {
      if (value === "") continue;
      if (key === "purpose" || key === "benchSide") profile[key] = value;
      else if (key === "pin") profile[key] = String(value).split(",").map(Number);
      else profile[key] = Number(value);
    }
    const button = (event.nativeEvent as SubmitEvent).submitter;
    if (button instanceof HTMLButtonElement && button.value === "reroll" && current) {
      profile.seed = ((Number(profile.seed ?? current.seed)) + 1) % (2 ** 32);
    }
    bake(profile);
  };
  return <form onSubmit={submit}>
    <fieldset disabled={busy}>
      <legend>{stage === "site" ? "Site requirements" : "Local layout"}</legend>
      {stage === "site" ? <>
        <label>Purpose <select name="purpose" defaultValue={current?.purpose ?? "trail rest"}>
          <option value="trail rest">Trail rest</option><option value="trail lookout">Trail lookout</option>
        </select></label>
        <label>Travel target (m) <input name="targetMetres" type="number" min="16" max="64" required defaultValue={current?.targetMetres ?? 32}/></label>
        <label>Maximum approach grade (%) <input name="maxGradePercent" type="number" min="1" max="50" required defaultValue={current?.maxGradePercent ?? 25}/></label>
        <label>Maximum relief across pad (cm) <input name="padReliefCm" type="number" min="1" max="300" required defaultValue={current?.padReliefCm ?? 180}/></label>
        <label>Pin site at X,Z (cm, optional) <input name="pin" pattern="-?[0-9]+, *-?[0-9]+" defaultValue={current?.pin?.join(",")}/></label>
      </> : <label>Bench beside approach <select name="benchSide" defaultValue={current?.benchSide ?? "seeded"}>
        <option value="seeded">From seed</option><option value="left">Left</option><option value="right">Right</option>
      </select></label>}
      <label>Seed (blank to inherit) <input name="seed" type="number" min="0" max="4294967295" defaultValue={current?.seed}/></label>
      <button className="primary" type="submit">Bake {stage} candidate</button>{" "}
      {current && <button className="quiet" type="submit" value="reroll">Reroll this layer</button>}
    </fieldset>
  </form>;
}

function Evidence({ revision, stage }: { revision: Revision; stage: Stage }) {
  const { add, alternatives } = revision.diff;
  const path = revisionPath(revision.hash);
  return <>
    <p>{stage === "site" ? "Accepted terrain" : "Locked site plan"} and proposed {stage}. Brown marks the road, red protected ground, blue the approach, yellow the reserved pad and violet the placed collision meshes.</p>
    <div className="site-pair">{["before", "after"].map((name) =>
      <figure key={name}><a href={`${path}/${name}.png`}><img src={`${path}/${name}.png`} alt={`${stage} ${name} generation, plan view`}/></a>
        <figcaption>{name === "before" ? "Accepted parent" : "Candidate"}</figcaption></figure>)}</div>
    {"site" in add ? <>
      <p>Site at {add.site.join(", ")} cm, {add.distanceCm / 100} m from {add.road}. The approach rises and falls {add.totalRiseAndFallCm} cm in total, with a steepest step of {add.steepestRiseCmPerStep} cm per {add.stepCm / 100} m. Ground across the pad varies by {add.padReliefCm} cm.</p>
      {alternatives && <details><summary>{alternatives.suitable} suitable approaches · rejected alternatives</summary>
        <ul>{alternatives.rejected.map(r => <li key={r.reason}>{r.reason} — {r.count} excluded, including {r.exampleCm.join(", ")} cm</li>)}</ul>
      </details>}
    </> : <ul>{add.placements.map(p => <li key={p.asset}>{p.asset} · {p.collision.length} collision parts</li>)}</ul>}
    <a href={`${path}/candidate.json`}>Inspect exact candidate, parent hashes and geometry</a>
  </>;
}

export function SiteReview() {
  const [review, setReview] = useState<Review | null>(null);
  const [stage, setStage] = useState<Stage>("site");
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState("");
  async function request(body?: Record<string, unknown>, signal?: AbortSignal) {
    setBusy(true);
    setError("");
    try {
      const response = await fetch("/api/sites", body ? {method: "POST", headers: {"content-type": "application/json"},
        body: JSON.stringify({...body, stage, version: review?.version}), signal} : {signal});
      if (!response.ok) throw new Error(await response.text());
      setReview(await response.json());
    } catch (problem) {
      if (!signal?.aborted) setError(problem instanceof Error ? problem.message : String(problem));
    } finally { if (!signal?.aborted) setBusy(false); }
  }
  useEffect(() => {
    const controller = new AbortController();
    void request(undefined, controller.signal);
    return () => controller.abort();
  }, []);
  const layer = review?.[stage];
  const shown = layer?.draft ?? layer?.accepted;
  const parentReady = stage === "site" || Boolean(review?.site.accepted && !review.site.accepted.stale);
  const replacement = layer?.accepted && layer.draft?.hash !== layer.accepted.hash;
  return <main className="site-review">
    <header><a href="?">Back to map and paint</a><h1>Delving Heights site review</h1></header>
    <p>Plan one roadside stop on the adopted Delving Heights ground. A locked site plan supplies the footprint and approach for a separate placement candidate.</p>
    <nav aria-label="Review stage">{(["site", "layout"] as const).map(s =>
      <button key={s} disabled={busy} aria-pressed={s === stage} onClick={() => setStage(s)}>{s === "site" ? "Site and route" : "Local layout"}</button>)}
      <button disabled={busy} className="quiet" onClick={() => void request()}>Refresh inputs</button></nav>
    {busy && <p role="status">Reading candidate and accepted geography…</p>}
    {(error || review?.problem) && <p className="problem" role="alert">{error || review?.problem}</p>}
    {review?.terrain && <p className="small">Adopted terrain <code>{review.terrain.terrain}</code></p>}
    <div className="site-workbench">
      <section>
        {!parentReady && <p>Approve a current site plan to generate its layout.</p>}
        <CandidateForm key={stage + (shown?.hash ?? "")} stage={stage} current={shown?.profile} busy={busy || !review || !parentReady}
          bake={profile => void request({action: "bake", profile})}/>
        {layer?.accepted && <p>Locked {stage} <a href={`${revisionPath(layer.accepted.hash)}/candidate.json`}>{layer.accepted.hash.slice(0, 12)}</a></p>}
        {layer?.accepted?.stale && <p className="problem">Locked revision retained for review. {layer.accepted.stale}</p>}
        {review?.layout.accepted?.stale && stage === "site" && <p className="problem">Locked layout needs review. {review.layout.accepted.stale}</p>}
      </section>
      <section aria-label="Candidate comparison">
        {shown && <><h2>{layer?.draft ? "Pending" : "Locked"} {stage} <code>{shown.hash.slice(0, 12)}</code></h2>
          {layer?.draft?.stale && <p className="problem">{layer.draft.stale}</p>}
          <Evidence revision={shown} stage={stage}/>
          {layer?.draft && <div className="site-decisions">
            {replacement && stage === "site" && (review?.layout.accepted || review?.layout.draft) &&
              <p>Replacing this site makes its existing layout stale. The layout stays available for review.</p>}
            <button disabled={busy || !!shown.stale} className="primary" onClick={() => void request({
              action: "approve", hash: shown.hash, replace: layer.accepted?.hash,
            })}>{replacement ? "Replace locked revision" : "Approve and lock"}</button>{" "}
            <button className="quiet" disabled={busy} onClick={() => void request({action: "reject", hash: shown.hash})}>Reject candidate</button>
          </div>}
        </>}
      </section>
    </div>
    {!!review?.history.length && <details><summary>Review history</summary><ol>{review.history.map(h =>
      <li key={h.version}>{h.stage} · {h.action} · <a href={`${revisionPath(h.hash)}/candidate.json`}>{h.hash.slice(0, 12)}</a></li>)}</ol></details>}
  </main>;
}
