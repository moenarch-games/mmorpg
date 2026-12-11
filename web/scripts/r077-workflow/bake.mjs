import { mkdir, readFile, rename, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { foliageShapeSettings, readR077NodeData, r077NodeTemplates, r077StageKinds, r077ToolKinds, r077UnwiredDressTools, upgradeR077WorkflowDocument } from './catalog.ts';
import { assetProducts, candidateProducts, command, prepareAssets, prepareFloorKit, prepareSettlementProps, save, sha256, terrainWorker } from './native.mjs';
import { loadAssetReuse } from './asset-reuse.ts';

export const maxDocumentBytes = 256 * 1024;
const templates = new Map(r077NodeTemplates.map(template => [template.kind, template]));

export async function loadWorkflowTools(config) {
  const load = (repo, name) => import(pathToFileURL(join(repo, 'dist', name + '.js')).href);
  const [persistence, compiler, core, runtime] = await Promise.all([load(config.editor, 'persistence'),
    load(config.editor, 'compiler'), load(config.editor, 'core'), load(config.runner, 'index')]);
  return { ...persistence, ...compiler, ...runtime, analyzeWorkflowEditorPortTypes: core.analyzeWorkflowEditorPortTypes };
}

export function compileDocument(text, tools) {
  if (Buffer.byteLength(text) > maxDocumentBytes) throw new Error('Regional workflow exceeds 256 KiB');
  const file = tools.parseWorkflowEditorDocumentFile(text);
  const document = upgradeR077WorkflowDocument(tools.restoreWorkflowEditorDocumentFile(file).document);
  if (document.nodes.length > 64 || document.edges.length > 128) throw new Error('Regional workflow is too large');
  const nodes = new Map();
  for (const node of document.nodes) {
    const template = templates.get(node.kind);
    if (!template || node.workflowRef || node.composition) throw new Error('Unsupported regional node: ' + node.kind);
    if (nodes.has(node.id) || !node.id || Object.hasOwn(Object.prototype, node.id)) throw new Error('Invalid or duplicate node id');
    nodes.set(node.id, node);
    for (const side of ['inputs', 'outputs']) {
      const expected = template[side] ?? [];
      if (node[side].length !== expected.length || new Set(node[side].map(port => port.id)).size !== expected.length) throw new Error('Invalid ports on ' + node.label);
      for (const port of node[side]) {
        const original = expected.find(p => p.id === port.id);
        if (!original || !isDeepStrictEqual(original.type, port.type) || !isDeepStrictEqual(original.cardinality, port.cardinality)
            || Boolean(original.optional) !== Boolean(port.optional) || port.defaultValue !== undefined) {
          throw new Error('Invalid port on ' + node.label + ': ' + port.id);
        }
      }
    }
  }
  for (const kind of r077StageKinds) {
    if (document.nodes.filter(n => n.kind === kind).length !== 1) throw new Error('A single region needs one ' + templates.get(kind).label + ' stage');
  }
  const incompatible = tools.analyzeWorkflowEditorPortTypes(document).find(item => item.type === 'incompatible-port-type');
  if (incompatible) throw new Error('Incompatible workflow connection: ' + incompatible.message);
  const graph = tools.compileWorkflowEditorDocument(document);
  for (const node of document.nodes) {
    const parameters = {};
    for (const input of node.inputs) {
      const links = document.edges.filter(edge => edge.targetNodeId === node.id && edge.targetPortId === input.id);
      if (links.length > 1 || (!input.optional && !links.length)) throw new Error('Connect exactly one source to ' + node.label + ' / ' + input.label);
      if (links.length && input.type.kind === 'number') {
        const source = nodes.get(links[0].sourceNodeId);
        if (source?.kind !== 'r077.number') throw new Error('Connect a number to ' + input.label);
        parameters[input.id] = readR077NodeData(source.kind, source.data).value;
      }
    }
    const resolved = readR077NodeData(node.kind, node.data ?? {}, parameters);
    if (node.kind === 'r077.hamlet' && (!resolved.hamletSize || !resolved.furnishHouses) &&
        document.edges.some(edge => edge.targetNodeId === node.id && edge.targetPortId === 'furniture')) {
      throw new Error('A cottage table needs at least one furnished hamlet house');
    }
    if (node.kind === 'r077.garden') {
      const feed = document.edges.find(edge => edge.targetNodeId === node.id && edge.targetPortId === 'hamlet');
      const hamlet = nodes.get(feed?.sourceNodeId);
      if (hamlet?.kind !== 'r077.hamlet') throw new Error('Connect a hamlet plan to the kitchen garden');
      if (resolved.bedPairs && !readR077NodeData(hamlet.kind, hamlet.data ?? {}).hamletSize) {
        throw new Error('A kitchen garden needs at least one hamlet house');
      }
    }
  }
  return { file: { ...file, document }, graph };
}

export async function bake(config, tools, author, { file, graph }, id, onEvent = () => {}) {
  const reuse = config.reuseAssetsFrom ? await loadAssetReuse(config.out, config.reuseAssetsFrom) : undefined;
  const stage = join(config.out, '.building-' + id);
  const output = join(config.out, 'runs', id);
  await mkdir(join(config.out, 'runs'), { recursive: true });
  await mkdir(stage);
  let worker;
  let publicRoot;
  let products = [];
  const measurements = {};
  const runner = tools.createWorkflowRunner();
  const revisions = {};
  for (const [name, dir] of Object.entries({ mmorpg: config.repo, procgenStudio: config.studio, assetTooling: config.assets,
    workflowEditor: config.editor, workflowRunner: config.runner })) {
    // Collected for inspection, not used as a substitute for artifact hashes.
    const git = (...args) => command(['git', '-C', dir, ...args]);
    try {
      revisions[name] = { revision: await git('rev-parse', 'HEAD'),
        dirty: Boolean(await git('status', '--porcelain', '--untracked-files=normal')) };
    } catch { revisions[name] = { revision: null }; }
  }
  const request = { runId: id, workflow: graph, input: { revisions } };
  try {
    for (const kind of templates.keys()) {
      runner.registerExecutor(kind, async ({ node, inputs }) => {
        const data = readR077NodeData(kind, node.data ?? {}, inputs);
        let parameters = data;
        const start = performance.now();
        onEvent(node.label);
        let port, value;
        if (kind === 'r077.number') {
          port = 'value'; value = data.value;
        } else if (kind === 'r077.garden') {
          port = 'hamlet';
          value = { ...inputs.hamlet, ...(data.bedPairs > 0 && { gardenBeds: 2 * data.bedPairs, gardenCropSeed: data.cropSeed }) };
        } else if (kind === 'r077.hamlet') {
          port = 'hamlet';
          value = { kind, ...data, ...(inputs.furniture && { cottageTable: readR077NodeData('r077.furniture', inputs.furniture.settings) }) };
        } else if (kind === 'r077.furniture') {
          port = 'furniture'; value = { kind, settings: data };
        } else if (kind === 'r077.growth') {
          port = 'growth';
          const crownShape = {};
          const foliageShape = {};
          for (const [piece, input] of [['oak', inputs.oakCrown], ['beech', inputs.beechCrown]]) {
            if (input) crownShape[piece] = input.settings;
          }
          for (const [piece, input] of [['oak', inputs.oakFoliage], ['beech', inputs.beechFoliage]]) {
            if (input) foliageShape[piece] = input.settings;
          }
          value = { kind, ...data, ...(Object.keys(crownShape).length && { crownShape }),
            ...(Object.keys(foliageShape).length && { foliageShape }) };
        } else if (kind === 'r077.crown') {
          port = 'crown';
          value = { kind, settings: { 'Crown starts at': data.startsAt, 'Crown shift X': data.shiftX,
            'Crown shift Y': data.shiftY, 'Crown width': data.width } };
        } else if (kind === 'r077.foliage') {
          port = 'foliage';
          value = { kind, settings: foliageShapeSettings(data) };
        } else if ([...r077ToolKinds, 'r077.shrubGrowth'].includes(kind)) {
          port = kind.slice('r077.'.length);
          value = { kind, ...data };
        } else if (kind === 'r077.terrain') {
          worker = terrainWorker(config, stage);
          port = 'terrain'; value = { kind, ...await worker.stage({ kind: 'terrain', ...data }) };
        } else if (kind === 'r077.assets') {
          const prepared = await prepareAssets(config, stage, data, onEvent, inputs.growth, inputs.shrubGrowth, reuse);
          publicRoot = prepared.publicRoot;
          products = assetProducts(prepared.sources);
          port = 'assets'; value = { kind, sources: prepared.sources, products };
        } else if (kind === 'r077.dress') {
          if (!worker || !publicRoot || inputs.terrain.kind !== 'r077.terrain' || inputs.assets.kind !== 'r077.assets') {
            throw new Error('Dressing requires the prepared terrain and assets');
          }
          parameters = { ...r077UnwiredDressTools, ...data, grownTrees: Boolean(inputs.assets.sources['greyhaven-trees.kit']), grownShrubs: Boolean(inputs.assets.sources['woodland-bushes.kit']), fencedYards: true, includeTower: true, includeHut: true };
          for (const toolKind of r077ToolKinds) {
            const input = toolKind.slice('r077.'.length);
            if (inputs[input]) {
              const { kind: planKind, gardenBeds, gardenCropSeed, cottageTable, ...settings } = inputs[input];
              if (gardenBeds) Object.assign(parameters, { kitchenGarden: true, gardenBeds, gardenCropSeed });
              if (cottageTable) Object.assign(parameters, { cottageTable });
              const plan = readR077NodeData(planKind, settings);
              if (planKind !== 'r077.hayMeadow' || plan.hayMeadow) {
                Object.assign(parameters, plan);
              }
            }
          }
          let supportingAssets;
          if (parameters.hamletSize > 0 && parameters.houseFloor === 'planks') {
            const floors = await prepareFloorKit(config, stage, publicRoot, onEvent, reuse);
            publicRoot = floors.publicRoot;
            supportingAssets = floors.sources;
          }
          const furnishHouses = parameters.hamletSize > 0 && parameters.furnishHouses;
          parameters.houseHearth = furnishHouses && parameters.houseHearth;
          const weave = parameters.hamletSize > 0 && parameters.workroomUse === 'weaving';
          if (parameters.kitchenGarden || parameters.hayMeadow || furnishHouses || weave) {
            const props = await prepareSettlementProps(config, stage, publicRoot, onEvent, { ...parameters, furnishHouses, weave }, reuse);
            publicRoot = props.publicRoot;
            supportingAssets = { ...supportingAssets, ...props.sources };
            if (parameters.kitchenGarden) parameters.gardenBedSource = 'rebuilt';
            if (parameters.hayMeadow) parameters.haystackSource = 'rebuilt';
          }
          port = 'candidate'; value = { kind: 'r077.candidate', ...(supportingAssets && { supportingAssets }), ...await worker.stage({ kind: 'dress', public: publicRoot, ...parameters }) };
          products = [...products, ...candidateProducts(value)];
        } else if (kind === 'r077.verify') {
          const checks = await command(['uv', 'run', config.checker, stage, '--public', publicRoot, '--asset-tooling', config.assets], { cwd: config.repo });
          port = 'verified'; value = { kind: 'r077.verified', checks, candidateSha256: inputs.candidate.sha256['region.glb'] };
        } else {
          await command(['bun', config.viewer, stage, '--public', publicRoot, '--workflow', '--shingle-variation', String(data.shingleVariation)], { cwd: config.repo });
          port = 'viewer'; value = { kind, file: 'explore.html', sha256: sha256(await readFile(join(stage, 'explore.html'))) };
        }
        measurements[node.id] = { parameters, elapsedMs: Math.round(performance.now() - start) };
        return { outputs: { [port]: value } };
      });
    }
    const result = await runner.dispatch(request);
    if (result.status !== 'succeeded') throw new Error(result.error?.message ?? JSON.stringify(result.error ?? result.status));
    const evidence = tools.createWorkflowRunEvidence(request, result);
    if (!graph.nodes.filter(n => n.kind === 'r077.viewer').every(n => evidence.results[n.id]?.status === 'succeeded')) {
      throw new Error('The saved workflow did not produce the region viewer');
    }
    await save(join(stage, 'workflow.json'), file);
    await save(join(stage, 'workflow.receipt.json'), { evidence, measurements, revisions, assetOutputs: products,
      ...(reuse && { reuseAssetsFrom: reuse.id }), documentSha256: sha256(await readFile(join(stage, 'workflow.json'))) });
    await Bun.write(join(stage, 'workflow.html'), author(file));
    await worker?.close();
    worker = undefined;
    await rename(stage, output);
    return output;
  } finally {
    await worker?.close();
    await rm(stage, { recursive: true, force: true });
  }
}
