import type { PresentationAssets } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { wasm } from "../wasm";

let assets: PresentationAssets | null = null;

/**
 * The bundle names, entry keys, icon files and bounds both clients load by (`mmorpg-presentation`, #1573); read once
 * per page, so it needs the module loaded.
 */
export function presentationAssets(): PresentationAssets {
  assets ??= wasm.presentationAssets();
  return assets;
}

/** Where a fetched bundle (`presentationAssets()`'s bundle paths) is served under the page's base, with a trailing slash. */
export function bundleUrl(bundle: string): string {
  return `${import.meta.env.BASE_URL}${bundle}/`;
}
