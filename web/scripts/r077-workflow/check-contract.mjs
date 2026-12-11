import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { createR077WorkflowDocument, foliageShapeSettings, readR077NodeData, r077NodeTemplates, r077UnwiredDressTools } from './catalog.ts';
import { compileDocument, loadWorkflowTools } from './bake.mjs';
import { assetProducts, candidateProducts } from './native.mjs';

const repo = resolve(import.meta.dir, '../../..');
const [editor = resolve(repo, '../workflow-editor'), runner = resolve(repo, '../workflow-runner')] = process.argv.slice(2);
const tools = await loadWorkflowTools({ editor: resolve(editor), runner: resolve(runner) });
const fixture = JSON.parse(await readFile(resolve(repo, 'content/world/authoring/r077.workflow.json'), 'utf8'));

function compileWith(edit) {
  const file = structuredClone(fixture);
  edit(file.document);
  return compileDocument(JSON.stringify(file), tools);
}

const woodland = fixture.document.nodes.find(node => node.kind === 'r077.woodland');
const { settlementTreeBudget, standVariation, alderCover, streamsideShrubShare, ...oldWoodland } = woodland.data;
const growth = fixture.document.nodes.find(node => node.kind === 'r077.growth');
const stock = createR077WorkflowDocument();
delete oldWoodland.grownWoodlandCover;
assert.ok(settlementTreeBudget > 0);
assert.equal(standVariation, 100);
assert.equal(stock.nodes.find(node => node.kind === 'r077.woodland').data.standVariation, 100);
assert.equal(alderCover, 100);
assert.equal(stock.nodes.find(node => node.kind === 'r077.woodland').data.alderCover, 100);
assert.equal(growth.data.includeAlders, true);
assert.equal(stock.nodes.find(node => node.kind === 'r077.growth').data.includeAlders, true);
assert.equal(r077UnwiredDressTools.alderCover, 0);
assert.equal(readR077NodeData(woodland.kind, oldWoodland).alderCover, 0);
assert.equal(readR077NodeData(growth.kind, {}).includeAlders, false);
assert.throws(() => readR077NodeData(growth.kind, { includeAlders: 'true' }), /Include alders/);
const customAlders = compileWith(doc => { doc.nodes.find(node => node.id === 'woodland').data.alderCover = 75; });
assert.equal(customAlders.graph.nodes.find(node => node.kind === 'r077.woodland').data.alderCover, 75);
for (const value of [-1, 0.5, 101, '80']) {
  assert.throws(() => readR077NodeData(woodland.kind, { ...oldWoodland, alderCover: value }), /Streamside alder cover/);
}
assert.equal(streamsideShrubShare, 40);
assert.equal(stock.nodes.find(node => node.kind === 'r077.woodland').data.streamsideShrubShare, 40);
assert.equal(r077NodeTemplates.find(node => node.kind === 'r077.woodland').data.streamsideShrubShare, 0);
assert.equal(r077UnwiredDressTools.streamsideShrubShare, 0);
const beforeStreamsideShrubs = compileWith(doc => { delete doc.nodes.find(node => node.id === 'woodland').data.streamsideShrubShare; });
const legacyWoodland = beforeStreamsideShrubs.graph.nodes.find(node => node.kind === 'r077.woodland');
assert.equal(readR077NodeData(legacyWoodland.kind, legacyWoodland.data).streamsideShrubShare, 0);
for (const value of [0, 40, 100]) {
  const withStreamsideShrubs = compileWith(doc => { doc.nodes.find(node => node.id === 'woodland').data.streamsideShrubShare = value; });
  assert.equal(withStreamsideShrubs.graph.nodes.find(node => node.kind === 'r077.woodland').data.streamsideShrubShare, value);
}
for (const value of [-1, 0.5, 101, '80']) {
  assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.id === 'woodland').data.streamsideShrubShare = value; }), /Streamside shrub share/);
}
assert.equal(r077UnwiredDressTools.standVariation, 0);
assert.equal(readR077NodeData(woodland.kind, oldWoodland).standVariation, 0);
const withStandVariation = compileWith(doc => { doc.nodes.find(node => node.id === 'woodland').data.standVariation = 65; });
const compiledWoodland = withStandVariation.graph.nodes.find(node => node.kind === 'r077.woodland');
assert.equal(compiledWoodland.data.standVariation, 65);
assert.equal(compiledWoodland.data.woodlandDensity, woodland.data.woodlandDensity);
assert.equal(withStandVariation.file.document.nodes.find(node => node.id === 'woodland').data.standVariation, 65);
for (const value of [-1, 0.5, 101, '80']) {
  assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.id === 'woodland').data.standVariation = value; }), /Woodland stand variation/);
}
assert.equal(readR077NodeData(woodland.kind, oldWoodland).settlementTreeBudget, 0);
assert.equal(readR077NodeData(woodland.kind, oldWoodland).coniferDetailBudget, 0);
assert.equal(readR077NodeData(woodland.kind, { ...oldWoodland, coniferDetailBudget: 32 }).coniferDetailBudget, 32);
assert.throws(() => readR077NodeData(woodland.kind, { ...oldWoodland, coniferDetailBudget: 65 }), /Detailed conifers near routes/);
assert.equal(readR077NodeData(woodland.kind, oldWoodland).broadleafDetailBudget, 0);
assert.equal(readR077NodeData(woodland.kind, { ...oldWoodland, broadleafDetailBudget: 128 }).broadleafDetailBudget, 128);
assert.throws(() => readR077NodeData(woodland.kind, { ...oldWoodland, broadleafDetailBudget: 193 }), /Detailed broadleaves near routes/);
assert.equal(readR077NodeData(woodland.kind, oldWoodland).grownWoodlandCover, 0);
assert.equal(readR077NodeData(woodland.kind, { ...oldWoodland, grownWoodlandCover: 100 }).grownWoodlandCover, 100);
for (const value of [-1, 0.5, 101, '80']) {
  assert.throws(() => readR077NodeData(woodland.kind, { ...oldWoodland, grownWoodlandCover: value }), /Grown woodland cover/);
}
const withGrownWoodland = compileWith(doc => { doc.nodes.find(node => node.kind === 'r077.woodland').data.grownWoodlandCover = 75; });
assert.equal(withGrownWoodland.graph.nodes.find(node => node.kind === 'r077.woodland').data.grownWoodlandCover, 75);
assert.equal(readR077NodeData(woodland.kind, oldWoodland).oldGrowthDetailReach, 0);
assert.equal(readR077NodeData('r077.assets', {}).oldGrowthKit, 'published');
assert.equal(readR077NodeData('r077.assets', { oldGrowthKit: 'rebuild' }).oldGrowthKit, 'rebuild');
assert.throws(() => readR077NodeData('r077.assets', { oldGrowthKit: 'missing' }), /old-growth kit source/);
assert.equal(readR077NodeData(woodland.kind, { ...oldWoodland, oldGrowthDetailReach: 800 }).oldGrowthDetailReach, 800);
assert.throws(() => readR077NodeData(woodland.kind, { ...oldWoodland, oldGrowthDetailReach: 1001 }), /Leafy old-growth reach/);
assert.equal(readR077NodeData(woodland.kind, oldWoodland).forestFloorBudget, 0);
assert.equal(readR077NodeData(woodland.kind, { ...oldWoodland, forestFloorBudget: 1200 }).forestFloorBudget, 1200);
assert.throws(() => readR077NodeData(woodland.kind, { ...oldWoodland, forestFloorBudget: 2401 }), /Forest-floor patch budget/);
for (const value of [-1, 0.5, 17]) {
  assert.throws(() => readR077NodeData(woodland.kind, { ...oldWoodland, settlementTreeBudget: value }), /Grown trees per occupied place/);
}
assert.equal(readR077NodeData('r077.garden', {}).bedPairs, 2);
assert.throws(() => readR077NodeData('r077.garden', { bedPairs: 1.5 }), /Bed pairs/);
assert.throws(() => readR077NodeData('r077.garden', { cropSeed: -1 }), /Crop seed/);
assert.equal(readR077NodeData('r077.garden', {}, { cropSeed: 11 }).cropSeed, 11);
const beforeCropSeed = compileWith(doc => {
  const garden = doc.nodes.find(node => node.kind === 'r077.garden');
  garden.inputs = garden.inputs.filter(port => port.id !== 'cropSeed');
  delete garden.data.cropSeed;
});
const restoredGarden = beforeCropSeed.file.document.nodes.find(node => node.kind === 'r077.garden');
assert.ok(restoredGarden.inputs.some(port => port.id === 'cropSeed' && port.optional));
assert.equal(readR077NodeData(restoredGarden.kind, restoredGarden.data).cropSeed, 1402);
assert.throws(() => compileWith(doc => { doc.nodes.find(n => n.id === 'hamlet').data.hamletSize = 0; }), /at least one hamlet house/);
assert.equal(compileWith(() => {}).graph.nodes.length, fixture.document.nodes.length);
assert.deepEqual(readR077NodeData('r077.hayMeadow', {}), { hayMeadow: true, haystacks: 3, meadowSize: 1, mownPercent: 40 });
assert.deepEqual(readR077NodeData('r077.hayMeadow', { hayMeadow: false }, { haystacks: 5, meadowSize: 1.4, mownPercent: 0 }),
  { hayMeadow: false, haystacks: 5, meadowSize: 1.4, mownPercent: 0 });
