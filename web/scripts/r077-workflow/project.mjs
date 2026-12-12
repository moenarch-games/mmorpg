import { join, resolve } from 'node:path';
import { assetProducts, candidateProducts } from './native.mjs';
import { offlineDistrict } from './offline.mjs';
import { buildAuthor } from './author.mjs';
import { bake, compileDocument, loadWorkflowTools, maxDocumentBytes } from './bake.mjs';

export const options = Object.fromEntries(['public', 'asset-tooling', 'workflow-editor', 'workflow-runner', 'procgen-studio', 'reuse-assets-from']
  .map(key => [key, { type: 'string' }]));

export async function openProject(values, studio) {
  const repo = resolve(import.meta.dir, '../../..');
  const authoring = join(repo, 'content/world/authoring');
  const config = {
    studio, repo, atlas: join(authoring, 'atlas.py'), checker: join(authoring, 'check_r077_district.py'),
    viewer: join(repo, 'web/scripts/r077-review/build.ts'), public: resolve(values.public ?? join(repo, 'web/public')),
    assets: resolve(values['asset-tooling'] ?? join(repo, '../asset-tooling')),
    editor: resolve(values['workflow-editor'] ?? join(repo, '../workflow-editor')),
    runner: resolve(values['workflow-runner'] ?? join(repo, '../workflow-runner')),
    out: resolve(values.out ?? join(repo, 'artifacts/r077-studio')),
    reuseAssetsFrom: values['reuse-assets-from'],
  };
  if (config.out === join(repo, 'content') || config.out.startsWith(join(repo, 'content') + '/')) {
    throw new Error('Choose an output directory outside game content');
  }
  const [tools, author] = await Promise.all([loadWorkflowTools(config), buildAuthor(config)]);
  return {
    out: config.out, workflow: join(authoring, 'r077.workflow.json'), maxDocumentBytes, author,
    compile: text => compileDocument(text, tools),
    bake: (compiled, id, notify) => bake(config, tools, author, compiled, id, notify),
    completed: id => completedRun(config.out, id),
    metrics: id => runMetrics(config.out, id),
    offlineFilename: 'r077-offline-district.zip',
    offline: (id, products) => offlineDistrict(config.out, id, products),
  };
}

/** Headline counts from the verified candidate for Procgen Studio's variation comparison. */
export async function runMetrics(out, id) {
  if (!await completedRun(out, id)) throw new Error('Unknown R077 run');
  const { scene, district, verification } = await Bun.file(join(out, 'runs', id, 'candidate.json')).json();
  const streamside = (scene.streamsideShrubPatches ?? []).reduce((sum, patch) => sum + patch.positions.length, 0);
  return {
    Trees: scene.treeInstances,
    Alders: scene.riparianAlders?.length ?? 0,
    Shrubs: scene.shrubInstances,
    'Streamside shrubs': streamside,
    'Forest-floor patches': scene.forestFloorInstances,
    'Grass tiles': scene.grassFieldTiles,
    Buildings: district.buildings,
    'Terrain triangles': scene.terrainTriangles,
    'Water bed triangles': scene.waterBed?.triangles ?? 0,
    ...(verification.shoreline ? { 'Shoreline shift (m)': verification.shoreline.maxShiftMetres } : {}),
  };
}

async function completedRun(out, id) {
  const receipt = Bun.file(join(out, 'runs', id, 'workflow.receipt.json'));
  if (!await receipt.exists()) return undefined;
  const record = await receipt.json();
  // Derive served paths from the producer registry. Older local bakes carry the same source receipts.
  const source = Object.values(record.evidence.results).find(node => node.outputs?.assets?.kind === 'r077.assets');
  const prefix = '/runs/' + id + '/';
  const dressed = Object.values(record.evidence.results).find(node => node.outputs?.candidate?.kind === 'r077.candidate');
  const products = [...assetProducts(source?.outputs.assets.sources), ...candidateProducts(dressed?.outputs.candidate)].map(product => ({
    ...product, archive: prefix + product.archive, recipe: prefix + product.recipe,
  }));
  return { status: 'succeeded', events: [], viewer: prefix + 'explore.html', receipt: prefix + 'workflow.receipt.json', offline: prefix + 'offline-district.zip', assetOutputs: products };
}
