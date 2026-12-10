import { lstat, readFile, rename, rm } from 'node:fs/promises';
import { dirname, join, relative, resolve } from 'node:path';
import { command, sha256 } from './native.mjs';
import { isDeepStrictEqual } from 'node:util';

// Package only the verified run's explicitly named files, never its private asset tree.
export async function offlineDistrict(out, id, products) {
  const root = resolve(out, 'runs', id);
  const receipt = JSON.parse(await readFile(join(root, 'workflow.receipt.json'), 'utf8'));
  const candidate = JSON.parse(await readFile(join(root, 'candidate.json'), 'utf8'));
  const files = new Map([
    ['candidate.json', null], ['workflow.receipt.json', null], ['workflow.html', null],
    ['workflow.json', receipt.documentSha256],
  ]);
  const allowed = new Set(['region.glb', 'region.png', 'track-fit.png', 'tracks.json', 'terrain.json', 'district.json', 'grass-field.json']);
  const required = ['region.glb', 'region.png', 'track-fit.png', 'tracks.json', 'terrain.json', 'district.json'];
  if (Object.values(receipt.evidence.results).some(node => node.outputs?.groundcover)) required.push('grass-field.json');
  for (const name of required) {
    if (typeof candidate.sha256?.[name] !== 'string') throw new Error('Missing artifact hash: ' + name);
  }
  for (const [name, digest] of Object.entries(candidate.sha256 ?? {})) {
    if (allowed.has(name)) files.set(name, digest);
  }
  const viewer = Object.values(receipt.evidence.results).find(node => node.outputs?.viewer?.file === 'explore.html');
  const verified = Object.values(receipt.evidence.results).find(node => node.outputs?.verified?.kind === 'r077.verified');
  if (!viewer || !verified || verified.outputs.verified.candidateSha256 !== files.get('region.glb')) {
    throw new Error('Run has no verified district viewer');
  }
  files.set('explore.html', viewer.outputs.viewer.sha256);
  for (const product of products) {
    const prefix = `/runs/${id}/`;
    if (!product.archive.startsWith(prefix) || !product.recipe.startsWith(prefix)) throw new Error('Invalid run product');
    files.set(product.archive.slice(prefix.length), product.sha256);
    const recipeName = product.recipe.slice(prefix.length);
    files.set(recipeName, candidate.sha256?.[recipeName] ?? null);
    const recipe = Object.values(receipt.evidence.results)
      .map(({ outputs }) => outputs?.assets?.sources?.[product.key] ?? outputs?.candidate?.supportingAssets?.[product.key])
      .find(Boolean)?.recipe;
    if (recipe && !isDeepStrictEqual(JSON.parse(await readFile(join(root, recipeName), 'utf8')), recipe)) {
      throw new Error('Run recipe mismatch: ' + product.key);
    }
    if (product.key.endsWith('.kit')) {
      for (const extra of ['lineage.json', 'growth-settings.json']) {
        const name = `assets/${product.key}/${extra}`;
        try { await lstat(join(root, name)); files.set(name, null); }
        catch (error) { if (error.code !== 'ENOENT') throw error; }
      }
    }
  }
  for (const [name, digest] of files) {
    const path = resolve(root, name);
    if (!name || relative(root, path).startsWith('..')) throw new Error('Invalid run artifact path');
    // Reject symlinked parents as well as symlinked files.
    let part = path;
    while (part !== root) {
      if ((await lstat(part)).isSymbolicLink()) throw new Error('Symlink in run artifact: ' + name);
      part = dirname(part);
    }
    if (digest && sha256(await readFile(path)) !== digest) throw new Error('Run artifact hash mismatch: ' + name);
  }
  const target = join(root, 'offline-district.zip');
  const temporary = target + '.' + crypto.randomUUID() + '.tmp';
  try {
    await command(['python3', join(import.meta.dir, 'offline-zip.py'), root, temporary, JSON.stringify([...files.keys()])]);
    await rename(temporary, target);
  } finally { await rm(temporary, { force: true }); }
  return target;
}
