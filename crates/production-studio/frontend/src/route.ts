// Deep links live in the fragment: #/<project>[/tasks/<task>[/r/<revision>[/c/<comment>]]].
// A link to a task names its revision, so whoever opens it reviews exactly that revision.

export type Route = { project: string | null; task: number | null; revision: number | null; comment: number | null };

export function parseRoute(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
  const number = (value: string | undefined) => {
    const parsed = Number(value);
    return value !== undefined && Number.isInteger(parsed) && parsed > 0 ? parsed : null;
  };
  const route: Route = { project: parts[0] ?? null, task: null, revision: null, comment: null };
  if (parts[1] === "tasks") { route.task = number(parts[2]); }
  if (route.task !== null && parts[3] === "r") { route.revision = number(parts[4]); }
  if (route.revision !== null && parts[5] === "c") { route.comment = number(parts[6]); }
  return route;
}

export function formatRoute(route: Partial<Route>): string {
  let hash = "#/";
  if (!route.project) { return hash; }
  hash += encodeURIComponent(route.project);
  if (route.task == null) { return hash; }
  hash += `/tasks/${route.task}`;
  if (route.revision == null) { return hash; }
  hash += `/r/${route.revision}`;
  if (route.comment == null) { return hash; }
  return `${hash}/c/${route.comment}`;
}

/** The absolute deep link of a route, to copy into an issue or a message. */
export function linkTo(route: Partial<Route>): string {
  return `${location.origin}${location.pathname}${formatRoute(route)}`;
}

/** The web page of a task's GitHub reference (`owner/repo#number`, #1669); GitHub redirects an issue number that is a pull request. */
export function githubUrl(reference: string): string | null {
  const match = reference.match(/^([A-Za-z0-9._-]+)\/([A-Za-z0-9._-]+)#([1-9][0-9]*)$/);
  return match ? `https://github.com/${match[1]}/${match[2]}/issues/${match[3]}` : null;
}
