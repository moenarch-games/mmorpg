import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, sep } from "node:path";
import type { Plugin } from "vite";

/** The endpoint the page fetches the edited content files from. */
export const EDITED_CONTENT_PATH = "/__mmorpg/content";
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
    },
  };
}
