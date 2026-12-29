import { artworkOf, glyphOf, type AbilityArtwork } from "./ability-presentation";

const SVG = "http://www.w3.org/2000/svg";

/** Artwork that failed to load: its abilities show their glyph for the rest of the page's life. */
const broken = new Set<string>();

function glyphElement(ability: number): SVGSVGElement {
  const { glyph, accent } = glyphOf(ability);
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", glyph);
  path.setAttribute("fill", accent);
  path.setAttribute("fill-rule", "evenodd");
  svg.append(path);
  return svg;
}

/**
 * An ability's picture for a slot, a tooltip or an aura: its artwork, or its glyph when it has none or the artwork does
 * not load. Decorative: the element around it carries the name.
 */
export function abilityIcon(ability: number, artwork: AbilityArtwork | null = artworkOf(ability)): HTMLImageElement | SVGSVGElement {
  if (!artwork || broken.has(artwork.regular)) {
    return glyphElement(ability);
  }
  const image = document.createElement("img");
  image.addEventListener("error", () => {
    broken.add(artwork.regular);
    image.replaceWith(glyphElement(ability));
  });
  // An aura row is rebuilt each second as its timers change; an asynchronous decode would blink.
  image.decoding = "sync";
  image.src = artwork.regular;
  image.srcset = `${artwork.regular} 1x, ${artwork.highDpi} 2x`;
  image.alt = "";
  image.setAttribute("aria-hidden", "true");
  image.draggable = false;
  image.width = 64;
  image.height = 64;
  return image;
}
