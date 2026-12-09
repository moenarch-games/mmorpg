import type { HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { FightComparison, FightSummary, Inspection } from "./sandbox-playback";
import { describeMarker, seconds } from "./sandbox-timeline";

/**
 * The combat sandbox's analysis panels (#1785, Atlas 5.6.i1785): the per-event inspector (why the zone decided a
 * marker, from the zone's own decision log at its tick), the fight summary, and the comparison of two recordings on
 * one timeline. Pure DOM over what the replay reports; nothing here decides anything.
 */

function node<K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]> = {}, ...children: (Node | string)[]):
  HTMLElementTagNameMap[K] {
  const made = Object.assign(document.createElement(tag), props);
  made.append(...children);
  return made;
}

/** The inspector's contents for `inspection`: the marker, then each decision's title and lines. */
export function inspectorContent(inspection: Inspection): Node[] {
  const header = node("p", { className: "sandbox-inspector-marker" },
    `Tick ${inspection.tick}: ${describeMarker(inspection.marker)}`);
  if (inspection.decisions.length === 0) {
    return [header, node("p", {}, "The zone logged no decision about these units at this tick.")];
  }
  return [header, ...inspection.decisions.map((decision) => {
    const units = decision.target ? `${decision.source} → ${decision.target}` : decision.source;
    const item = node("details", { open: true, className: `sandbox-decision sandbox-decision-${decision.kind}` },
      node("summary", {}, decision.title, node("span", { className: "sandbox-decision-units" }, ` ${units}`)),
      node("ul", {}, ...decision.lines.map((line) => node("li", {}, line))));
    item.dataset["kind"] = decision.kind;
    return item;
  })];
}

/** The summary's contents: time to kill, downtime, deaths, then each unit's and each damage flow's numbers. */
export function summaryContent(summary: FightSummary, viewer: string): Node[] {
  const facts = [
    `Length ${seconds(summary.ticks)}`,
    summary.timeToKill === undefined ? "not every foe fell" : `time to kill ${seconds(summary.timeToKill)}`,
    `downtime ${seconds(summary.downtime)}`,
  ];
  const deaths = summary.deaths.map((death) => `${death.unit}${death.killer ? ` by ${death.killer}` : ""} at tick ${death.tick}`
    + (death.timeToKill === undefined ? "" : ` (${seconds(death.timeToKill)} from its first wound)`));
  const head = (...cells: string[]) => node("tr", {}, ...cells.map((cell) => node("th", {}, cell)));
  const row = (...cells: (string | number)[]) => node("tr", {}, ...cells.map((cell) => node("td", {}, String(cell))));
  const units = node("table", {}, head("unit", "dealt", "taken", "healed", "hits", "crits", "misses", "evaded", "blocked", "actions"),
    ...summary.units.map((unit) => row(unit.unit === viewer ? `${unit.unit} (trainee)` : unit.unit, unit.dealt, unit.taken,
      unit.healed, unit.hits, unit.criticalHits, unit.misses, unit.evaded, unit.blocked, unit.actions)));
  const flows = node("table", {}, head("source", "target", "damage", "hits"),
    ...summary.flows.map((flow) => row(flow.source, flow.target, flow.amount, flow.hits)));
  return [node("p", {}, facts.join(" · ")), node("p", {}, deaths.length > 0 ? `Deaths: ${deaths.join("; ")}` : "No deaths"),
    units, node("p", {}, "Damage by source"), flows];
}

/** One line on where two recordings part. */
export function comparisonText(comparison: FightComparison): string {
  const at = (ticks: number | undefined) => ticks === undefined ? "never" : `+${ticks} ticks (${seconds(ticks)})`;
  const start = comparison.sameStart ? "Same setup and start" : "Different setups or starts";
  return `${start}; lengths ${seconds(comparison.ticks[0])} and ${seconds(comparison.ticks[1])}. `
    + `Inputs part at ${at(comparison.firstCommandDivergence)}, the zone at ${at(comparison.firstDivergence)}, `
    + `the events at ${at(comparison.firstMarkerDivergence)}.`;
}

/** The second recording drawn as grey ghosts beside the first, and an inspection's geometry, as one overlay view. */
export function overlayView(inspected: HitboxView | null, ghost: HitboxView | null): HitboxView | null {
  if (!inspected && !ghost) { return null; }
  return {
    bodies: [...inspected?.bodies ?? [], ...(ghost?.bodies ?? []).map((body) => ({ ...body, kind: "ghost" }))],
    strikes: [...inspected?.strikes ?? [], ...ghost?.strikes ?? []],
    bites: [...inspected?.bites ?? [], ...ghost?.bites ?? []],
  };
}
