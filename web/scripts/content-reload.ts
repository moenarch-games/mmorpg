import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import type { Plugin } from "vite";

/** The endpoint the page fetches the edited content files from. */
export const EDITED_CONTENT_PATH = "/__mmorpg/content";
/** The endpoint the dev feel panel (#1763) saves its preset to: a POST of `{ path: text }`. */
export const FEEL_SAVE_PATH = "/__mmorpg/feel";
/** The only files a feel preset writes, under `content/`. */
export const FEEL_FILES: readonly string[] = ["feel/movement.json", "feel/combat.json"];

/** The custom HMR event a content edit sends the page. */
export const CONTENT_EVENT = "mmorpg:content";

/** Every `.json` file under `root`, as text by its `/`-separated path relative to `root`. */
export function readContent(root: string): Map<string, string> {
  const files = new Map<string, string>();
  const visit = (directory: string) => {
    for (const name of readdirSync(directory)) {
      const path = join(directory, name);
      if (statSync(path).isDirectory()) {
        visit(path);
      } else if (name.endsWith(".json")) {
        files.set(relative(root, path).split(sep).join("/"), readFileSync(path, "utf8"));
      }
    }
  };
  visit(root);
  return files;
}

/** The files of `current` whose text differs from `baseline`'s, new ones included. */
export function editedSince(baseline: Map<string, string>, current: Map<string, string>): Record<string, string> {
  const edited: Record<string, string> = {};
  for (const [path, text] of current) {
    if (baseline.get(path) !== text) { edited[path] = text; }
  }
  return edited;
}

/**
 * The tuning loop's dev-server half (#1591), only under `vite` serve: the WASM module `bun run dev` built
 * compiled in `content/` as it was at start, so this snapshots it then, watches it, serves the files edited
 * since at {@link EDITED_CONTENT_PATH} and tells the page about each edit with a {@link CONTENT_EVENT} HMR
 * event. The page checks the edits with the zone's own loaders and reloads to apply them
 * (`src/dev-content.ts`). The Pages build never includes it.
 */
export function contentReload(contentRoot: string): Plugin {
  let baseline = new Map<string, string>();
  return {
    name: "mmorpg-content-reload",
    apply: "serve",
    configureServer(server) {
      baseline = readContent(contentRoot);
      server.watcher.add(contentRoot);
      const notify = (path: string) => {
        const inside = relative(contentRoot, path);
        if (inside.startsWith("..") || !path.endsWith(".json")) { return; }
        server.ws.send({ type: "custom", event: CONTENT_EVENT, data: { path: inside.split(sep).join("/") } });
      };
      server.watcher.on("change", notify);
      server.watcher.on("add", notify);
      server.middlewares.use(EDITED_CONTENT_PATH, (_request, response) => {
        response.setHeader("Content-Type", "application/json");
        response.setHeader("Cache-Control", "no-store");
        response.end(JSON.stringify(editedSince(baseline, readContent(contentRoot))));
      });
      // The feel panel's "Save as preset" (#1763): the two feel files only; the watcher then runs the loop.
      server.middlewares.use(FEEL_SAVE_PATH, (request, response) => {
        if (request.method !== "POST") { response.statusCode = 405; response.end(); return; }
        let body = "";
        request.setEncoding("utf8");
        request.on("data", (chunk: string) => { body += chunk; });
        request.on("end", () => {
          try {
            const files = JSON.parse(body) as Record<string, unknown>;
            const paths = Object.keys(files);
            if (paths.length === 0 || paths.some((path) => !FEEL_FILES.includes(path) || typeof files[path] !== "string")) {
              throw new Error(`a feel preset writes only `);
            }
            for (const path of paths) { writeFileSync(join(contentRoot, path), files[path] as string); }
            response.end();
          } catch (error) {
            response.statusCode = 400;
            response.end(error instanceof Error ? error.message : String(error));
          }
        });
      });
    },
  };
}
