// Invoked under the producer workspace lock. Per-individual generation reuse belongs to Asset Tooling.
import { copyFile, mkdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { command, sha256 } from './native.mjs';

const [producer, workspace, settings, destination] = process.argv.slice(2);
await mkdir(workspace, { recursive: true });
const temporary = join(workspace, 'tmp');
await mkdir(temporary, { recursive: true });
const built = JSON.parse(await command([
  'bun', join(producer, 'scripts', 'build-greyhaven-trees.ts'),
  '--simulated-only', '--growth-settings', settings, '--out', workspace,
], { cwd: producer, env: { ...process.env, TMPDIR: temporary } }, line => console.error(line)));
const archive = 'greyhaven-trees.kit.tar';
await copyFile(join(workspace, archive), join(destination, archive));
if (sha256(await readFile(join(destination, archive))) !== built.tarSha256) {
  throw new Error('Regional tree archive differs from the Asset Tooling export');
}
for (const name of ['recipe.json', 'lineage.json']) {
  await copyFile(join(workspace, name), join(destination, name));
}
