import { useCallback, useEffect, useMemo, useState } from "react";

import { api, ApiError, describe, storedToken, storeToken, type Project, type Summary, type TaskState } from "./api";
import { usePanel } from "./panel";
import { KIND_FILTERS, matchesKind, type KindFilter } from "./queue";
import { formatRoute, parseRoute, type Route } from "./route";
import { TaskView } from "./TaskView";

export const STATE_LABEL: Record<TaskState, string> = {
  pending: "Pending",
  in_review: "In review",
  changes_requested: "Changes requested",
  rejected: "Rejected",
  approved: "Approved",
};

type StateFilter = "open" | TaskState | "all";
type Assignment = "all" | "mine" | "unassigned";

const STATE_FILTERS: { value: StateFilter; label: string }[] = [
  { value: "open", label: "Awaiting a decision" },
  { value: "pending", label: "Pending" },
  { value: "in_review", label: "In review" },
  { value: "changes_requested", label: "Changes requested" },
  { value: "rejected", label: "Rejected" },
  { value: "approved", label: "Approved" },
  { value: "all", label: "Every task" },
];

/** A development sign-in link carries the token in the fragment (`#token=…`); keep it in this tab only. */
function takeFragmentToken(): string | null {
  const match = location.hash.match(/^#token=([^&]+)$/);
  if (!match) { return null; }
  const token = decodeURIComponent(match[1]);
  history.replaceState(null, "", `${location.pathname}#/`);
  storeToken(token);
  return token;
}

export function App() {
  // A pasted or linked token, else "" (the browser's Moenarch session, if any); null: signed out.
  const [token, setToken] = useState<string | null>(() => takeFragmentToken() ?? storedToken() ?? "");
  const [projects, setProjects] = useState<Project[] | null>(null);
  const [principal, setPrincipal] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [route, setRoute] = useState<Route>(() => parseRoute(location.hash));
  // The Moenarch account page, when the studio accepts Moenarch sessions.
  const [accounts, setAccounts] = useState<string | null>(null);
  const [identityOpen, setIdentityOpen] = useState(false);

  useEffect(() => {
    let alive = true;
    void describe().then((service) => { if (alive) { setAccounts(service.sign_in?.moenarch ?? null); } });
    return () => { alive = false; };
  }, []);

  useEffect(() => {
    const onHash = () => {
      // A sign-in link opened in a tab that already shows the studio.
      const fresh = takeFragmentToken();
      if (fresh) { setProjects(null); setProblem(null); setToken(fresh); }
      setRoute(parseRoute(location.hash));
    };
    addEventListener("hashchange", onHash);
    return () => removeEventListener("hashchange", onHash);
  }, []);

  const signOut = useCallback((reason: string | null) => {
    storeToken(null);
    setToken(null);
    setProjects(null);
    setProblem(reason);
  }, []);

  useEffect(() => {
    if (token === null) { return; }
    let alive = true;
    api.projects(token).then(
      (answer) => { if (alive) { setProjects(answer.projects); setPrincipal(answer.principal ?? null); } },
      (error) => {
        if (!alive) { return; }
        if (error instanceof ApiError && error.status === 401) {
          // No session yet is simply the sign-in page; a refused token says why.
          signOut(token ? `Sign-in refused: ${error.message}.` : null);
        } else { setProblem(String(error.message ?? error)); }
      },
    );
    return () => { alive = false; };
  }, [token, signOut]);

  // The first project is the default; a link to a project the caller is not a member of says so.
  const project = projects?.find((candidate) => candidate.id === route.project) ?? null;
  useEffect(() => {
    if (projects && projects.length > 0 && !route.project) {
      location.replace(formatRoute({ project: projects[0].id }));
    }
  }, [projects, route.project]);

  if (token === null) {
    return (
      <SignIn
        problem={problem}
        accounts={accounts}
        onSession={() => { setProblem(null); setToken(""); }}
        onToken={(value) => { storeToken(value); setProblem(null); setToken(value); }}
      />
    );
  }

  return (
    <div className="studio">
      <header className="bar">
        <h1>Production Studio</h1>
        {projects && projects.length > 0 && (
          <label className="project">
            <span>Project</span>
            <select
              value={project?.id ?? ""}
              onChange={(event) => { location.hash = formatRoute({ project: event.target.value }); }}
            >
              {!project && <option value="">Choose a project</option>}
              {projects.map((candidate) => (
                <option key={candidate.id} value={candidate.id}>{candidate.title} ({candidate.id})</option>
              ))}
            </select>
          </label>
        )}
        {/* On a phone the identity is a short label; the full ID and the account link open below it. */}
        <span className={`who${project ? " collapsible" : ""}${identityOpen ? " open" : ""}`}>
          {project && (
            <button type="button" className="who-toggle" aria-expanded={identityOpen} aria-controls="who-details"
              title={project.actor} onClick={() => setIdentityOpen((open) => !open)}>
              {project.role === "reviewer" ? <span className="sr-only">Reviewing as </span> : "Producer "}<code>{actorLabel(project.actor)}</code>
            </button>
          )}
          <span id="who-details" className="who-details">
            {project && <span>{project.role === "reviewer" ? "Reviewing as" : "Producer (read only)"} <code>{project.actor}</code></span>}
            {token
              ? <button className="quiet" onClick={() => signOut(null)}>Sign out</button>
              : accounts && <a href={accounts}>Moenarch account</a>}
          </span>
        </span>
      </header>
      {problem && <p className="problem banner" role="alert">{problem}</p>}
      {projects && projects.length === 0 && (
        <p className="banner">
          {principal
            ? <>Signed in as <code>{principal}</code>, which no project lists as a reviewer yet. The studio's operator adds it to a project's reviewers.</>
            : "This credential is not a member of any project."}
        </p>
      )}
      {projects && route.project && !project && (
        <p className="banner problem" role="alert">No project <code>{route.project}</code> for this credential.</p>
      )}
      {project && <Workspace key={project.id} token={token} project={project} route={route} onUnauthorized={signOut} />}
    </div>
  );
}

function SignIn({ problem, accounts, onSession, onToken }: {
  problem: string | null;
  accounts: string | null;
  onSession: () => void;
  onToken: (token: string) => void;
}) {
  const [value, setValue] = useState("");
  const tokenFields = (
    <>
      <label>
        <span>Token</span>
        <input type="password" autoComplete="off" autoFocus={!accounts} value={value} onChange={(event) => setValue(event.target.value)} />
      </label>
      <button className={accounts ? undefined : "primary"} type="submit">Sign in with the token</button>
    </>
  );
  return (
    <main className="signin">
      <form onSubmit={(event) => { event.preventDefault(); if (value.trim()) { onToken(value.trim()); } }}>
        <h1>Production Studio</h1>
        {problem && <p className="problem" role="alert">{problem}</p>}
        {accounts
          ? (
            <>
              <p>Review generated content candidates. Sign in with your Moenarch account, then come back to this page.</p>
              <p className="signin-actions">
                <a className="primary" href={accounts}>Sign in with your Moenarch account</a>
                <button type="button" onClick={onSession}>I have signed in</button>
              </p>
              <details>
                <summary>Use a token instead</summary>
                {tokenFields}
              </details>
            </>
          )
          : (
            <>
              <p>Review generated content candidates. Sign in with an ID token from the studio's identity provider, or the development reviewer token that <code>serve --dev</code> prints.</p>
              {tokenFields}
            </>
          )}
      </form>
    </main>
  );
}

function Workspace({ token, project, route, onUnauthorized }: {
  token: string;
  project: Project;
  route: Route;
  onUnauthorized: (reason: string) => void;
}) {
  const [tasks, setTasks] = useState<Summary[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [stateFilter, setStateFilter] = useState<StateFilter>("open");
  const [assignment, setAssignment] = useState<Assignment>("all");
  const [assetFilter, setAssetFilter] = useState("");
  const [kindFilter, setKindFilter] = useState<KindFilter>("all");
  const [generation, setGeneration] = useState(0);
  const refresh = useCallback(() => setGeneration((value) => value + 1), []);
  // Phone only (studio.css): the queue shows when no task is open; opening a task folds it away.
  const [queueOpen, setQueueOpen] = useState(route.task === null);
  useEffect(() => { setQueueOpen(route.task === null); }, [route.task]);
  const [filtersOpen, toggleFilters] = usePanel("queue.filters", false);
  const activeFilters = Number(stateFilter !== "open") + Number(assignment !== "all") + Number(assetFilter !== "") + Number(kindFilter !== "all");

  useEffect(() => {
    let alive = true;
    const load = () => api.tasks(token, project.id).then(
      (list) => { if (alive) { setTasks(list); setProblem(null); } },
      (error) => {
        if (!alive) { return; }
        if (error instanceof ApiError && error.status === 401) { onUnauthorized(`Signed out: ${error.message}.`); } else { setProblem(error.message); }
      },
    );
    void load();
    const timer = setInterval(() => void load(), 10_000);
    return () => { alive = false; clearInterval(timer); };
  }, [token, project.id, generation, onUnauthorized]);

  const shown = useMemo(() => (tasks ?? [])
    .filter((task) => stateFilter === "all" || (stateFilter === "open" ? task.state === "pending" || task.state === "in_review" : task.state === stateFilter))
    .filter((task) => assignment === "all" || (assignment === "mine" ? task.reviewer === project.actor : task.reviewer === null))
    .filter((task) => !assetFilter || task.asset.toLowerCase().includes(assetFilter.toLowerCase()))
    .filter((task) => matchesKind(task, kindFilter))
    // The next task to review first: mine in review, then unclaimed pending, oldest change first.
    .sort((a, b) => rank(a, project.actor) - rank(b, project.actor) || a.updated_at - b.updated_at || a.id - b.id),
  [tasks, stateFilter, assignment, assetFilter, kindFilter, project.actor]);

  const next = shown.find((task) => task.state === "pending" || (task.state === "in_review" && task.reviewer === project.actor));
  const openNext = useCallback(() => {
    if (next) { location.hash = formatRoute({ project: project.id, task: next.id, revision: next.revision }); }
  }, [next, project.id]);

  // "n" opens the next task to review, unless the reviewer is typing.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement;
      if (event.key !== "n" || event.ctrlKey || event.metaKey || event.altKey || target.closest("input, textarea, select")) { return; }
      event.preventDefault();
      openNext();
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [openNext]);

  return (
    <main className="workspace">
      <nav className={`queue${queueOpen ? " open" : ""}`} aria-label={`${project.title} review queue`}>
        {/* Phone only: the queue folds away while a task is open, and the filters behind their own toggle. */}
        <div className="queue-head">
          <button type="button" className="queue-toggle" aria-expanded={queueOpen} aria-controls="queue-tasks" onClick={() => setQueueOpen((open) => !open)}>
            Queue <span className="small">{tasks ? `${shown.length} of ${tasks.length}` : "…"}</span>
          </button>
          <button type="button" className="filters-toggle" aria-expanded={filtersOpen} aria-controls="queue-filters" onClick={toggleFilters}>
            Filters{activeFilters > 0 && <span className="small"> · {activeFilters} on</span>}
          </button>
        </div>
        <div id="queue-filters" className={`filters${filtersOpen ? " open" : ""}`}>
          <label>
            <span>Status</span>
            <select value={stateFilter} onChange={(event) => setStateFilter(event.target.value as StateFilter)}>
              {STATE_FILTERS.map((filter) => <option key={filter.value} value={filter.value}>{filter.label}</option>)}
            </select>
          </label>
          <label>
            <span>Assigned</span>
            <select value={assignment} onChange={(event) => setAssignment(event.target.value as Assignment)}>
              <option value="all">Anyone or nobody</option>
              <option value="mine">To me</option>
              <option value="unassigned">Unassigned</option>
            </select>
          </label>
          <label>
            <span>Kind</span>
            <select value={kindFilter} onChange={(event) => setKindFilter(event.target.value as KindFilter)}>
              {KIND_FILTERS.map((filter) => <option key={filter.value} value={filter.value}>{filter.label}</option>)}
            </select>
          </label>
          <label className="wide">
            <span>Asset</span>
            <input type="search" placeholder="figure/ranger" value={assetFilter} onChange={(event) => setAssetFilter(event.target.value)} />
          </label>
        </div>
        <button className="primary next" disabled={!next} onClick={openNext} aria-keyshortcuts="n">
          Review next <kbd>n</kbd>
        </button>
        {problem && <p className="problem" role="alert">{problem}</p>}
        {tasks === null && !problem && <p className="small">Loading tasks…</p>}
        <p className="small queue-count" aria-live="polite">{tasks && `${shown.length} of ${tasks.length} tasks`}</p>
        <ul id="queue-tasks" className="tasks">
          {shown.map((task) => {
            const current = route.task === task.id;
            return (
              <li key={task.id}>
                <a
                  className={current ? "current" : undefined}
                  aria-current={current ? "page" : undefined}
                  href={formatRoute({ project: project.id, task: task.id, revision: task.revision })}
                >
                  <span className="asset">{task.asset}</span>
                  <span className={`state ${task.state}`}>{STATE_LABEL[task.state]}</span>
                  <span className="meta">
                    #{task.id} · r{task.revision}{task.established ? " · established" : ""} · {task.reviewer ? (task.reviewer === project.actor ? "assigned to me" : shortActor(task.reviewer)) : "unassigned"}
                  </span>
                  {task.failed_checks > 0
                    ? <span className="checks failing">{task.failed_checks} of {task.checks} checks failing</span>
                    : <span className="checks">{task.checks} checks pass</span>}
                </a>
              </li>
            );
          })}
        </ul>
      </nav>
      {route.task !== null
        ? <TaskView key={route.task} token={token} project={project} route={route} onChanged={refresh} onUnauthorized={onUnauthorized} />
        : (
          <section className="empty">
            <h2>{next ? "Ready when you are" : "Nothing waits for review"}</h2>
            <p>{next ? <>Press <kbd>n</kbd> or choose a task from the queue.</> : "New candidates appear in the queue when a producer submits them."}</p>
          </section>
        )}
    </main>
  );
}

function rank(task: Summary, me: string): number {
  if (task.state === "in_review" && task.reviewer === me) { return 0; }
  if (task.state === "pending") { return 1; }
  if (task.state === "in_review") { return 2; }
  return 3;
}

/** `reviewer:https://id.example#alice` → `alice`; the full ID stays in the tooltip of history rows. */
export function shortActor(actor: string): string {
  const hash = actor.lastIndexOf("#");
  return hash >= 0 ? actor.slice(hash + 1) : actor;
}

/** The header's short label: `shortActor`, an opaque ID such as a UUID cut to its first 8 characters. */
export function actorLabel(actor: string): string {
  const short = shortActor(actor);
  return short.length > 12 ? `${short.slice(0, 8)}…` : short;
}
