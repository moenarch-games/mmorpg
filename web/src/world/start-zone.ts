/**
 * Where this page's local world starts (#2117). A page hosts one start zone for its whole visit: `?start=<name>` names
 * it, Greyhaven without the parameter. The names, IDs and start areas come from the shared `TerrainZone` through
 * `startZones`, so a further zone needs its dressing files listed below and nothing else here.
 *
 * Every zone has its own saved world and a character plays in the zone it stands in, so a character of another zone
 * opens the page again with that zone (`pageAddress`): no page ever hosts, or saves over, two worlds.
 */

const START_PARAMETER = "start";
const CHARACTER_PARAMETER = "character";

export type StartZone = {
  /** Its `?start=` value and content directory. */
  name: string;
  /** Its zone ID. */
  zone: number;
  title: string;
  /** The area a new character stands in. */
  area: number;
  areaName: string;
};

/** Greyhaven's zone ID: review scenarios, arenas and online worlds start from it. */
export const DEFAULT_ZONE = 1;

/** The start zone `?start=` names among `zones`; the default (the first) for none or an unknown name. */
export function chosenStartZone(zones: readonly StartZone[], search: string): StartZone {
  const name = new URLSearchParams(search).get(START_PARAMETER);
  const chosen = zones.find((zone) => zone.name === name) ?? zones[0];
  if (!chosen) { throw new Error("No world start zone is known."); }
  return chosen;
}

/** The character the page opens on (`pageAddress` wrote it), or null. */
export function openedCharacter(search: string): string | null {
  return new URLSearchParams(search).get(CHARACTER_PARAMETER);
}

/** This page's address (`href`) with its world in `zone` and `characterId` selected; every other parameter stays. */
export function pageAddress(href: string, zone: StartZone, characterId: string): string {
  const address = new URL(href);
  if (zone.zone === DEFAULT_ZONE) { address.searchParams.delete(START_PARAMETER); } else { address.searchParams.set(START_PARAMETER, zone.name); }
  address.searchParams.set(CHARACTER_PARAMETER, characterId);
  return address.href;
}

/** The dressing a page fetches per start zone, by the files the module asks for (`zoneDressingFiles`). */
const DRESSING: Readonly<Record<string, Readonly<Record<string, URL>>>> = {
  greyhaven: { "nature.json": new URL("../../../content/greyhaven/dressing/nature.json", import.meta.url) },
  isendale: {
    "nature.json": new URL("../../../content/isendale/dressing/nature.json", import.meta.url),
    "cathedral-forest.json": new URL("../../../content/isendale/dressing/cathedral-forest.json", import.meta.url),
    "sites.json": new URL("../../../content/isendale/dressing/sites.json", import.meta.url),
  },
};

/** The dressing files `files` of the start zone `name`, in the module's order. */
export async function fetchDressing(name: string, files: readonly string[]): Promise<Uint8Array[]> {
  return Promise.all(files.map(async (file) => {
    const url = DRESSING[name]?.[file];
    if (!url) { throw new Error(`The page does not know ${name}'s dressing file ${file}.`); }
    const response = await fetch(url);
    if (!response.ok) { throw new Error(`The placements of ${name} (${file}) could not load (HTTP ${response.status}).`); }
    return new Uint8Array(await response.arrayBuffer());
  }));
}
