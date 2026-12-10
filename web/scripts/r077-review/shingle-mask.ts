import { createHash } from 'node:crypto';
import { join } from 'node:path';

type FileRef = { path: string; sha256: string };
type MaskScene = FileRef & { key: string; variant: string; resources: (FileRef & { uri: string; mediaType: string })[] };
type Gltf = {
  materials: { name: string; pbrMetallicRoughness?: { baseColorTexture?: { index: number } } }[];
  textures: { extensions?: { KHR_texture_basisu?: { source: number } } }[];
  images: { uri: string }[];
};

/** Embed the published unit IDs so the offline renderer can vary each shingle as a whole. */
export async function shingleMask(publicDir: string, variation: number) {
  const root = join(publicDir, 'buildings/outpost.kit');
  const file = Bun.file(join(root, 'manifest.json'));
  if (!await file.exists()) return undefined;
  const manifest: { assets: MaskScene[] } = await file.json();
  const entry = manifest.assets.find(asset => asset.key === 'outpost.kit.wear-masks' && asset.variant === 'default');
  if (!entry) return undefined; // Early Outpost releases predate the optional mask.
  async function bytes(ref: FileRef) {
    const data = Buffer.from(await Bun.file(join(root, ref.path)).arrayBuffer());
    if (createHash('sha256').update(data).digest('hex') !== ref.sha256) throw new Error('Outpost mask digest mismatch: ' + ref.path);
    return data;
  }
  if (entry.path !== 'scenes/outpost.kit.wear-masks/default.gltf') throw new Error('Unexpected Outpost wear-mask scene');
  const model: Gltf = JSON.parse((await bytes(entry)).toString());
  const binding = model.materials.find(m => m.name === 'outpost-wear-shingle')?.pbrMetallicRoughness?.baseColorTexture;
  const image = binding && model.textures[binding.index]?.extensions?.KHR_texture_basisu?.source;
  const uri = image !== undefined && model.images[image]?.uri;
  const texture = entry.resources.find(ref => ref.uri === uri && ref.mediaType === 'image/ktx2');
  if (!texture || texture.path !== 'resources/' + texture.sha256 + '.ktx2' || !/^[a-f0-9]{64}$/.test(texture.sha256)) {
    throw new Error('Expected the published KTX2 shingle mask');
  }
  return { mask: (await bytes(texture)).toString('base64'), variation };
}
