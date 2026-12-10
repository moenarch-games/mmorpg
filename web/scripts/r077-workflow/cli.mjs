import { parseArgs } from 'node:util';
import { mkdir, readFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { assetProducts, houseProducts } from './native.mjs';
import { offlineDistrict } from './offline.mjs';
import { buildAuthor } from './author.mjs';
import { bake, compileDocument, loadWorkflowTools, maxDocumentBytes } from './bake.mjs';

const usage = 'bun web/scripts/r077-workflow/cli.mjs <studio|bake|editor> [--workflow FILE] [--out DIR] [--public DIR] [--asset-tooling DIR] [--workflow-editor DIR] [--workflow-runner DIR] [--port NUMBER]';
const errorText = error => error instanceof Error ? error.message : String(error);

async function main() {
  const [action, ...args] = process.argv.slice(2);
  if (!action || action === '--help') { console.log(usage); return; }
  if (!['studio', 'bake', 'editor'].includes(action)) throw new Error(usage);
  const { values } = parseArgs({ args, options: Object.fromEntries(
    ['workflow', 'out', 'public', 'asset-tooling', 'workflow-editor', 'workflow-runner', 'port'].map(key => [key, { type: 'string' }])) });
  const repo = resolve(import.meta.dir, '../../..');
  const authoring = join(repo, 'content/world/authoring');
  const config = {
    repo, atlas: join(authoring, 'atlas.py'), checker: join(authoring, 'check_r077_district.py'),
    viewer: join(repo, 'web/scripts/r077-review/build.ts'), public: resolve(values.public ?? join(repo, 'web/public')),
    assets: resolve(values['asset-tooling'] ?? join(repo, '../asset-tooling')),
    editor: resolve(values['workflow-editor'] ?? join(repo, '../workflow-editor')),
    runner: resolve(values['workflow-runner'] ?? join(repo, '../workflow-runner')),
    out: resolve(values.out ?? join(repo, 'artifacts/r077-studio')),
  };
  if (config.out === join(repo, 'content') || config.out.startsWith(join(repo, 'content') + '/')) {
    throw new Error('Choose an output directory outside game content');
  }
  const text = await readFile(values.workflow ?? join(authoring, 'r077.workflow.json'), 'utf8');
  const [tools, author] = await Promise.all([loadWorkflowTools(config), buildAuthor(config)]);
  const compiled = compileDocument(text, tools);
  const { file } = compiled;
  if (action === 'editor') {
    await mkdir(config.out, { recursive: true });
    const target = join(config.out, 'workflow.html');
    await Bun.write(target, author(file));
    console.log(target);
  } else if (action === 'bake') {
    console.log(await bake(config, tools, author, compiled, crypto.randomUUID(), line => console.error(line)));
  } else {
    const port = Number(values.port ?? 4777);
    if (!Number.isInteger(port) || port < 0 || port > 65535) throw new Error('Invalid local studio port');
    serve(config, tools, author, file, port);
  }
}

async function completedRun(out, id) {
  const receipt = Bun.file(join(out, 'runs', id, 'workflow.receipt.json'));
  if (!await receipt.exists()) return undefined;
  const record = await receipt.json();
  // Derive served paths from the producer registry. Older local bakes carry the same source receipts.
  const source = Object.values(record.evidence.results).find(node => node.outputs?.assets?.kind === 'r077.assets');
  const prefix = '/runs/' + id + '/';
  const dressed = Object.values(record.evidence.results).find(node => node.outputs?.candidate?.kind === 'r077.candidate');
  const products = [...assetProducts(source?.outputs.assets.sources), ...houseProducts(dressed?.outputs.candidate.houseOutputs)].map(product => ({
    ...product, archive: prefix + product.archive, recipe: prefix + product.recipe,
  }));
  return { status: 'succeeded', events: [], viewer: prefix + 'explore.html', receipt: prefix + 'workflow.receipt.json', offline: prefix + 'offline-district.zip', assetOutputs: products };
}

function serve(config, tools, author, initial, port) {
  const jobs = new Map();
  let active = false;
  const json = (value, status = 200) => Response.json(value, { status, headers: { 'Cache-Control': 'no-store' } });
  const html = value => new Response(value, { headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' } });
  const server = Bun.serve({ hostname: '127.0.0.1', port, maxRequestBodySize: maxDocumentBytes, async fetch(req) {
    const url = new URL(req.url);
    if (url.host !== server.url.host) return json({ error: 'Use the local studio address' }, 403);
    try {
      if (req.method === 'GET' && url.pathname === '/') return Response.redirect(new URL('/studio', server.url));
      if (req.method === 'GET' && url.pathname === '/studio') {
        const run = url.searchParams.get('run');
        const file = run && /^[\da-f-]{36}$/.test(run)
          ? JSON.parse(await readFile(join(config.out, 'runs', run, 'workflow.json'), 'utf8')) : initial;
        return html(author(file));
      }
      if (req.method === 'POST' && url.pathname === '/api/runs') {
        if (req.headers.get('Origin') && req.headers.get('Origin') !== url.origin) return json({ error: 'Foreign origin' }, 403);
        if (req.headers.get('Content-Type')?.split(';')[0] !== 'application/json') return json({ error: 'Expected JSON' }, 415);
        if (active) return json({ error: 'A regional bake is already running' }, 409);
        const text = await req.text();
        const compiled = compileDocument(text, tools);
        // A second request can finish reading its body while the first starts.
        if (active) return json({ error: 'A regional bake is already running' }, 409);
        active = true;
        const id = crypto.randomUUID();
        const job = { status: 'running', events: [] };
        jobs.set(id, job);
        if (jobs.size > 64) jobs.delete(jobs.keys().next().value);
        void bake(config, tools, author, compiled, id, label => job.events.push(label)).then(async () => {
          Object.assign(job, await completedRun(config.out, id), { events: job.events });
        }).catch(error => Object.assign(job, { status: 'failed', error: errorText(error) })).finally(() => { active = false; });
        return json({ id }, 202);
      }
      const poll = /^\/api\/runs\/([\da-f-]{36})$/.exec(url.pathname);
      if (req.method === 'GET' && poll) {
        const job = jobs.get(poll[1]) ?? await completedRun(config.out, poll[1]);
        return job ? json(job) : json({ error: 'Unknown run' }, 404);
      }
      const offline = /^\/runs\/([\da-f-]{36})\/offline-district\.zip$/.exec(url.pathname);
      if (req.method === 'GET' && offline) {
        const run = await completedRun(config.out, offline[1]);
        if (!run) return json({ error: 'Unknown run' }, 404);
        const archive = await offlineDistrict(config.out, offline[1], run.assetOutputs);
        return new Response(Bun.file(archive), { headers: {
          'Content-Type': 'application/zip',
          'Content-Disposition': 'attachment; filename="r077-offline-district.zip"',
        } });
      }
      const product = /^\/runs\/([\da-f-]{36})\/(?:assets\/|house-0[1-3]\.(?:glb|recipe\.json)$)/.exec(url.pathname);
      if (req.method === 'GET' && product) {
        const run = await completedRun(config.out, product[1]);
        const found = run?.assetOutputs.find(item => [item.archive, item.recipe].includes(url.pathname));
        if (found) {
          const relative = url.pathname.slice(('/runs/' + product[1] + '/').length);
          const file = Bun.file(join(config.out, 'runs', product[1], relative));
          if (await file.exists()) return new Response(file, { headers: {
            'Content-Disposition': 'attachment; filename="' + relative.split('/').at(-1).replace(/^recipe\.json$/, found.key + '.recipe.json') + '"',
          } });
        }
        return json({ error: 'Unknown asset product' }, 404);
      }
      const asset = /^\/runs\/([\da-f-]{36})\/(explore\.html|workflow\.html|workflow\.json|workflow\.receipt\.json)$/.exec(url.pathname);
      if (req.method === 'GET' && asset) {
        if (asset[2] === 'workflow.html') return Response.redirect(new URL('/studio?run=' + asset[1], server.url));
        const file = Bun.file(join(config.out, 'runs', asset[1], asset[2]));
        if (await file.exists()) return new Response(file);
      }
      return json({ error: 'Not found' }, 404);
    } catch (error) { return json({ error: errorText(error) }, 400); }
  } });
  console.log(new URL('/studio', server.url).href);
}

main().catch(error => { console.error(errorText(error)); process.exitCode = 1; });