assert.throws(() => readR077NodeData('r077.hayMeadow', { haystacks: 2.5 }), /Haystacks/);
assert.throws(() => readR077NodeData('r077.hayMeadow', { meadowSize: 0.7 }), /Meadow size scale/);
assert.throws(() => readR077NodeData('r077.hayMeadow', { hayMeadow: 'false' }), /Include hay meadow/);
assert.throws(() => readR077NodeData('r077.hayMeadow', { mownPercent: 101 }), /Mown area/);
assert.equal(readR077NodeData('r077.hayMeadow', { mownPercent: 100 }).mownPercent, 100);
const beforeMownArea = compileWith(doc => {
  const meadow = doc.nodes.find(node => node.kind === 'r077.hayMeadow');
  meadow.inputs = meadow.inputs.filter(port => port.id !== 'mownPercent');
  delete meadow.data.mownPercent;
});
const restoredMeadow = beforeMownArea.file.document.nodes.find(node => node.kind === 'r077.hayMeadow');
assert.ok(restoredMeadow.inputs.some(port => port.id === 'mownPercent' && port.optional));
assert.equal(readR077NodeData(restoredMeadow.kind, restoredMeadow.data).mownPercent, 40);
assert.throws(() => compileWith(doc => {
  doc.edges.push({ id: 'mown-area-number', sourceNodeId: 'meadow', sourcePortId: 'value',
    targetNodeId: 'hay-meadow', targetPortId: 'mownPercent' });
}), /Mown area/);
const beforeHayMeadow = compileWith(doc => {
  doc.nodes = doc.nodes.filter(node => node.kind !== 'r077.hayMeadow');
  doc.edges = doc.edges.filter(edge => edge.id !== 'hay-meadow-to-dress');
  const dress = doc.nodes.find(node => node.id === 'dress');
  dress.inputs = dress.inputs.filter(port => port.id !== 'hayMeadow');
});
assert.ok(beforeHayMeadow.file.document.nodes.find(node => node.id === 'dress').inputs
  .some(port => port.id === 'hayMeadow' && port.optional));
