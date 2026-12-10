// Invoked under the producer workspace lock; each run receives its own outputs.
import { copyFile, mkdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { command, sha256 } from './native.mjs';

const [producer, workspace, settings, destination, script, key, ...args] = process.argv.slice(2);
await mkdir(workspace, { recursive: true });
const temporary = join(workspace, 'tmp');
await mkdir(temporary, { recursive: true });
const built = JSON.parse(await command(['bun', join(producer, 'scripts', script),
  ...args, '--growth-settings', settings, '--out', workspace],
  { cwd: producer, env: { ...process.env, TMPDIR: temporary } }, line => console.error(line)));
const archive = key + '.tar';
await copyFile(join(workspace, archive), join(destination, archive));
if (sha256(await readFile(join(destination, archive))) !== built.tarSha256) {
  throw new Error('Regional archive differs from the Asset Tooling export: ' + key);
}
for (const name of ['recipe.json', 'lineage.json']) {
  await copyFile(join(workspace, name), join(destination, name));
  JSON.parse(await readFile(join(destination, name), 'utf8'));
}
