/**
 * Publishes the world top bar's bottom edge as the page's `--topbar-bottom` (#1849), so HUD pieces placed beneath it
 * (the unit frames, the combat sandbox's panel and recording bar) clear it when its toolbar wraps to a second row, as
 * it does in review scenarios. It is re-measured only when the top bar resizes, never per frame.
 */
export function publishTopbarEdge(document: Document): void {
  const topbar = document.querySelector<HTMLElement>(".topbar");
  if (!topbar || typeof ResizeObserver === "undefined") { return; }
  const root = document.documentElement;
  new ResizeObserver(() => {
    // A hidden top bar (picker, loading) measures 0: the HUD then keeps its own defaults.
    const bottom = topbar.hidden ? 0 : Math.ceil(topbar.getBoundingClientRect().bottom);
    root.style.setProperty("--topbar-bottom", `${bottom}px`);
  }).observe(topbar);
}
