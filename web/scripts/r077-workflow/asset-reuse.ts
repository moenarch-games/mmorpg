import { createHash } from 'node:crypto';
import { constants, createReadStream } from 'node:fs';
import { copyFile, lstat, readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { isDeepStrictEqual } from 'node:util';

type RecordData = Record<string, unknown>;

type ReusableSource = {
  archiveSha256: string;
  manifestSha256: string;
  recipe: RecordData;
  buildArgs?: readonly string[];
};

export type AssetReuse = {
  id: string;
  assetInputs: RecordData;
  assetParameters: RecordData;
  dressParameters: RecordData;
  sources: ReadonlyMap<string, ReusableSource>;
  runRoot: string;
  products: readonly unknown[];
};

const isRecord = (value: unknown): value is RecordData =>
  typeof value === 'object' && value !== null && !Array.isArray(value);
const isDigest = (value: unknown): value is string =>
  typeof value === 'string' && /^[a-f0-9]{64}$/.test(value);

function succeededOutput(results: RecordData, port: string, kind: string) {
  const matches = [];
  for (const [nodeId, result] of Object.entries(results)) {
    if (!isRecord(result) || result.status !== 'succeeded' || !isRecord(result.outputs)) {
      continue;
    }
    const value = result.outputs[port];
    if (isRecord(value) && value.kind === kind) {
      matches.push({ nodeId, result, value });
    }
  }
  if (matches.length !== 1 || !matches[0]) {
    throw new Error('Prior R077 run must have one successful ' + port + ' stage');
  }
  return matches[0];
}

function measuredParameters(measurements: RecordData, nodeId: string): RecordData {
  const measurement = measurements[nodeId];
  if (!isRecord(measurement) || !isRecord(measurement.parameters)) {
    throw new Error('Missing measured parameters for prior R077 node ' + nodeId);
  }
  return measurement.parameters;
}

async function checkedRunFile(runRoot: string, parts: readonly string[]): Promise<string> {
  let path = runRoot;
  for (const part of parts.slice(0, -1)) {
    path = join(path, part);
    if (!(await lstat(path)).isDirectory()) {
      throw new Error('Expected regular R077 run directory: ' + path);
    }
  }
  const file = parts.at(-1);
  if (!file) {
    throw new Error('Expected an R077 run artifact name');
  }
  path = join(path, file);
  if (!(await lstat(path)).isFile()) {
    throw new Error('Expected regular R077 run artifact: ' + path);
  }
  return path;
}

export async function loadAssetReuse(out: string, id: string): Promise<AssetReuse> {
  if (!/^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/.test(id)) {
    throw new Error('Expected a prior R077 run UUID');
  }
  const runs = join(out, 'runs');
  const runRoot = join(runs, id);
  const receiptPath = await checkedRunFile(out, ['runs', id, 'workflow.receipt.json']);
  const receipt: unknown = JSON.parse(await readFile(receiptPath, 'utf8'));
  if (!isRecord(receipt) || !isRecord(receipt.evidence) || receipt.evidence.runId !== id ||
      !isRecord(receipt.evidence.results) || !isRecord(receipt.measurements) || !Array.isArray(receipt.assetOutputs)) {
    throw new Error('Invalid receipt for prior R077 run ' + id);
  }
  const { results } = receipt.evidence;
  const assets = succeededOutput(results, 'assets', 'r077.assets');
  const dress = succeededOutput(results, 'candidate', 'r077.candidate');
  const verify = succeededOutput(results, 'verified', 'r077.verified');
  if (!isRecord(dress.value.sha256) || !isDigest(dress.value.sha256['region.glb']) ||
      verify.value.candidateSha256 !== dress.value.sha256['region.glb']) {
    throw new Error('Prior R077 verification does not match the candidate: ' + id);
  }
  if (!isRecord(assets.result.inputs) || !isRecord(assets.value.sources)) {
    throw new Error('Missing asset evidence for prior R077 run ' + id);
  }
  const supportingAssets = dress.value.supportingAssets;
  if (supportingAssets !== undefined && !isRecord(supportingAssets)) {
    throw new Error('Invalid supporting asset evidence for prior R077 run ' + id);
  }
  const reusableSources = [];
  for (const [key, source] of Object.entries({ ...assets.value.sources, ...supportingAssets })) {
    if (!isRecord(source) || source.source !== 'rebuilt') {
      continue;
    }
    if (!isDigest(source.archiveSha256) || !isDigest(source.manifestSha256) || !isRecord(source.recipe)) {
      throw new Error('Incomplete archive evidence for prior R077 asset ' + key);
    }
    const buildArgs = source.buildArgs;
    if (buildArgs !== undefined && (!Array.isArray(buildArgs) || !buildArgs.every(arg => typeof arg === 'string'))) {
      throw new Error('Invalid build arguments for prior R077 asset ' + key);
    }
    reusableSources.push([key, {
      archiveSha256: source.archiveSha256, manifestSha256: source.manifestSha256, recipe: source.recipe,
      ...(buildArgs !== undefined && { buildArgs }),
    }] as const);
  }
  return {
    id,
    assetInputs: assets.result.inputs,
    assetParameters: measuredParameters(receipt.measurements, assets.nodeId),
    dressParameters: measuredParameters(receipt.measurements, dress.nodeId),
    sources: new Map(reusableSources),
    runRoot,
    products: receipt.assetOutputs,
  };
}

export async function copyReusedProduct(snapshot: AssetReuse, key: string, destination: string): Promise<ReusableSource> {
  if (!/^[a-z][a-z0-9.-]*$/.test(key)) {
    throw new Error('No reusable R077 asset: ' + key);
  }
  const source = snapshot.sources.get(key);
  const archive = key + '.tar';
  const products = snapshot.products.filter(product => isRecord(product) && product.key === key);
  const product = products[0];
  if (!source || products.length !== 1 || !isRecord(product) || product.archive !== 'assets/' + key + '/' + archive ||
      product.recipe !== 'assets/' + key + '/recipe.json' || product.sha256 !== source.archiveSha256) {
    throw new Error('Inconsistent archive receipt for prior R077 asset ' + key);
  }
  const [archivePath, recipePath] = await Promise.all([
    checkedRunFile(snapshot.runRoot, ['assets', key, archive]),
    checkedRunFile(snapshot.runRoot, ['assets', key, 'recipe.json']),
  ]);
  const archiveCopy = join(destination, archive);
  const recipeCopy = join(destination, 'recipe.json');
  await copyFile(archivePath, archiveCopy, constants.COPYFILE_EXCL);
  const hash = createHash('sha256');
  for await (const chunk of createReadStream(archiveCopy)) {
    hash.update(chunk);
  }
  if (hash.digest('hex') !== source.archiveSha256) {
    throw new Error('Prior R077 archive hash mismatch: ' + key);
  }
  await copyFile(recipePath, recipeCopy, constants.COPYFILE_EXCL);
  const recipe: unknown = JSON.parse(await readFile(recipeCopy, 'utf8'));
  if (!isDeepStrictEqual(recipe, source.recipe)) {
    throw new Error('Prior R077 recipe mismatch: ' + key);
  }
  const lineagePath = await checkedRunFile(snapshot.runRoot, ['assets', key, 'lineage.json']).catch((error: unknown) => {
    if (isRecord(error) && error.code === 'ENOENT') {
      return undefined;
    }
    throw error;
  });
  if (lineagePath) {
    await copyFile(lineagePath, join(destination, 'lineage.json'), constants.COPYFILE_EXCL);
  }
  return source;
}
