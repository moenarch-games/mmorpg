import { lazy, Suspense, useCallback, useEffect, useRef, useState, type FormEvent } from "react";

import {
  api, ApiError, type Anchor, type ArtifactRef, type AuditEvent, type Comment, type Project, type Revision, type Task, type Verdict,
} from "./api";
import { shortActor, STATE_LABEL } from "./App";
import { Panel } from "./panel";
import { formatRoute, githubUrl, linkTo, type Route } from "./route";
import { ViewerBoundary } from "./viewer/Fallback";
import { LAYERS as VIEWER_LAYERS, requestFrom, type ViewRequest } from "./viewer/review";

// three.js loads only when a task is opened.
const Viewer = lazy(() => import("./viewer/Viewer"));
const TerrainReview = lazy(() => import("./terrain/TerrainReview"));

const VERDICT_LABEL: Record<Verdict, string> = { approve: "Approved", request_changes: "Changes requested", reject: "Rejected" };
const ACTION_LABEL: Record<string, string> = {
  submitted: "Submitted",
  revised: "New revision",
  claimed: "Claimed for review",
  approved: "Approved",
  changes_requested: "Requested changes",
  rejected: "Rejected",
  commented: "Commented",
  integrated: "Integrated",
  approval_invalidated: "Approval invalidated by a new revision",
  verification_failed: "Byte verification failed",
};
// Overlay layers a comment can point at: the 3D viewer's (#1435).
const LAYERS = VIEWER_LAYERS.map((layer) => layer.id);

const short = (sha: string | null | undefined) => (sha ? sha.slice(0, 12) : "—");
const when = (at: number) => new Date(at * 1000).toLocaleString();
const size = (bytes: number) => bytes < 1024 ? `${bytes} B` : bytes < 1 << 20 ? `${(bytes / 1024).toFixed(1)} KiB` : `${(bytes / (1 << 20)).toFixed(1)} MiB`;

type Refusal = { kind: string; message: string };

/** A field further down, centred and focused; a closed section holding it opens first. */
function jumpTo(id: string) {
  const field = document.getElementById(id);
  if (!field) { return; }
  const closed = field.closest<HTMLElement>("[hidden]");
  if (closed) { document.querySelector<HTMLButtonElement>(`[aria-controls="${closed.id}"]`)?.click(); }
  requestAnimationFrame(() => { field.scrollIntoView({ block: "center" }); field.focus({ preventScroll: true }); });
}

