// The Production Studio API as the inbox uses it (docs/PRODUCTION_STUDIO.md). The credential
// stays in this tab's session storage and travels only as a bearer header to this origin.

export type Role = "reviewer" | "producer";
export type TaskState = "pending" | "in_review" | "changes_requested" | "rejected" | "approved";
export type Verdict = "approve" | "request_changes" | "reject";

export type Project = { id: string; title: string; role: Role; actor: string };
export type Summary = {
  id: number;
  asset: string;
  state: TaskState;
  revision: number;
  reviewer: string | null;
  updated_at: number;
  integrated_revision: number | null;
  checks: number;
  failed_checks: number;
};
export type ArtifactRef = { name: string; sha256: string; bytes: number; media_type?: string };
export type Check = { name: string; status: "pass" | "fail"; detail?: string };
export type Manifest = {
  schema: string;
  asset: string;
  candidate: ArtifactRef;
  recipe_sha256?: string | null;
  artifacts: ArtifactRef[];
  producer_receipt?: ArtifactRef | null;
  game_revision: string;
  geometry_export?: ArtifactRef | null;
  review_config: Record<string, unknown>;
  baseline?: string | null;
  technical: Check[];
};
export type Revision = {
  number: number;
  identity: string;
  based_on: number | null;
  submitted_by: string;
  submitted_at: number;
  manifest: Manifest;
};
export type Decision = { revision: number; verdict: Verdict; reviewer: string; note?: string; at: number };
export type Anchor = {
  component?: string;
  lod?: number;
  clip?: string;
  time_ms?: number;
  camera?: string;
  layer?: string;
};
export type Comment = { id: number; revision: number; author: string; role: Role; body: string; anchor: Anchor; at: number };
export type Integration = { revision: number; reference: string; by: string; at: number };
export type Task = {
  id: number;
  asset: string;
  state: TaskState;
  reviewer: string | null;
  created_at: number;
  updated_at: number;
  revisions: Revision[];
  decisions: Decision[];
  comments: Comment[];
  integrations: Integration[];
};
export type AuditEvent = {
  seq: number;
  at: number;
  actor: string;
  role: Role;
  action: string;
  task?: number;
  revision?: number;
  detail?: string;
};

/** A refusal of the service: its status, kind (`stale`, `conflict`, …) and message. */
export class ApiError extends Error {
  constructor(readonly status: number, readonly kind: string, message: string) {
    super(message);
  }
}

const TOKEN_KEY = "production-studio-token";

export function storedToken(): string | null {
  try { return sessionStorage.getItem(TOKEN_KEY); } catch { return null; }
}

export function storeToken(token: string | null) {
  try {
    if (token) { sessionStorage.setItem(TOKEN_KEY, token); } else { sessionStorage.removeItem(TOKEN_KEY); }
  } catch { /* a private window without storage keeps the token in memory only */ }
}

async function call(token: string, method: string, path: string, body?: unknown): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(`/api${path}`, {
      method,
      headers: { authorization: `Bearer ${token}`, ...(body === undefined ? {} : { "content-type": "application/json" }) },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new ApiError(0, "offline", "The studio is not answering. Is production-studio serve still running?");
  }
  if (!response.ok) {
    let kind = "error";
    let message = `The studio refused this (${response.status}).`;
    try {
      const refusal = await response.json();
      kind = refusal.error ?? kind;
      message = refusal.message ?? message;
    } catch { /* not JSON */ }
    throw new ApiError(response.status, kind, message);
  }
  return response;
}

async function json<T>(token: string, method: string, path: string, body?: unknown): Promise<T> {
  return (await call(token, method, path, body)).json();
}

const project = (id: string) => `/projects/${encodeURIComponent(id)}`;

export const api = {
  projects: (token: string) => json<{ projects: Project[] }>(token, "GET", "/projects").then((r) => r.projects),
  tasks: (token: string, p: string) => json<{ tasks: Summary[] }>(token, "GET", `${project(p)}/tasks`).then((r) => r.tasks),
  task: (token: string, p: string, task: number) => json<Task>(token, "GET", `${project(p)}/tasks/${task}`),
  audit: (token: string, p: string) => json<{ events: AuditEvent[] }>(token, "GET", `${project(p)}/audit`).then((r) => r.events),
  claim: (token: string, p: string, task: number, revision: number) =>
    call(token, "POST", `${project(p)}/tasks/${task}/claim`, { revision }),
  decide: (token: string, p: string, task: number, revision: number, verdict: Verdict, note: string) =>
    call(token, "POST", `${project(p)}/tasks/${task}/decisions`, { revision, verdict, note }),
  comment: (token: string, p: string, task: number, revision: number, body: string, anchor: Anchor) =>
    json<{ id: number }>(token, "POST", `${project(p)}/tasks/${task}/comments`, { revision, body, anchor }),
  blob: async (token: string, p: string, sha256: string) => (await call(token, "GET", `${project(p)}/blobs/${sha256}`)).blob(),
};
