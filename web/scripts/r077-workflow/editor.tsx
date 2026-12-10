import { useEffect, useRef, useState, type ChangeEvent } from "react";
import { createRoot } from "react-dom/client";
import type { WorkflowEditorDocument } from "@moritzbrantner/workflow-editor/core";
import {
  buildWorkflowEditorDocumentFile,
  parseWorkflowEditorDocumentFile,
} from "@moritzbrantner/workflow-editor/persistence";
import {
  WorkflowWorkbench,
  type WorkflowWorkbenchPanelState,
} from "@moritzbrantner/workflow-editor/react";
import { r077NodeKinds, r077NodeTemplates, upgradeR077WorkflowDocument } from "./catalog";

type WorkflowData = Record<string, unknown>;
type WorkflowFile = ReturnType<typeof parseWorkflowEditorDocumentFile<WorkflowData, WorkflowData>>;
type AssetOutput = {
  key: string;
  archive?: string;
  recipe?: string;
};
type RunStatus = {
  status: "running" | "succeeded" | "failed";
  events: string[];
  error?: string;
  viewer?: string;
  receipt?: string;
  offline?: string;
  assetOutputs?: AssetOutput[];
};

const maxWorkflowBytes = 256 * 1024;
const messageFor = (error: unknown) => (error instanceof Error ? error.message : String(error));

function parseR077File(text: string): WorkflowFile {
  const file = parseWorkflowEditorDocumentFile<WorkflowData, WorkflowData>(text);
  const unsupported = file.document.nodes.find(
    (node) => !r077NodeKinds.some((kind) => kind === node.kind),
  );
  if (unsupported) {
    throw new Error(`The r077 catalog does not have a node called ${unsupported.kind}.`);
  }
  return { ...file, document: upgradeR077WorkflowDocument(file.document) };
}

