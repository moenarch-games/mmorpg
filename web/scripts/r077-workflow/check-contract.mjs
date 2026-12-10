import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { compileDocument, loadWorkflowTools } from './bake.mjs';

const repo = resolve(import.meta.dir, '../../..');
const [editor = resolve(repo, '../workflow-editor'), runner = resolve(repo, '../workflow-runner')] = process.argv.slice(2);
const tools = await loadWorkflowTools({ editor: resolve(editor), runner: resolve(runner) });
const fixture = JSON.parse(await readFile(resolve(repo, 'content/world/authoring/r077.workflow.json'), 'utf8'));

function compileWith(edit) {
  const file = structuredClone(fixture);
  edit(file.document);
  return compileDocument(JSON.stringify(file), tools);
}

assert.equal(compileWith(() => {}).graph.nodes.length, fixture.document.nodes.length);
assert.throws(() => compileWith(doc => { doc.edges = doc.edges.filter(edge => edge.id !== 'verified-to-viewer'); }), /connect/i);
assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.id === 'relief').data.value = 3; }), /Relief amplitude/);
assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.id === 'assets').data.grassTallHeightScale = 1.1; }), /meadow recipe/);
assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.id === 'assets').inputs[0].optional = false; }), /Invalid port/);
assert.throws(() => compileWith(doc => { const { inputs } = doc.nodes.find(node => node.id === 'dress'); inputs[0] = inputs[1]; }), /port/i);
assert.throws(() => compileWith(doc => { doc.nodes.push({ ...doc.nodes.find(node => node.id === 'terrain'), id: 'terrain-copy' }); }), /single region/);
const legacy = compileWith(doc => {
  const optional = new Set(['hamlet', 'woodland', 'groundcover']);
  doc.nodes = doc.nodes.filter(node => !optional.has(node.id));
  doc.edges = doc.edges.filter(edge => !optional.has(edge.targetPortId));
  const dress = doc.nodes.find(node => node.kind === 'r077.dress');
  dress.inputs = dress.inputs.filter(port => !optional.has(port.id));
});
assert.ok(!legacy.graph.nodes.some(node => node.kind === 'r077.hamlet'));
assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.kind === 'r077.woodland').data.woodlandDensity = 151; }), /Woodland density/);
assert.throws(() => compileWith(doc => {
  const edge = doc.edges.find(edge => edge.targetPortId === 'groundcover');
  edge.sourceNodeId = 'relief';
  edge.sourcePortId = 'value';
}), /Incompatible workflow connection/);
console.log('Compiled current and legacy regional graphs and rejected eight invalid variants before execution.');
