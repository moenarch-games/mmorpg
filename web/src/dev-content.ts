/**
 * The tuning loop's page half (#1591), loaded only under `bun run dev` (`import.meta.env.DEV`): the dev server
 * (`scripts/content-reload.ts`) serves the content files edited since it started. Right after a `mmorpg-wasm`
 * instance starts, {@link installEditedContent} hands them to its dev-only `devInstallContent` export, which
 * checks them with the zone's own loaders and installs them before anything reads content. On each edit,
 * {@link watchEditedContent} checks the files in the running instance: an error shows in an overlay and the
 * page keeps running; a clean set reloads the page, which restarts the local zone on the edited content.
 */

/** The dev server's endpoint for the edited content files (`scripts/content-reload.ts`). */
const EDITED_CONTENT_PATH = "/__mmorpg/content";
/** The dev server's HMR event for a content edit. */
const CONTENT_EVENT = "mmorpg:content";

/** What the WASM module made of an edited set. */
export interface ContentReport {
  /** The edited tuning files it applies (or would). */
  applied: string[];
  /** Edited files no tuning loader reads: they need a rebuild. */
  ignored: string[];
  /** Every error the loaders found; nothing applies while there is one. */
  errors: string[];
}

/** The dev-only exports of a `mmorpg-wasm` built with its `dev-content` feature; a build without it has neither. */
export interface DevContentExports {
  devCheckContent?: (edited: string) => string;
  devInstallContent?: (edited: string) => string;
}

async function editedContent(): Promise<string> {
  const response = await fetch(EDITED_CONTENT_PATH, { cache: "no-store" });
  return response.ok ? response.text() : "{}";
}

/** The files the page's own instance installed at start, to tell a rebuild-only edit from a tuning one. */
let installed: string[] = [];

/**
 * Installs the edited content files in a freshly started `mmorpg-wasm` instance. `quiet` instances (workers)
 * report nothing: the page's own instance shows the report.
 */
export async function installEditedContent(bindings: object, quiet = false): Promise<ContentReport | null> {
  const module = bindings as DevContentExports;
  if (!module.devInstallContent) { return null; }
  const edited = await editedContent();
  if (edited === "{}") { return null; }
  const report = JSON.parse(module.devInstallContent(edited)) as ContentReport;
  if (!quiet) {
    installed = report.applied;
    if (report.applied.length > 0) {
      console.info(`[tuning] applied ${report.applied.length} edited content file(s):`, report.applied);
    }
    if (report.errors.length > 0 || report.ignored.length > 0) { showReport(report); }
  }
  return report;
}

/** Checks every content edit in the running instance; reloads to apply a clean set, shows any error. */
export function watchEditedContent(bindings: object): void {
  const module = bindings as DevContentExports;
  const check = module.devCheckContent;
  if (!check || !import.meta.hot) { return; }
  import.meta.hot.on(CONTENT_EVENT, async () => {
    const report = JSON.parse(check(await editedContent())) as ContentReport;
    if (report.errors.length > 0) {
      showReport(report);
    } else if (report.applied.join("\n") !== installed.join("\n")) {
      location.reload();
    } else {
      showReport(report);
    }
  });
}

/** One overlay at most; a newer report replaces it. */
let overlay: HTMLElement | null = null;

/** The text the overlay shows for `report`. */
export function reportText(report: ContentReport): string {
  const lines: string[] = [];
  if (report.errors.length > 0) {
    lines.push("Content edits do not load; the zone keeps the last content that did:", "", ...report.errors);
  }
  if (report.ignored.length > 0) {
    if (lines.length > 0) { lines.push(""); }
    lines.push("Edited files the tuning loop does not reload (restart `bun run dev` to rebuild):", ...report.ignored);
  }
  return lines.join("\n");
}

function showReport(report: ContentReport): void {
  overlay?.remove();
  overlay = document.createElement("div");
  overlay.setAttribute("role", "alert");
  overlay.style.cssText = [
    "position:fixed", "inset:12px 12px auto 12px", "z-index:2147483647", "max-height:70vh", "overflow:auto",
    "padding:12px 14px", "border:2px solid #d33", "border-radius:6px", "background:#1b1111ee", "color:#fdd",
    "font:13px/1.45 ui-monospace,monospace", "white-space:pre-wrap",
  ].join(";");
  const close = document.createElement("button");
  close.textContent = "Dismiss";
  close.style.cssText = "float:right;margin-left:12px";
  close.addEventListener("click", () => { overlay?.remove(); overlay = null; });
  const text = document.createElement("div");
  text.textContent = reportText(report);
  overlay.append(close, text);
  document.body.append(overlay);
}
