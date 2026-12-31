import * as THREE from "three";
import type { EmitterDescription } from "@moritzbrantner/three-lighting";
import { wasm } from "../wasm";

/** A shared emitter's sprite: drawn by `mmorpg-wasm` (`spritePicture`), or a picture under the site's root. */
export type SpriteName = { name: string; file: string | null };

/** An emitter as `mmorpg-wasm` describes it: three-lighting's description with its sprite named. */
export type SharedEmitter = Omit<EmitterDescription, "texture"> & {
  sprite: SpriteName | null;
  flipbook: { grid: [number, number]; frames: number } | null;
};

const textures = new Map<string, THREE.Texture>();

/** The one texture of `sprite`, made on first use and kept with the page. */
export function spriteTexture(sprite: SpriteName): THREE.Texture {
  let texture = textures.get(sprite.name);
  if (!texture) {
    texture = sprite.file ? pictured(sprite.file) : drawn(sprite.name);
    texture.colorSpace = THREE.SRGBColorSpace;
    texture.magFilter = THREE.LinearFilter;
    texture.wrapS = THREE.ClampToEdgeWrapping;
    texture.wrapT = THREE.ClampToEdgeWrapping;
    textures.set(sprite.name, texture);
  }
  return texture;
}

/** `mmorpg-wasm`'s sprite `name`, mipmapped. */
function drawn(name: string): THREE.Texture {
  const bytes = wasm.spritePicture(name);
  const size = new DataView(bytes.buffer, bytes.byteOffset, 4).getUint32(0, true);
  const texture = new THREE.DataTexture(bytes.slice(4), size, size, THREE.RGBAFormat);
  texture.generateMipmaps = true;
  texture.minFilter = THREE.LinearMipmapLinearFilter;
  texture.needsUpdate = true;
  return texture;
}

/** The picture `file`: a flipbook, whose neighbouring frames mipmaps would bleed into each other. */
function pictured(file: string): THREE.Texture {
  const texture = new THREE.TextureLoader().load(`${import.meta.env.BASE_URL}${file}`, undefined, undefined, () => {
    console.warn(`The particle sprite ${file} did not load; its particles stay plain.`);
  });
  // The first frame is the picture's top left, as render-engine reads it.
  texture.flipY = false;
  texture.generateMipmaps = false;
  texture.minFilter = THREE.LinearFilter;
  return texture;
}

/** A shared emitter's description for three-lighting, with its texture. */
export function emitterDescription({ sprite, flipbook, ...rest }: SharedEmitter, texture: (sprite: SpriteName) => THREE.Texture): EmitterDescription {
  return { ...rest, texture: sprite ? { texture: texture(sprite), mapping: "modulate", flipbook } : null };
}