export function TaskView({ token, project, route, onChanged, onUnauthorized }: {
  token: string;
  project: Project;
  route: Route;
  onChanged: () => void;
  onUnauthorized: (reason: string) => void;
}) {
  const [task, setTask] = useState<Task | null>(null);
  const [events, setEvents] = useState<AuditEvent[]>([]);
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const outcome = useRef<HTMLDivElement>(null);
  const viewerBox = useRef<HTMLDivElement>(null);
  // The viewer hands the comment form an anchor; a comment's anchor asks the viewer for its view.
  const [draft, setDraft] = useState<{ anchor: Anchor; nonce: number } | null>(null);
  const [viewRequest, setViewRequest] = useState<{ anchor: ViewRequest; nonce: number } | null>(null);
  const [terrainRequest, setTerrainRequest] = useState<{ anchor: Anchor; nonce: number } | null>(null);

  // Another revision is another review: earlier outcomes do not carry over.
  useEffect(() => { setRefusal(null); setNotice(null); }, [route.revision]);
  // An outcome is shown where the reviewer looks, and a refusal takes focus so it is read out.
  useEffect(() => {
    if (refusal || notice) {
      outcome.current?.scrollIntoView({ block: "nearest" });
      if (refusal) { outcome.current?.focus(); }
    }
  }, [refusal, notice]);
  const taskId = route.task!;

  const load = useCallback(async () => {
    try {
      const [loaded, audit] = await Promise.all([api.task(token, project.id, taskId), api.audit(token, project.id)]);
      setTask(loaded);
      setEvents(audit.filter((event) => event.task === taskId));
    } catch (error) {
      if (error instanceof ApiError && error.status === 401) { onUnauthorized(`Signed out: ${error.message}.`); return; }
      setRefusal({ kind: error instanceof ApiError ? error.kind : "error", message: (error as Error).message });
    }
  }, [token, project.id, taskId, onUnauthorized]);

  useEffect(() => {
    void load();
    // Refreshing shows a newer revision as a banner; the revision under review never changes by itself.
    const timer = setInterval(() => void load(), 10_000);
    return () => clearInterval(timer);
  }, [load]);
  useEffect(() => { if (task) { heading.current?.focus(); } }, [task?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  // A link without a revision pins the latest one as freshly loaded, so later decisions name
  // exactly what was looked at.
  const latest = task ? task.revisions[task.revisions.length - 1] : null;
  useEffect(() => {
    if (route.revision !== null) { return; }
    let alive = true;
    api.task(token, project.id, taskId).then((fresh) => {
      if (!alive) { return; }
      setTask(fresh);
      location.replace(formatRoute({ project: project.id, task: taskId, revision: fresh.revisions[fresh.revisions.length - 1].number }));
    }, () => { /* the regular load reports refusals */ });
    return () => { alive = false; };
  }, [route.revision, token, project.id, taskId]);

  const act = useCallback(async (what: string, work: () => Promise<unknown>) => {
    setBusy(true);
    setRefusal(null);
    setNotice(null);
    try {
      await work();
      setNotice(what);
    } catch (error) {
      if (error instanceof ApiError && error.status === 401) { onUnauthorized(`Signed out: ${error.message}.`); return; }
      setRefusal({ kind: error instanceof ApiError ? error.kind : "error", message: (error as Error).message });
    } finally {
      setBusy(false);
      await load();
      onChanged();
    }
  }, [load, onChanged, onUnauthorized]);

  if (!task || !latest || route.revision === null) {
    return <section className="task" aria-busy="true">{refusal ? <p className="problem" role="alert">{refusal.message}</p> : <p>Loading task…</p>}</section>;
  }

  const viewed = task.revisions.find((revision) => revision.number === (route.revision ?? latest.number));
  if (!viewed) {
    return <section className="task"><p className="problem" role="alert">Task #{task.id} has no revision {route.revision}.</p></section>;
  }
  const isLatest = viewed.number === latest.number;
  const previous = viewed.based_on ? task.revisions.find((revision) => revision.number === viewed.based_on) ?? null : null;
  const decision = [...task.decisions].reverse().find((candidate) => candidate.revision === viewed.number) ?? null;
  const failing = viewed.manifest.technical.filter((check) => check.status === "fail");
  const reviewer = project.role === "reviewer";
  const open = isLatest && (task.state === "pending" || task.state === "in_review");
  const mine = task.state === "in_review" && task.reviewer === project.actor;
  const otherHasIt = task.state === "in_review" && task.reviewer !== null && task.reviewer !== project.actor;
  const integrated = task.integrations.length > 0 ? task.integrations[task.integrations.length - 1] : null;
  const githubLink = task.github_ref ? githubUrl(task.github_ref) : null;

  return (
    <article className="task" aria-labelledby="task-heading">
      <header className="task-head">
        <h2 id="task-heading" ref={heading} tabIndex={-1}>{task.asset}</h2>
        <span className={`state ${isLatest ? task.state : "superseded"}`}>{isLatest ? STATE_LABEL[task.state] : "Superseded"}</span>
        <span className="small">Task #{task.id} · reviewing revision {viewed.number} of {task.revisions.length}{task.reviewer ? ` · ${task.reviewer === project.actor ? "assigned to me" : `assigned to ${shortActor(task.reviewer)}`}` : " · unassigned"}</span>
        <CopyLink label="Copy link to this revision" route={{ project: project.id, task: task.id, revision: viewed.number }} />
        {githubLink && <a className="small" href={githubLink} target="_blank" rel="noreferrer" title="Decisions and reviewer comments are posted there">{task.github_ref}</a>}
      </header>

      <nav className="revisions" aria-label="Revisions">
        {task.revisions.map((revision) => (
          <a
            key={revision.number}
            href={formatRoute({ project: project.id, task: task.id, revision: revision.number })}
            aria-current={revision.number === viewed.number ? "page" : undefined}
          >
            r{revision.number}{revision.number === latest.number ? " (latest)" : ""}
          </a>
        ))}
      </nav>

      {!isLatest && (
        <p className="banner stale" role="status">
          Revision {viewed.number} is superseded by revision {latest.number}. Only the latest revision can be decided.{" "}
          <a href={formatRoute({ project: project.id, task: task.id, revision: latest.number })}>Review revision {latest.number}</a>
        </p>
      )}
      <div ref={outcome} tabIndex={-1} className="outcome">
        {refusal && <RefusalBanner refusal={refusal} latest={latest.number} viewed={viewed.number} hrefLatest={formatRoute({ project: project.id, task: task.id, revision: latest.number })} />}
        {notice && !refusal && <p className="banner ok" role="status">{notice}</p>}
      </div>

      <Panel id="task.compare" title="Baseline and current" aside={previous ? `against revision ${previous.number}` : "first revision"} defaultOpen="wide">
        <dl className="facts">
          {viewed.manifest.established
            ? <div><dt>Established</dt><dd>the content the game ships as <code>{viewed.manifest.baseline}</code>, reviewed as it is: approving keeps it, requesting changes asks its producer for a new version</dd></div>
            : <div><dt>Accepted baseline</dt><dd>{viewed.manifest.baseline ? <code>{viewed.manifest.baseline}</code> : "none (new asset)"}</dd></div>}
          <div><dt>Compared with</dt><dd>{previous ? `revision ${previous.number}` : "nothing earlier: first revision"}</dd></div>
          <div><dt>Game revision</dt><dd><code>{viewed.manifest.game_revision}</code>{previous && previous.manifest.game_revision !== viewed.manifest.game_revision && <> (was <code>{previous.manifest.game_revision}</code>)</>}</dd></div>
          <div><dt>Review identity</dt><dd><code title={viewed.identity}>{short(viewed.identity)}</code></dd></div>
          <div><dt>Submitted</dt><dd>{when(viewed.submitted_at)} by <code>{viewed.submitted_by}</code></dd></div>
        </dl>
        <div className="table-scroll"><Comparison token={token} project={project.id} current={viewed} previous={previous} /></div>
      </Panel>

      <div ref={viewerBox}>
        <ViewerBoundary key={viewed.identity} token={token} project={project.id} revision={viewed}>
          <Suspense fallback={<section className="review3d"><h3 id="viewer-heading">3D review</h3><p>Loading the viewer…</p></section>}>
            {viewed.manifest.review_config.terrain ? <TerrainReview token={token} project={project.id} revision={viewed} task={task}
              onAnchor={(anchor) => { setDraft({ anchor, nonce: Date.now() }); jumpTo("comment-body"); }} request={terrainRequest} /> : <Viewer
              token={token}
              project={project.id}
              revision={viewed}
              previous={previous}
              onAnchor={(anchor) => {
                setDraft({ anchor, nonce: Date.now() });
                jumpTo("comment-body");
              }}
              request={viewRequest}
            />}
          </Suspense>
        </ViewerBoundary>
        {Object.keys(viewed.manifest.review_config).length > 0 && (
          <details><summary>Review configuration</summary><pre>{JSON.stringify(viewed.manifest.review_config, null, 2)}</pre></details>
        )}
      </div>

      <Panel id="task.checks" title="Technical checks" aside={<>(the producer's tooling; not a human decision){viewed.manifest.technical.length > 0 && <> · {failing.length ? `${failing.length} of ${viewed.manifest.technical.length} failing` : `all ${viewed.manifest.technical.length} pass`}</>}</>}>
        {viewed.manifest.technical.length === 0
          ? <p className="small">The producer reported no technical checks.</p>
          : (
            <>
              <p className={failing.length ? "problem" : "small"}>
                {failing.length ? `${failing.length} of ${viewed.manifest.technical.length} failing: this revision cannot be approved.` : `All ${viewed.manifest.technical.length} pass.`}
              </p>
              <ul className="checks-list">
                {viewed.manifest.technical.map((check) => (
                  <li key={check.name} className={check.status}>
                    <span className="mark" aria-hidden="true">{check.status === "pass" ? "✓" : "✗"}</span>
                    <span className="sr-only">{check.status === "pass" ? "passed" : "failed"}:</span>
                    <strong>{check.name}</strong>{check.detail && <span className="small"> — {check.detail}</span>}
                  </li>
                ))}
              </ul>
            </>
          )}
      </Panel>

      <section aria-labelledby="decision-heading">
        <h3 id="decision-heading">Human decision</h3>
        {decision && (
          <p className={`verdict ${decision.verdict}`}>
            <strong>{VERDICT_LABEL[decision.verdict]}</strong> by <code>{shortActor(decision.reviewer)}</code> on {when(decision.at)}
            {decision.note && <>: “{decision.note}”</>}
          </p>
        )}
        {integrated && isLatest && <p className="small">Integrated revision {integrated.revision} at <code>{integrated.reference}</code>.</p>}
        {isLatest && !open && !decision && <p className="small">{STATE_LABEL[task.state]}.</p>}
        {!isLatest && !decision && <p className="small">No decision was made on this revision before it was superseded.</p>}
        {open && !reviewer && <p className="small">Awaiting a reviewer. Producers cannot decide.</p>}
        {open && reviewer && (
          <DecisionForm
            busy={busy}
            claimable={task.state === "pending"}
            mine={mine}
            otherHasIt={otherHasIt ? shortActor(task.reviewer!) : null}
            failing={failing.length}
            revision={viewed.number}
            onClaim={() => act(`Revision ${viewed.number} is in your review.`, () => api.claim(token, project.id, task.id, viewed.number))}
            onDecide={(verdict, note) => act(`${VERDICT_LABEL[verdict]}: revision ${viewed.number}.`, () => api.decide(token, project.id, task.id, viewed.number, verdict, note))}
          />
        )}
      </section>

      <Comments
        token={token}
        project={project}
        task={task}
        viewed={viewed}
        highlighted={route.comment}
        busy={busy}
        draft={draft}
        onShow={(anchor) => {
          setTerrainRequest({ anchor, nonce: Date.now() });
          setViewRequest({ anchor: requestFrom(anchor), nonce: Date.now() });
          viewerBox.current?.scrollIntoView({ block: "start" });
        }}
        onComment={(body, anchor) => act("Comment added.", () => api.comment(token, project.id, task.id, viewed.number, body, anchor))}
      />

      <Panel id="task.history" title="History" aside={`${events.length} event${events.length === 1 ? "" : "s"}`} defaultOpen="wide">
        <ol className="history">
          {events.map((event) => (
            <li key={event.seq}>
              <time dateTime={new Date(event.at * 1000).toISOString()}>{when(event.at)}</time>{" "}
              <strong>{ACTION_LABEL[event.action] ?? event.action}</strong>
              {event.revision !== undefined && <> · r{event.revision}</>}
              {" · "}<code title={event.actor}>{shortActor(event.actor)}</code>
              {event.detail && event.action !== "submitted" && event.action !== "revised" && <span className="small"> — {event.detail}</span>}
            </li>
          ))}
        </ol>
      </Panel>
    </article>
  );
}

function RefusalBanner({ refusal, latest, viewed, hrefLatest }: { refusal: Refusal; latest: number; viewed: number; hrefLatest: string }) {
  const title = refusal.kind === "stale"
    ? "Not recorded: this revision is no longer the latest."
    : refusal.kind === "conflict"
      ? "Not recorded: the task changed."
      : "Not recorded.";
  return (
    <div className="banner problem" role="alert">
      <strong>{title}</strong> {refusal.message}.
      {refusal.kind === "stale" && latest !== viewed && <> <a href={hrefLatest}>Review revision {latest}</a> before deciding.</>}
    </div>
  );
}

function DecisionForm({ busy, claimable, mine, otherHasIt, failing, revision, onClaim, onDecide }: {
  busy: boolean;
  claimable: boolean;
  mine: boolean;
  otherHasIt: string | null;
  failing: number;
  revision: number;
  onClaim: () => void;
  onDecide: (verdict: Verdict, note: string) => void;
}) {
  const [note, setNote] = useState("");
  return (
    <form className="decide" onSubmit={(event) => event.preventDefault()}>
      {otherHasIt && <p className="small">{otherHasIt} has claimed this revision; your decision would be refused.</p>}
      {claimable && (
        <p>
          <button type="button" className="primary" disabled={busy} onClick={onClaim}>Claim revision {revision}</button>{" "}
          <span className="small">so others see you are reviewing it (optional).</span>
        </p>
      )}
      {mine && <p className="small">You are reviewing this revision.</p>}
      <label>
        <span>Decision note</span>
        <textarea id="decision-note" rows={2} value={note} onChange={(event) => setNote(event.target.value)} placeholder="What the producer should know" />
      </label>
      {/* On a phone this row is a bar fixed to the bottom of the screen, reachable from anywhere in the task. */}
      <div className="verdicts" role="group" aria-label={`Decide revision ${revision}`}>
        <button type="button" className="primary approve" disabled={busy || failing > 0} onClick={() => onDecide("approve", note)}
          aria-label={`Approve revision ${revision}`} aria-describedby={failing > 0 ? "approve-blocked" : undefined}>
          Approve<span className="wide-only"> revision {revision}</span>
        </button>
        <button type="button" className="primary changes" disabled={busy} onClick={() => onDecide("request_changes", note)} aria-label="Request changes">
          <span className="wide-only">Request changes</span><span className="small-only">Changes</span>
        </button>
        <button type="button" className="primary reject" disabled={busy} onClick={() => onDecide("reject", note)}>Reject</button>
        <button type="button" className="small-only jump" onClick={() => jumpTo("decision-note")}>Note</button>
        <button type="button" className="small-only jump" onClick={() => jumpTo("comment-body")}>Comment</button>
      </div>
      {failing > 0 && <p id="approve-blocked" className="small">Approval is blocked while a technical check fails.</p>}
    </form>
  );
}

function Comparison({ token, project, current, previous }: { token: string; project: string; current: Revision; previous: Revision | null }) {
  type Row = { group: string; name: string; now: ArtifactRef | null; before: ArtifactRef | null };
  const rows: Row[] = [];
  const add = (group: string, now: ArtifactRef | null | undefined, before: ArtifactRef | null | undefined, name?: string) => {
    if (now || before) { rows.push({ group, name: name ?? (now ?? before)!.name, now: now ?? null, before: before ?? null }); }
  };
  const names = [...new Set([...current.manifest.artifacts, ...(previous?.manifest.artifacts ?? [])].map((artifact) => artifact.name))].sort();
  for (const name of names) {
    add("Artifact", current.manifest.artifacts.find((a) => a.name === name), previous?.manifest.artifacts.find((a) => a.name === name), name);
  }
  add("Candidate manifest", current.manifest.candidate, previous?.manifest.candidate);
  add("Geometry export", current.manifest.geometry_export, previous?.manifest.geometry_export);
  add("Producer receipt", current.manifest.producer_receipt, previous?.manifest.producer_receipt);

  return (
    <table className="compare">
      <caption className="sr-only">Artifacts of revision {current.number}{previous ? ` against revision ${previous.number}` : ""}</caption>
      <thead>
        <tr><th scope="col">Kind</th><th scope="col">Name</th><th scope="col">Type and size</th><th scope="col">SHA-256 now</th>{previous && <th scope="col">r{previous.number}</th>}<th scope="col"><span className="sr-only">Download</span></th></tr>
      </thead>
      <tbody>
        {rows.map((row) => {
          const change = !previous ? "" : !row.before ? "added" : !row.now ? "removed" : row.before.sha256 === row.now.sha256 ? "same" : "changed";
          return (
            <tr key={`${row.group}/${row.name}`} className={change}>
              <td>{row.group}</td>
              <td><code>{row.name}</code></td>
              <td>{row.now ? `${row.now.media_type ?? "—"} · ${size(row.now.bytes)}` : "—"}</td>
              <td><code title={row.now?.sha256}>{short(row.now?.sha256)}</code></td>
              {previous && <td>{change === "same" ? "unchanged" : change === "added" ? "added" : change === "removed" ? "removed" : <>changed (<code title={row.before!.sha256}>{short(row.before!.sha256)}</code>)</>}</td>}
              <td>{row.now && <Download token={token} project={project} artifact={row.now} />}</td>
            </tr>
          );
        })}
        {current.manifest.recipe_sha256 && (
          <tr><td>Recipe</td><td colSpan={2}></td><td><code title={current.manifest.recipe_sha256}>{short(current.manifest.recipe_sha256)}</code></td>{previous && <td>{previous.manifest.recipe_sha256 === current.manifest.recipe_sha256 ? "unchanged" : "changed"}</td>}<td></td></tr>
        )}
      </tbody>
    </table>
  );
}

function Download({ token, project, artifact }: { token: string; project: string; artifact: ArtifactRef }) {
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <>
      <button
        type="button"
        className="quiet"
        aria-label={`Download ${artifact.name}`}
        onClick={async () => {
          try {
            const blob = await api.blob(token, project, artifact.sha256);
            const url = URL.createObjectURL(blob);
            const link = document.createElement("a");
            link.href = url;
            link.download = artifact.name.split("/").pop() ?? artifact.name;
            link.click();
            setTimeout(() => URL.revokeObjectURL(url), 1000);
            setProblem(null);
          } catch (error) {
            setProblem((error as Error).message);
          }
        }}
      >
        Download
      </button>
      {problem && <span className="problem" role="alert"> {problem}</span>}
    </>
  );
}

function anchorText(anchor: Anchor): string[] {
  const parts: string[] = [];
  if (anchor.component) { parts.push(`component ${anchor.component}`); }
  if (anchor.lod !== undefined) { parts.push(`LOD ${anchor.lod}`); }
  if (anchor.clip) { parts.push(`clip ${anchor.clip}${anchor.time_ms !== undefined ? ` @ ${anchor.time_ms} ms` : ""}`); } else if (anchor.time_ms !== undefined) { parts.push(`${anchor.time_ms} ms`); }
  if (anchor.camera) { parts.push(`camera ${anchor.camera}`); }
  if (anchor.layer) { parts.push(`layer ${anchor.layer}`); }
  return parts;
}

function Comments({ project, task, viewed, highlighted, busy, onComment, draft, onShow }: {
  token: string;
  project: Project;
  task: Task;
  viewed: Revision;
  highlighted: number | null;
  busy: boolean;
  onComment: (body: string, anchor: Anchor) => void;
  draft: { anchor: Anchor; nonce: number } | null;
  onShow: (anchor: Anchor) => void;
}) {
  const [all, setAll] = useState(false);
  const [body, setBody] = useState("");
  const [anchor, setAnchor] = useState({ component: "", lod: "", clip: "", time_ms: "", camera: "", layer: "" });
  // "Comment on this view" in the 3D review fills the anchor; the reviewer can still edit it.
  useEffect(() => {
    if (!draft) { return; }
    const a = draft.anchor;
    setAnchor({
      component: a.component ?? "",
      lod: a.lod !== undefined ? String(a.lod) : "",
      clip: a.clip ?? "",
      time_ms: a.time_ms !== undefined ? String(a.time_ms) : "",
      camera: a.camera ?? "",
      layer: a.layer ?? "",
    });
  }, [draft]);
  const comments = task.comments.filter((comment) => all || comment.revision === viewed.number);
  const cameras = Array.isArray(viewed.manifest.review_config.cameras) ? (viewed.manifest.review_config.cameras as unknown[]).map(String) : [];

  useEffect(() => {
    if (highlighted !== null) { document.getElementById(`comment-${highlighted}`)?.scrollIntoView({ block: "center" }); }
  }, [highlighted, task.comments.length]);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!body.trim()) { return; }
    const chosen: Anchor = {};
    if (anchor.component.trim()) { chosen.component = anchor.component.trim(); }
    if (anchor.lod !== "") { chosen.lod = Number(anchor.lod); }
    if (anchor.clip.trim()) { chosen.clip = anchor.clip.trim(); }
    if (anchor.time_ms !== "") { chosen.time_ms = Number(anchor.time_ms); }
    if (anchor.camera.trim()) { chosen.camera = anchor.camera.trim(); }
    if (anchor.layer.trim()) { chosen.layer = anchor.layer.trim(); }
    onComment(body.trim(), chosen);
    setBody("");
  };
  const field = (key: keyof typeof anchor) => ({
    value: anchor[key],
    onChange: (event: { target: { value: string } }) => setAnchor((current) => ({ ...current, [key]: event.target.value })),
  });

  return (
    <Panel id="task.comments" title={`Comments on revision ${viewed.number}`} aside={`${comments.length} shown`} force={highlighted !== null || draft !== null}>
      <label className="inline">
        <input type="checkbox" checked={all} onChange={(event) => setAll(event.target.checked)} /> Show comments on every revision
      </label>
      {comments.length === 0 && <p className="small">No comments yet.</p>}
      <ul className="comments">
        {comments.map((comment: Comment) => (
          <li key={comment.id} id={`comment-${comment.id}`} className={highlighted === comment.id ? "highlighted" : undefined} tabIndex={highlighted === comment.id ? -1 : undefined}>
            <p className="small">
              <code title={comment.author}>{shortActor(comment.author)}</code> ({comment.role}) on r{comment.revision}, {when(comment.at)}
              {" · "}<CopyLink label="Link" route={{ project: project.id, task: task.id, revision: comment.revision, comment: comment.id }} />
            </p>
            {anchorText(comment.anchor).length > 0 && (
              <p className="anchors">
                {anchorText(comment.anchor).map((part) => <span key={part} className="chip">{part}</span>)}
                {comment.revision === viewed.number && (
                  <button type="button" className="quiet" onClick={() => onShow(comment.anchor)}>{viewed.manifest.review_config.terrain ? "Show terrain view" : "Show in 3D"}</button>
                )}
              </p>
            )}
            <p className="body">{comment.body}</p>
          </li>
        ))}
      </ul>
      <form className="comment-form" onSubmit={submit}>
        <label>
          <span>Comment on revision {viewed.number}</span>
          <textarea id="comment-body" rows={3} value={body} onChange={(event) => setBody(event.target.value)} required />
        </label>
        <fieldset>
          <legend>Anchor (optional)</legend>
          <label><span>Component</span><input {...field("component")} placeholder="left forearm" /></label>
          <label><span>LOD</span><input type="number" min={0} {...field("lod")} /></label>
          <label><span>Clip</span><input {...field("clip")} placeholder="attack-slash" /></label>
          <label><span>Time (ms)</span><input type="number" min={0} {...field("time_ms")} /></label>
          <label><span>Camera</span><input list="cameras" {...field("camera")} /></label>
          <label><span>Overlay layer</span><input list="layers" {...field("layer")} /></label>
          <datalist id="cameras">{cameras.map((camera) => <option key={camera} value={camera} />)}</datalist>
          <datalist id="layers">{LAYERS.map((layer) => <option key={layer} value={layer} />)}</datalist>
        </fieldset>
        <button className="primary" type="submit" disabled={busy || !body.trim()}>Add comment</button>
      </form>
    </Panel>
  );
}

function CopyLink({ label, route }: { label: string; route: Partial<Route> }) {
  const [copied, setCopied] = useState(false);
  const href = formatRoute(route);
  return (
    <a
      className="copy"
      href={href}
      onClick={async (event) => {
        event.preventDefault();
        try { await navigator.clipboard.writeText(linkTo(route)); setCopied(true); setTimeout(() => setCopied(false), 1500); } catch { location.hash = href; }
      }}
    >
      {copied ? "Copied" : label}
    </a>
  );
}
