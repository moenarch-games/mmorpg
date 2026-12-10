import { readFile, readdir } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { createRequire } from 'node:module';

// The same built checkout supplies the canvas, inspector, persistence and React
// peers. Keep those authoring packages out of the shipped game client.
export async function buildAuthor(config) {
  const require = createRequire(join(config.editor, 'package.json'));
  const entry = join(import.meta.dir, 'editor.tsx');
  const bundle = await Bun.build({
    entrypoints: [entry], target: 'browser', minify: true, metafile: true,
    define: { 'process.env.NODE_ENV': JSON.stringify('production'), __dirname: JSON.stringify('/studio'), __filename: JSON.stringify('/studio/editor.js') },
    plugins: [{ name: 'regional-workbench', setup(build) {
      build.onResolve({ filter: /^@moritzbrantner\/workflow-editor\/(core|react|persistence)$/ },
        ({ path }) => ({ path: join(config.editor, 'dist', path.split('/').pop() + '.js') }));
      build.onResolve({ filter: /^(react|react-dom)(\/.*)?$/ }, ({ path }) => ({ path: require.resolve(path) }));
    } }],
  });
  const js = bundle.outputs.find(output => output.kind === 'entry-point');
  if (!bundle.success || !js) throw new Error(bundle.logs.join('\n'));
  const cssDir = join(config.editor, 'examples/workbench/dist/assets');
  const cssFiles = (await readdir(cssDir).catch(() => [])).filter(path => path.endsWith('.css')).sort();
  if (!cssFiles.length) throw new Error('Build the Workflow Editor stylesheet with bun run example:build in ' + config.editor);
  const css = (await Promise.all(cssFiles.map(name => readFile(join(cssDir, name), 'utf8')))).join('\n');
  const html = await readFile(join(import.meta.dir, 'editor.html'), 'utf8');
  const packages = new Set([config.editor]);
  for (const input of Object.keys(bundle.metafile.inputs)) {
    const path = resolve(input);
    const match = /^(.*\/node_modules\/(?:@[^/]+\/)?[^/]+)\//.exec(path);
    if (match) packages.add(match[1]);
  }
  const notices = [];
  for (const dir of [...packages].sort()) {
    const files = (await readdir(dir)).filter(name => /^(license|copying|notice)(?:$|[.-])|^thirdpartynotice/i.test(name)).sort();
    for (const name of files) notices.push(await readFile(join(dir, name), 'utf8'));
  }
  const inline = source => source.replace(/<\/script/gi, '<\\/script');
  const script = inline(await js.text());
  const licenses = inline(notices.join('\n\n'));
  return file => html.replace('<style>', () => '<style>' + css + '</style><style>')
    .replace('<!-- workflow-data -->', () => JSON.stringify(file).replaceAll('<', '\\u003c'))
    .replace('<!-- application -->', () => '<script type="module">' + script + '</script><script type="text/plain" id="third-party-licenses">' + licenses + '</script>');
}