assert.ok(!beforeHayMeadow.graph.nodes.some(node => node.kind === 'r077.hayMeadow'));
assert.ok(!beforeHayMeadow.graph.edges.some(edge => edge.id === 'hay-meadow-to-dress'));
assert.throws(() => readR077NodeData('r077.growth', { branchAngleMultiplier: 9 }), /Branch angle/);
assert.deepEqual(readR077NodeData('r077.crown', { shiftX: 2.7, width: 0.9 }), {
  startsAt: 0.18, shiftX: 2.7, shiftY: 0, width: 0.9,
});
assert.throws(() => readR077NodeData('r077.crown', { width: 0 }), /Crown width scale/);
const crownGraph = compileWith(doc => {
  const growth = doc.nodes.find(node => node.kind === 'r077.growth');
  const template = r077NodeTemplates.find(node => node.kind === 'r077.crown');
  doc.nodes.push({ id: 'ridge-oak', kind: template.kind, label: template.label, x: 0, y: 0,
    data: { shiftX: 2.7, width: 0.9 }, inputs: [], outputs: template.outputs });
  doc.edges.push({ id: 'ridge-oak-growth', sourceNodeId: 'ridge-oak', sourcePortId: 'crown',
    targetNodeId: growth.id, targetPortId: 'oakCrown' });
});
assert.ok(crownGraph.graph.edges.some(edge => edge.id === 'ridge-oak-growth'));
assert.deepEqual(foliageShapeSettings(readR077NodeData('r077.foliage', {})), {
  'Cluster spread': 1, 'Spread variation': 0, 'Foliage density': 1, 'Leaf droop': 0, 'Droop variation': 0,
});
const exposedFoliage = {
  clusterSpread: 3, spreadVariation: 0.9, foliageDensity: 0.25, leafDroop: -90, droopVariation: 90,
};
assert.deepEqual(foliageShapeSettings(readR077NodeData('r077.foliage', exposedFoliage)), {
  'Cluster spread': 3, 'Spread variation': 0.9, 'Foliage density': 0.25,
  'Leaf droop': -Math.PI / 2, 'Droop variation': Math.PI / 2,
});
for (const [setting, value] of [
  ['clusterSpread', 0], ['spreadVariation', 1], ['foliageDensity', 0.24], ['leafDroop', 91], ['droopVariation', -1],
]) {
  assert.throws(() => readR077NodeData('r077.foliage', { [setting]: value }), /must be a number from/);
}
const foliageGraph = compileWith(doc => {
  const template = r077NodeTemplates.find(node => node.kind === 'r077.foliage');
  for (const [id, port, data] of [['oak-leaves', 'oakFoliage', exposedFoliage], ['beech-leaves', 'beechFoliage', {}]]) {
    doc.nodes.push({ id, kind: template.kind, label: template.label, x: 0, y: 0,
      data, inputs: [], outputs: template.outputs });
    doc.edges.push({ id: id + '-growth', sourceNodeId: id, sourcePortId: 'foliage',
      targetNodeId: growth.id, targetPortId: port });
  }
});
for (const [port, label] of [['oakFoliage', 'Oak foliage'], ['beechFoliage', 'Beech foliage']]) {
  for (const doc of [stock, foliageGraph.file.document]) {
    const restoredGrowth = doc.nodes.find(node => node.kind === 'r077.growth');
    assert.ok(restoredGrowth.inputs.some(input => input.id === port && input.label === label && input.optional));
  }
  assert.ok(foliageGraph.graph.edges.some(edge => edge.targetNodeId === growth.id && edge.targetPortId === port));
}
assert.throws(() => compileWith(doc => {
  doc.edges.push({ id: 'number-to-oak-foliage', sourceNodeId: 'relief', sourcePortId: 'value',
    targetNodeId: growth.id, targetPortId: 'oakFoliage' });
}), /Incompatible workflow connection/);
assert.deepEqual(readR077NodeData('r077.shrubGrowth', {}), { seedOffset: 0, spreadMultiplier: 1 });
assert.throws(() => readR077NodeData('r077.shrubGrowth', { seedOffset: 10001 }), /seed offset/);
assert.throws(() => readR077NodeData('r077.shrubGrowth', { spreadMultiplier: 1.36 }), /Spread multiplier/);
const beforeShrubs = compileWith(doc => {
  doc.nodes = doc.nodes.filter(node => node.kind !== 'r077.shrubGrowth');
  doc.edges = doc.edges.filter(edge => edge.id !== 'shrub-growth-to-assets');
  const assets = doc.nodes.find(node => node.id === 'assets');
  assets.inputs = assets.inputs.filter(port => port.id !== 'shrubGrowth');
});
assert.ok(beforeShrubs.file.document.nodes.find(node => node.id === 'assets').inputs.some(port => port.id === 'shrubGrowth'));
assert.ok(!beforeShrubs.graph.nodes.some(node => node.kind === 'r077.shrubGrowth'));
assert.ok(!beforeShrubs.file.document.edges.some(edge => edge.targetPortId === 'shrubGrowth'));
assert.equal(compileWith(() => {}).graph.nodes.find(node => node.id === 'shrub-growth').data.spreadMultiplier, 1);
assert.throws(() => readR077NodeData('r077.hamlet', { houseForm: 'unknown' }), /house form/);
assert.equal(readR077NodeData('r077.hamlet', {}).houseFloor, 'earth');
assert.equal(readR077NodeData('r077.hamlet', { houseFloor: 'planks' }).houseFloor, 'planks');
assert.throws(() => readR077NodeData('r077.hamlet', { houseFloor: 'tiles' }), /interior floor/);
assert.equal(readR077NodeData('r077.hamlet', {}).houseFoundation, 'stock');
assert.equal(readR077NodeData('r077.hamlet', { houseFoundation: 'stepped' }).houseFoundation, 'stepped');
assert.throws(() => readR077NodeData('r077.hamlet', { houseFoundation: 'bricks' }), /house foundation/);
assert.equal(readR077NodeData('r077.hamlet', {}).furnishHouses, false);
assert.equal(readR077NodeData('r077.hamlet', { houseFloor: 'planks', furnishHouses: true }).furnishHouses, true);
assert.throws(() => readR077NodeData('r077.hamlet', { houseFloor: 'earth', furnishHouses: true }), /timber planks/);
assert.equal(readR077NodeData('r077.hamlet', { houseFloor: 'planks', furnishHouses: true }).houseHearth, false);
assert.equal(r077UnwiredDressTools.houseHearth, false);
assert.equal(stock.nodes.find(node => node.kind === 'r077.hamlet').data.houseHearth, true);
assert.equal(compileWith(() => {}).graph.nodes.find(node => node.kind === 'r077.hamlet').data.houseHearth, true);
assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.kind === 'r077.hamlet').data.houseHearth = 'true'; }), /Fit a cooking hearth/);
assert.equal(readR077NodeData('r077.hamlet', {}).furnitureSeed, 0);
assert.equal(readR077NodeData('r077.hamlet', { furnitureSeed: 8372 }).furnitureSeed, 8372);
assert.throws(() => readR077NodeData('r077.hamlet', { furnitureSeed: -1 }), /Furniture seed/);
assert.deepEqual(readR077NodeData('r077.furniture', { runner: true }, { length: 1.65 }),
  { length: 1.65, width: 0.72, seed: 1402, runner: true });
