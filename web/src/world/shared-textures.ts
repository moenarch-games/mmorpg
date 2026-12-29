import * as THREE from "three";
import { KTX2Loader } from "three/examples/jsm/loaders/KTX2Loader.js";

/**
 * `url` as the browser requests it. Every piece of a kit is a glTF in its own directory and names the kit's images from
 * there (`scenes/<piece>/../../resources/<hash>.ktx2`). three.js joins the paths without resolving them and compares
 * the text, so one image of a 40-piece kit was 40 files to it: fetched and transcoded 40 times.
 */
export function canonicalUrl(url: string): string {
  return url.includes("/../") || url.includes("/./") ? new URL(url, globalThis.location?.href).href : url;
}

/** Every three.js file loader asks its manager for the URL first, so requests under way and `THREE.Cache` match by it. */
THREE.DefaultLoadingManager.setURLModifier(canonicalUrl);

/** What the glTFs naming one transcoded image hold of it: the first URL text's texture, and a copy for each other text. */
type Named = { first: string; untouched: THREE.Texture; copies: Map<string, THREE.Texture> };
const named = new WeakMap<THREE.Texture, Named>();

/** A copy of `texture` on the same pixels, which the GPU then also holds once; copying alone would upload them again. */
function copyOf<T extends THREE.Texture>(texture: T): T {
  const { version } = texture.source;
  const copy = texture.clone() as T;
  texture.source.version = version;
  return copy;
}

/**
 * The texture that a glTF naming the transcoded image `texture` as `url` gets. A glTF sets its own sampler and colour
 * space on its textures, so glTFs that name an image differently each get their own object, as when each transcoded it.
 */
export function textureNamed<T extends THREE.Texture>(texture: T, url: string): T {
  let known = named.get(texture);
  if (!known) {
    known = { first: url, untouched: copyOf(texture), copies: new Map() };
    named.set(texture, known);
  }
  if (known.first === url) { return texture; }
  let copy = known.copies.get(url);
  if (!copy) {
    copy = copyOf(known.untouched);
    known.copies.set(url, copy);
  }
  return copy as T;
}

/** three.js's KTX2 loader, transcoding an image that several glTFs name once. */
export class SharedKtx2Loader extends KTX2Loader {
  override load(...[url, onLoad, onProgress, onError]: Parameters<KTX2Loader["load"]>): ReturnType<KTX2Loader["load"]> {
    return super.load(url, (texture) => { onLoad?.(textureNamed(texture, url)); }, onProgress, onError);
  }
}
