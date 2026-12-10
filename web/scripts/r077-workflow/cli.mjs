import { existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';

const args = process.argv.slice(2);
const { values } = parseArgs({ args, strict: false, allowPositionals: true, options: {
  'procgen-studio': { type: 'string' }, 'workflow-editor': { type: 'string' },
} });
const explicit = values['procgen-studio'] ?? process.env.PROCGEN_STUDIO_ROOT;
const siblings = [resolve(import.meta.dir, '../../../../procgen-studio')];
if (values['workflow-editor']) siblings.push(resolve(values['workflow-editor'], '../procgen-studio'));
const studio = explicit ? resolve(explicit) : siblings.find(dir => existsSync(join(dir, 'src/cli.mjs')));
if (!studio) throw new Error('Set --procgen-studio DIR or PROCGEN_STUDIO_ROOT to the workbench checkout');
const { runStudio } = await import(pathToFileURL(join(studio, 'src/cli.mjs')).href);
await runStudio(args, join(import.meta.dir, 'project.mjs')).catch(error => { console.error(error.message); process.exitCode = 1; });