assert.throws(() => readR077NodeData('r077.furniture', { width: 0.4 }), /Table width/);
assert.throws(() => readR077NodeData('r077.furniture', { seed: 2.5 }), /Timber seed/);
assert.throws(() => readR077NodeData('r077.furniture', { runner: 'true' }), /Woven runner/);
function addTable(doc, furnishHouses) {
  const hamlet = doc.nodes.find(node => node.kind === 'r077.hamlet');
  Object.assign(hamlet.data, { furnishHouses, houseFloor: 'planks' });
  const table = r077NodeTemplates.find(node => node.kind === 'r077.furniture');
  const { kind, label, inputs, outputs, data } = table;
  doc.nodes.push({ id: 'table', kind, label, inputs, outputs, data, x: 12, y: 1200 });
  doc.edges.push({ id: 'table-to-hamlet', sourceNodeId: 'table', sourcePortId: 'furniture',
    targetNodeId: hamlet.id, targetPortId: 'furniture' });
}
const furnished = compileWith(doc => addTable(doc, true));
assert.ok(furnished.graph.edges.some(edge => edge.id === 'table-to-hamlet'));
assert.throws(() => compileWith(doc => addTable(doc, false)), /at least one furnished hamlet house/);
assert.ok(compileWith(() => {}).file.document.nodes.find(node => node.kind === 'r077.hamlet').inputs
  .some(port => port.id === 'furniture' && port.optional));
