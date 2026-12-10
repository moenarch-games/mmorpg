// Invoked under the producer workspace lock; each run receives its own outputs.
import { copyFile, mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { command } from './native.mjs';

const [producer, workspace, settings, destination] = process.argv.slice(2);
await mkdir(workspace, { recursive: true });
const temporary = join(workspace, 'tmp');
await mkdir(temporary, { recursive: true });
await command(['bun', join(producer, 'scripts', 'build-woodland-bushes.ts'),
  '--growth-settings', settings, '--out', workspace],
  { cwd: producer, env: { ...process.env, TMPDIR: temporary } }, line => console.error(line));
for (const name of ['woodland-bushes.kit.tar', 'recipe.json']) {
  await copyFile(join(workspace, name), join(destination, name));
}
