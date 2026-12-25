/** A required element of the browser game's static shell. */
export function requireElement<T extends Element>(selector: string): T {
  const element = document.querySelector<T>(selector);
  if (!element) { throw new Error(`Tech demo shell is missing ${selector}`); }
  return element;
}

export function browserStorage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

/**
 * The page the visitor came from, when it is another one of this site (`here`'s origin) outside the game (`base`),
 * such as a mode's own start page; null for everything else, a search engine included.
 */
export function cameFrom(referrer: string, here: URL, base: string): string | null {
  if (referrer === "") { return null; }
  const from = new URL(referrer);
  return from.origin === here.origin && !from.pathname.startsWith(base) ? from.href : null;
}

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