assert.equal(readR077NodeData('r077.hamlet', {}).houseEntry, 'flush');
assert.equal(readR077NodeData('r077.hamlet', { houseEntry: 'family' }).houseEntry, 'family');
assert.equal(readR077NodeData('r077.hamlet', { houseEntry: 'recessed' }).houseEntry, 'recessed');
assert.throws(() => readR077NodeData('r077.hamlet', { houseEntry: 'rear' }), /front entrance/);
assert.equal(readR077NodeData('r077.hamlet', {}).houseRoof, 'family');
assert.equal(readR077NodeData('r077.hamlet', {}).longhouseLength, '10m');
for (const length of ['8m', '12m']) {
  assert.equal(readR077NodeData('r077.hamlet', { longhouseLength: length }).longhouseLength, length);
}
assert.throws(() => readR077NodeData('r077.hamlet', { longhouseLength: '11m' }), /longhouse length/);
assert.equal(readR077NodeData('r077.hamlet', { houseRoof: 'slate' }).houseRoof, 'slate');
assert.throws(() => readR077NodeData('r077.hamlet', { houseRoof: 'metal' }), /roof covering/);
assert.equal(readR077NodeData('r077.hamlet', {}).houseAttachment, 'none');
assert.equal(readR077NodeData('r077.hamlet', { houseAttachment: 'side-porch' }).houseAttachment, 'side-porch');
assert.equal(readR077NodeData('r077.hamlet', { houseAttachment: 'side-workroom', houseFloor: 'planks' }).houseAttachment, 'side-workroom');
assert.throws(() => readR077NodeData('r077.hamlet', { houseAttachment: 'side-workroom' }), /timber planks/);
assert.throws(() => readR077NodeData('r077.hamlet', { houseAttachment: 'annex' }), /house footprint/);
assert.equal(readR077NodeData('r077.hamlet', {}).workroomUse, 'empty');
assert.equal(readR077NodeData('r077.hamlet', {
  houseAttachment: 'side-workroom', houseFloor: 'planks', workroomUse: 'weaving',
}).workroomUse, 'weaving');
assert.throws(() => readR077NodeData('r077.hamlet', { workroomUse: 'weaving' }), /enclosed side workroom/);
const withWorkroom = compileWith(doc => {
  const hamlet = doc.nodes.find(node => node.kind === 'r077.hamlet');
  hamlet.data.houseAttachment = 'side-workroom';
  hamlet.data.houseFloor = 'planks';
});
assert.equal(withWorkroom.graph.nodes.find(node => node.kind === 'r077.hamlet').data.houseAttachment, 'side-workroom');
assert.equal(readR077NodeData('r077.viewer', {}).shingleVariation, 0.6);
assert.equal(readR077NodeData('r077.viewer', { shingleVariation: 0 }).shingleVariation, 0);
assert.throws(() => readR077NodeData('r077.viewer', { shingleVariation: 1.01 }), /Shingle variation/);
const beforeGrowth = compileWith(doc => {
  doc.nodes = doc.nodes.filter(node => node.kind !== 'r077.growth');
  doc.edges = doc.edges.filter(edge => edge.id !== 'growth-to-assets');
  const assets = doc.nodes.find(node => node.id === 'assets');
  assets.inputs = assets.inputs.filter(port => port.id !== 'growth');
});
assert.ok(beforeGrowth.file.document.nodes.find(node => node.id === 'assets').inputs.some(port => port.id === 'growth'));
assert.ok(!beforeGrowth.file.document.edges.some(edge => edge.targetPortId === 'growth'));
assert.throws(() => compileWith(doc => { doc.edges = doc.edges.filter(edge => edge.id !== 'verified-to-viewer'); }), /connect/i);
assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.id === 'relief').data.value = 3; }), /Relief amplitude/);
const beforeQuarryDepth = compileWith(doc => {
  const terrain = doc.nodes.find(node => node.id === 'terrain');
  terrain.inputs = terrain.inputs.filter(port => port.id !== 'quarryCutDepth');
  delete terrain.data.quarryCutDepth;
});
assert.ok(beforeQuarryDepth.file.document.nodes.find(node => node.id === 'terrain').inputs.some(port => port.id === 'quarryCutDepth'));
assert.equal(readR077NodeData('r077.terrain', {}).quarryCutDepth, 0);
assert.equal(readR077NodeData('r077.terrain', { quarryCutDepth: 3 }, { quarryCutDepth: 5.5 }).quarryCutDepth, 5.5);
assert.throws(() => readR077NodeData('r077.terrain', { quarryCutDepth: 6.01 }), /Quarry cut depth/);
const survey = fixture.document.nodes.find(node => node.id === 'terrain');
assert.equal(survey.data.waterBedDepth, 2.4);
assert.equal(stock.nodes.find(node => node.id === 'terrain').data.waterBedDepth, 2.4);
const beforeWaterBed = compileWith(doc => {
  const terrain = doc.nodes.find(node => node.id === 'terrain');
  terrain.inputs = terrain.inputs.filter(port => port.id !== 'waterBedDepth');
  delete terrain.data.waterBedDepth;
});
const restoredSurvey = beforeWaterBed.file.document.nodes.find(node => node.id === 'terrain');
assert.ok(restoredSurvey.inputs.some(port => port.id === 'waterBedDepth' && port.optional));
assert.equal(readR077NodeData(restoredSurvey.kind, restoredSurvey.data).waterBedDepth, 0);
const connectWaterBed = (doc, value) => {
  const number = doc.nodes.find(node => node.id === 'relief');
  doc.nodes.push({ ...number, id: 'bed-depth', label: 'Bed depth', data: { value } });
  doc.edges.push({ id: 'bed-depth-to-terrain', sourceNodeId: 'bed-depth', sourcePortId: 'value',
    targetNodeId: 'terrain', targetPortId: 'waterBedDepth' });
};
const withWaterBed = compileWith(doc => connectWaterBed(doc, 1.65));
assert.ok(withWaterBed.graph.edges.some(edge => edge.id === 'bed-depth-to-terrain'));
assert.equal(readR077NodeData(survey.kind, survey.data, { waterBedDepth: 1.65 }).waterBedDepth, 1.65);
assert.throws(() => compileWith(doc => connectWaterBed(doc, 3.01)), /Water bed depth/);
assert.throws(() => readR077NodeData(survey.kind, { waterBedDepth: -0.01 }), /Water bed depth/);
assert.equal(survey.data.shorelineTrim, 10);
// Saved graphs from before the shoreline fit keep the surveyed outline.
const beforeShoreline = compileWith(doc => {
  const terrain = doc.nodes.find(node => node.id === 'terrain');
  terrain.inputs = terrain.inputs.filter(port => port.id !== 'shorelineTrim');
  delete terrain.data.shorelineTrim;
}).file.document.nodes.find(node => node.id === 'terrain');
assert.ok(beforeShoreline.inputs.some(port => port.id === 'shorelineTrim' && port.optional));
assert.equal(readR077NodeData(beforeShoreline.kind, beforeShoreline.data).shorelineTrim, 0);
assert.equal(readR077NodeData(survey.kind, survey.data, { shorelineTrim: 6.5 }).shorelineTrim, 6.5);
assert.throws(() => readR077NodeData(survey.kind, { shorelineTrim: 10.01 }), /Shoreline trim/);
assert.throws(() => readR077NodeData(survey.kind, { shorelineTrim: -0.01 }), /Shoreline trim/);
const stockTrim = stock.edges.find(edge => edge.targetNodeId === 'terrain' && edge.targetPortId === 'shorelineTrim');
assert.equal(stock.nodes.find(node => node.id === stockTrim.sourceNodeId).data.value, 10);
assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.id === 'assets').data.forestNormalScale = 1.1; }), /material recipe/);
assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.id === 'assets').inputs[0].optional = false; }), /Invalid port/);
assert.throws(() => compileWith(doc => { const { inputs } = doc.nodes.find(node => node.id === 'dress'); inputs[0] = inputs[1]; }), /port/i);
assert.throws(() => compileWith(doc => { doc.nodes.push({ ...doc.nodes.find(node => node.id === 'terrain'), id: 'terrain-copy' }); }), /single region/);
const legacy = compileWith(doc => {
  const optional = new Set(['garden', 'hamlet', 'woodland', 'groundcover', 'hay-meadow', 'hayMeadow']);
  doc.nodes = doc.nodes.filter(node => !optional.has(node.id));
  doc.edges = doc.edges.filter(edge => !optional.has(edge.targetPortId));
  const dress = doc.nodes.find(node => node.kind === 'r077.dress');
  dress.inputs = dress.inputs.filter(port => !optional.has(port.id));
});
assert.ok(!legacy.graph.nodes.some(node => node.kind === 'r077.hamlet'));
const priorMeadow = compileWith(doc => {
  const assets = doc.nodes.find(node => node.id === 'assets');
  Object.assign(assets.data, { terrainMaterial: 'rebuild', forestNormalScale: 1.25, meadowKit: 'rebuild',
    grassTallHeightScale: 1.4, grassDryness: 0.9 });
  assets.inputs.push({ id: 'grassTallHeightScale', label: 'Tall grass height scale',
    type: { kind: 'number' }, optional: true, cardinality: { min: 0, max: 1 } });
  doc.edges.push({ id: 'retired-card-height', sourceNodeId: 'meadow', sourcePortId: 'value',
    targetNodeId: 'assets', targetPortId: 'grassTallHeightScale' });
});
assert.deepEqual(priorMeadow.graph.nodes.find(node => node.id === 'assets').data,
  { terrainMaterial: 'rebuild', forestNormalScale: 1.25 });