function saveFile(file: WorkflowFile) {
  const blob = new Blob([JSON.stringify(file, null, 2) + "\n"], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = "r077.workflow.json";
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function record(value: unknown): Record<string, unknown> {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new TypeError("The local bake server returned an invalid response.");
  }
  return value as Record<string, unknown>;
}

async function request(
  path: string,
  signal: AbortSignal,
  options?: RequestInit,
): Promise<Record<string, unknown>> {
  const response = await fetch(path, {
    ...options,
    signal: AbortSignal.any([signal, AbortSignal.timeout(15_000)]),
  });
  const responseData: unknown = await response.json();
  const result = record(responseData);
  if (!response.ok) {
    throw new Error(
      typeof result.error === "string"
        ? result.error
        : `The local bake server returned HTTP ${response.status}.`,
    );
  }
  return result;
}

function readAssetOutputs(value: unknown): AssetOutput[] {
  if (!Array.isArray(value)) {
    return [];
  }
  return value.flatMap((entry): AssetOutput[] => {
    if (!entry || typeof entry !== "object") {
      return [];
    }
    const { key, archive, recipe } = entry;
    if (typeof key !== "string" || !/^(?:greyhaven-meadow\.kit|greyhaven-trees\.kit|woodland-bushes\.kit|greyhaven\.terrain|house-0[1-3])$/.test(key)) {
      return [];
    }
    return [
      {
        key,
        ...(typeof archive === "string" ? { archive } : {}),
        ...(typeof recipe === "string" ? { recipe } : {}),
      },
    ];
  });
}

function readStatus(value: Record<string, unknown>): RunStatus {
  const { status, events, error, viewer, receipt, offline, assetOutputs } = value;
  if (status !== "running" && status !== "succeeded" && status !== "failed") {
    throw new TypeError("The local bake server returned an unknown status.");
  }
  if (
    !Array.isArray(events) ||
    !events.every((entry): entry is string => typeof entry === "string")
  ) {
    throw new TypeError("The local bake server returned invalid run events.");
  }
  return {
    status,
    events,
    ...(typeof error === "string" ? { error } : {}),
    ...(typeof viewer === "string" ? { viewer } : {}),
    ...(typeof receipt === "string" ? { receipt } : {}),
    ...(typeof offline === "string" ? { offline } : {}),
    assetOutputs: readAssetOutputs(assetOutputs),
  };
}

function localRunHost(location: Location) {
  const local = ["127.0.0.1", "localhost", "[::1]"].includes(location.hostname);
  return local && location.protocol === "http:" && /^\/studio\/?$/u.test(location.pathname);
}

function localLink(path: string | undefined) {
  if (!path) {
    return undefined;
  }
  try {
    const url = new URL(path, location.origin);
    return url.origin === location.origin && url.protocol === "http:" ? url.href : undefined;
  } catch {
    return undefined;
  }
}

function R077Editor({
  initial,
  hosted,
  restoredRunId,
}: {
  initial: WorkflowFile;
  hosted: boolean;
  restoredRunId: string | null;
}) {
  const [file, setFile] = useState(initial);
  const [document, setDocument] = useState<WorkflowEditorDocument>(initial.document);
  const [revision, setRevision] = useState(0);
  const [palette, setPalette] = useState<WorkflowWorkbenchPanelState>({ minimized: true });
  const [message, setMessage] = useState(
    hosted
      ? "Select a node to edit its settings, then bake the district."
      : "Select a node to edit its settings. Save the workflow to bake it in the local r077 studio.",
  );
  const [error, setError] = useState<string>();
  const [outcome, setOutcome] = useState<RunStatus>();
  const [submitted, setSubmitted] = useState<WorkflowEditorDocument>();
  const inputRef = useRef<HTMLInputElement>(null);
  const requestRef = useRef<AbortController>(null);
  const restoreRef = useRef<AbortController>(null);

  useEffect(() => () => requestRef.current?.abort(), []);

  useEffect(() => {
    if (!restoredRunId) {
      return;
    }
    const controller = new AbortController();
    restoreRef.current = controller;
    void request(`/api/runs/${encodeURIComponent(restoredRunId)}`, controller.signal)
      .then((response) => {
        if (controller.signal.aborted) {
          return;
        }
        const status = readStatus(response);
        if (status.status !== "succeeded") {
          throw new Error(status.error ?? "This run has no completed outputs.");
        }
        setSubmitted(initial.document);
        setOutcome(status);
        setMessage("Restored completed regional candidate.");
      })
      .catch((reason: unknown) => {
        if (!controller.signal.aborted) {
          setError(`Could not restore the run outputs. ${messageFor(reason)}`);
        }
      });
    return () => controller.abort();
  }, [initial.document, restoredRunId]);

  function saved() {
    return buildWorkflowEditorDocumentFile(document, {
      ...(file.documentId ? { documentId: file.documentId } : {}),
      ...(file.documentName ? { documentName: file.documentName } : {}),
      ...(file.documentVersion !== undefined ? { documentVersion: file.documentVersion } : {}),
    });
  }

  async function open(event: ChangeEvent<HTMLInputElement>) {
    const selected = event.currentTarget.files?.[0];
    event.currentTarget.value = "";
    if (!selected) {
      return;
    }
    try {
      if (selected.size > maxWorkflowBytes) {
        throw new RangeError("Choose a workflow file under 256 KiB.");
      }
      const restored = parseR077File(await selected.text());
      restoreRef.current?.abort();
      setFile(restored);
      setDocument(restored.document);
      setRevision((value) => value + 1);
      setMessage(`Opened ${selected.name}.`);
      setError(undefined);
    } catch (reason) {
      setError(messageFor(reason));
    }
  }

  function save() {
    try {
      saveFile(saved());
      setMessage("Saved r077.workflow.json.");
      setError(undefined);
    } catch (reason) {
      setError(messageFor(reason));
    }
  }

  async function bake() {
    if (!hosted || requestRef.current) {
      return;
    }
    restoreRef.current?.abort();
    const controller = new AbortController();
    requestRef.current = controller;
    setSubmitted(document);
    setError(undefined);
    setOutcome({ status: "running", events: [] });
    setMessage("Submitting the workflow…");
    try {
      const response = await request("/api/runs", controller.signal, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(saved()),
      });
      if (typeof response.id !== "string" || !response.id) {
        throw new TypeError("The local bake server did not return a run identifier.");
      }
      setMessage("Baking and verifying the regional candidate…");
      const runPath = `/api/runs/${encodeURIComponent(response.id)}`;
      while (!controller.signal.aborted) {
        const status = readStatus(await request(runPath, controller.signal));
        setOutcome(status);
        if (status.status === "succeeded") {
          setMessage("Verified regional candidate built.");
          break;
        }
        if (status.status === "failed") {
          throw new Error(status.error ?? "The regional bake failed. Review the run events.");
        }
        await new Promise((resolve) => window.setTimeout(resolve, 750));
      }
    } catch (reason) {
      if (!controller.signal.aborted) {
        setOutcome((prior) => ({ status: "failed", events: prior?.events ?? [] }));
        setMessage("The workflow did not complete.");
        setError(messageFor(reason));
      }
    } finally {
      requestRef.current = null;
    }
  }

  const viewer = outcome?.status === "succeeded" ? localLink(outcome.viewer) : undefined;
  const receipt = outcome?.status === "succeeded" ? localLink(outcome.receipt) : undefined;
  const offline = outcome?.status === "succeeded" ? localLink(outcome.offline) : undefined;
  const assetOutputs = outcome?.status === "succeeded" ? (outcome.assetOutputs ?? []) : [];
  const running = outcome?.status === "running";
  return (
    <div className="r077-shell">
      <header className="r077-header">
        <h1>r077 regional workflow</h1>
        <div className="r077-actions">
          <input
            ref={inputRef}
            type="file"
            accept=".json,application/json"
            aria-label="Workflow file"
            hidden
            onChange={(event) => void open(event)}
          />
          <button type="button" onClick={() => inputRef.current?.click()}>
            Open workflow
          </button>
          <button type="button" onClick={save}>
            Save workflow
          </button>
          {hosted && (
            <button
              className="r077-run"
              type="button"
              disabled={running}
              onClick={() => void bake()}
            >
              {running ? "Baking…" : "Bake district"}
            </button>
          )}
        </div>
      </header>
      <section className="r077-status" aria-label="Build status">
        <p role="status">{message}</p>
        {error && <p role="alert">{error}</p>}
        {submitted && submitted !== document && (
          <p>The canvas has edits beyond the submitted workflow.</p>
        )}
        {viewer && (
          <a href={viewer} target="_blank" rel="noopener">
            Open regional viewer
          </a>
        )}
        {offline && <a href={offline} download>Download offline district</a>}
        {receipt && (
          <a href={receipt} target="_blank" rel="noopener">
            Open run receipt
          </a>
        )}
        {assetOutputs.length > 0 && (
          <details>
            <summary>Generated assets ({assetOutputs.length})</summary>
            {assetOutputs.map(({ key, archive, recipe }) => {
              const archiveLink = localLink(archive);
              const recipeLink = localLink(recipe);
              return (
                <div key={key}>
                  <span>{key} </span>
                  {archiveLink && <a href={archiveLink} aria-label={`Download ${key}`} download>Download asset</a>}{" "}
                  {recipeLink && <a href={recipeLink} aria-label={`Download ${key} recipe`} download>Download recipe</a>}
                </div>
              );
            })}
          </details>
        )}
        {outcome && outcome.events.length > 0 && (
          <details>
            <summary>Run events ({outcome.events.length})</summary>
            <ol className="r077-events">
              {outcome.events.map((event, index) => (
                <li key={index}>{event}</li>
              ))}
            </ol>
          </details>
        )}
      </section>
      <section className="r077-canvas" aria-label="Regional workflow graph">
        <WorkflowWorkbench
          key={revision}
          document={document}
          nodeTemplates={r077NodeTemplates}
          onDocumentChange={setDocument}
          overlayBehavior={{ palette: { controlledState: palette, onStateChange: setPalette } }}
          showGraphStats={false}
          showShortcutHint={false}
        />
      </section>
    </div>
  );
}

const element = document.getElementById("workflow-root");
if (!element) {
  throw new Error("Missing r077 workflow editor container.");
}
const root = createRoot(element);
try {
  const embedded = document.getElementById("workflow-data")?.textContent;
  if (!embedded) {
    throw new Error("Missing embedded r077 workflow.");
  }
  const hosted = localRunHost(location);
  const requestedRun = new URLSearchParams(location.search).get("run");
  const restoredRunId =
    hosted && requestedRun && /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/iu.test(requestedRun)
      ? requestedRun
      : null;
  root.render(
    <R077Editor initial={parseR077File(embedded)} hosted={hosted} restoredRunId={restoredRunId} />,
  );
} catch (error) {
  root.render(
    <p className="r077-fatal" role="alert">
      {messageFor(error)}
    </p>,
  );
}