assert.deepEqual(priorMeadow.file.document.nodes.find(node => node.id === 'assets').data,
  { terrainMaterial: 'rebuild', forestNormalScale: 1.25 });
assert.ok(!priorMeadow.file.document.edges.some(edge => edge.id === 'retired-card-height'));
assert.ok(priorMeadow.graph.nodes.some(node => node.id === 'meadow'));
assert.ok(!priorMeadow.graph.edges.some(edge => edge.id === 'retired-card-height'));
assert.deepEqual(candidateProducts({}), []);
const settlementKeys = ['settlement.props.vegetable-bed', 'settlement.props.haystack', 'settlement.props.hearth'];
const supportingAssets = Object.fromEntries(settlementKeys.map(key => [key, { source: 'rebuilt', archiveSha256: key }]));
assert.deepEqual(candidateProducts({ supportingAssets }), settlementKeys.map(key => ({
  key, archive: `assets/${key}/${key}.tar`, recipe: `assets/${key}/recipe.json`, sha256: key,
})));
assert.deepEqual(candidateProducts({ supportingAssets: { 'outpost-floor.kit': { source: 'rebuilt', archiveSha256: 'floor-hash' } } }), [{
  key: 'outpost-floor.kit', archive: 'assets/outpost-floor.kit/outpost-floor.kit.tar',
  recipe: 'assets/outpost-floor.kit/recipe.json', sha256: 'floor-hash',
}]);
assert.equal(candidateProducts({ supportingAssets: { 'settlement.props.chair': { source: 'rebuilt', archiveSha256: 'chair-hash' } } })[0].archive,
  'assets/settlement.props.chair/settlement.props.chair.tar');
assert.equal(assetProducts({ 'greyhaven-meadow.kit': { source: 'rebuilt', archiveSha256: 'archived' } })[0].archive,
  'assets/greyhaven-meadow.kit/greyhaven-meadow.kit.tar');
assert.deepEqual(assetProducts({ 'woodland-bushes.kit': { source: 'rebuilt', archiveSha256: 'shrub-hash' } }), [{
  key: 'woodland-bushes.kit', archive: 'assets/woodland-bushes.kit/woodland-bushes.kit.tar',
  recipe: 'assets/woodland-bushes.kit/recipe.json', sha256: 'shrub-hash',
}]);
assert.throws(() => compileWith(doc => { doc.nodes.find(node => node.kind === 'r077.woodland').data.woodlandDensity = 151; }), /Woodland density/);
assert.equal(readR077NodeData('r077.groundcover', {}).woodlandGrassCover, 0);
assert.equal(readR077NodeData('r077.groundcover', { woodlandGrassCover: 80 }).woodlandGrassCover, 80);
assert.throws(() => readR077NodeData('r077.groundcover', { woodlandGrassCover: 100.5 }), /Woodland grass cover/);
assert.equal(readR077NodeData('r077.groundcover', {}).hillsideGrassCover, 0);
assert.equal(readR077NodeData('r077.groundcover', { hillsideGrassCover: 75 }).hillsideGrassCover, 75);
assert.throws(() => readR077NodeData('r077.groundcover', { hillsideGrassCover: 101 }), /Hillside grass cover/);
assert.equal(readR077NodeData('r077.groundcover', {}).groundEcology, 0);
assert.equal(readR077NodeData('r077.groundcover', { groundEcology: 100 }).groundEcology, 100);
assert.throws(() => readR077NodeData('r077.groundcover', { groundEcology: 50.5 }), /Woodland ground blend/);
assert.throws(() => compileWith(doc => {
  const edge = doc.edges.find(edge => edge.targetPortId === 'groundcover');
  edge.sourceNodeId = 'relief';
  edge.sourcePortId = 'value';
}), /Incompatible workflow connection/);
console.log('Compiled current and legacy regional graphs and rejected invalid variants before execution.');
