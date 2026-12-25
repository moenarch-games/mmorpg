import { cameraFragment, readCameraFragment } from './camera-bookmark';
import { entranceCamera, exteriorCamera, interiorCamera, weavingCamera, workroomCamera } from './house-camera';
import { drawHousePlan, type HouseSite } from './house-plan';
import { linkStudioCamera } from './studio-camera';
import { buildingOffset, shrubCamera, shrubPatchOffset, streamsidePatch, streamsidePatchOffset } from './shrub-camera';
import { applyShingleVariation, hasTimberShingles } from './shingle-material';
import { applyWoodlandMaterials } from './tree-materials';
import { Box3, Color, DirectionalLight, Raycaster, ShapeUtils, Vector2, HemisphereLight, PointLight, PerspectiveCamera, PCFShadowMap, PropertyBinding, Scene, Vector3, WebGLRenderer, LoadingManager, InstancedMesh, Fog, ACESFilmicToneMapping, NoToneMapping, type Texture } from 'three';
import { Sky } from 'three/examples/jsm/objects/Sky.js';
import { applyGroundSampling } from './ground';
import { reviewGrass, type GrassPayload } from './grass';
import { reviewWater } from './water';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { KTX2Loader } from 'three/examples/jsm/loaders/KTX2Loader.js';
import { MeshoptDecoder } from 'three/examples/jsm/libs/meshopt_decoder.module.js';

import { townResidents, walkingRoute, type District, type Point } from './district';
import { conversations } from './conversations';
import { assetSources, type SourceEntry } from './asset-sources';

type Working = { id: string; kind: string; x: number; z: number; grade: number; yaw: number; radius: number };
type GrownTree = { path: string; unscaledHeight: number; seasons: number; leafyShoots: number; species: string; model: string; position: Point; scale: Point; inspectionStand: boolean };
type WoodlandShrub = { node: string; species: string; model: string; habitat: string; position: Point; patchPositions?: Point[] };
type HamletBuilding = HouseSite & { node: string; houseForm?: string; id: string; kind: 'house' | 'hut' | 'tower'; };
type KitchenGarden = {
  house: string; center: Point; gate: Point; size: [number, number]; yaw: number; beds: { position: Point; crops: string[] }[];
  walkFromRoad: Point[]; maxGradePercent: number;
};
type HayMeadow = {
  center: Point; gate: Point; size: [number, number]; haystacks: { position: Point }[];
  walkFromRoad: Point[]; maxGradePercent: number;
};
type Hamlet = { structures: HamletBuilding[]; fences: unknown[] };
type Region = { shingles?: { mask: string; variation: number }; grass: GrassPayload; clips: Record<string, string>; basis: { js: string; wasm: string }; model: string; district: District; tracks: Point[][]; candidate: { scene: { grownTrees?: GrownTree[]; riparianAlders?: Pick<GrownTree, "model" | "position" | "unscaledHeight">[]; woodlandShrubs?: WoodlandShrub[]; streamsideShrubPatches?: { alder: [number, number]; positions: Point[] }[]; hamlet?: Hamlet; kitchenGarden?: KitchenGarden; hayMeadow?: HayMeadow; waterBed?: object; shrubInstances?: number; treeInstances: number; understoryInstances: number; forestFloorInstances?: number; woodlandStands?: { removedStems: number }; greyhavenKit: { assets: SourceEntry[] } }; areaM2: number; sites: Working[]; reviewBend: { x: number; z: number; height: number; branch: number } } };
const status = document.querySelector<HTMLParagraphElement>('#status')!;
const select = document.querySelector<HTMLSelectElement>('#viewpoint')!;
const travel = document.querySelector<HTMLButtonElement>('#travel')!;
if (matchMedia('(max-width:550px)').matches) document.querySelector<HTMLDetailsElement>('#more')!.open = false;
const WALKING_FOV = 43;
const WEAVING_FOV = 65;
const HEARTH_FOV = 59;
async function explore() {
  const { model, tracks, district, candidate, clips, basis, grass, shingles } = JSON.parse(document.getElementById('region-data')!.textContent!) as Region;
  assetSources(candidate.scene.greyhavenKit.assets);
  const renderer = new WebGLRenderer({ canvas: document.querySelector<HTMLCanvasElement>('#view')!, antialias: true });
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = PCFShadowMap;
  renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
  const scene = new Scene();
  const caveBackground = new Color(0xe0e5df);
  const sky = new Sky();
  sky.scale.setScalar(8000);
  sky.material.uniforms.turbidity!.value = 7;
  sky.material.uniforms.rayleigh!.value = 3;
  sky.material.uniforms.cloudCoverage!.value = .15;
  sky.material.uniforms.mieCoefficient!.value = .006;
  sky.material.uniforms.mieDirectionalG!.value = .8;
  sky.material.uniforms.sunPosition!.value.set(-.7, .3, .6).normalize();
  scene.add(sky);
  const HAZE_NEAR = 550;
  const HAZE_FAR = 5000;
  const haze = new Fog(0xbcc9c1, HAZE_NEAR, HAZE_FAR);
  let outdoors = true;
  const atmosphere = (inside: boolean) => {
    outdoors = !inside;
    // The outdoor sky mesh fills the background. A solid Three background
    // would clear the opaque color and depth on every water compositor pass.
    scene.background = inside ? caveBackground : null;
    sky.visible = !inside;
    scene.fog = inside ? null : haze;
    renderer.toneMapping = inside ? NoToneMapping : ACESFilmicToneMapping;
    renderer.toneMappingExposure = inside ? 1 : .65;
  };
  atmosphere(false);
  scene.add(new HemisphereLight(0xfff2d9, 0x8c9383, 1.65));
  const sunlight = new DirectionalLight(0xffe6bf, 2.45);
  sunlight.position.set(-0.7, 1.0, 0.6);
  sunlight.castShadow = true;
  sunlight.shadow.mapSize.set(2048, 2048);
  sunlight.shadow.bias = -0.0003;
  sunlight.shadow.normalBias = 0.14;
  scene.add(sunlight, sunlight.target);
  const decode = (value: string) => Uint8Array.from(atob(value), c => c.charCodeAt(0));
  const urls = new Map([
    ['basis/basis_transcoder.js', URL.createObjectURL(new Blob([decode(basis.js)], {type: 'text/javascript'}))],
    ['basis/basis_transcoder.wasm', URL.createObjectURL(new Blob([decode(basis.wasm)], {type: 'application/wasm'}))],
  ]);
  const manager = new LoadingManager();
  manager.setURLModifier(url => urls.get(url) ?? url);
  const ktx = new KTX2Loader(manager).setTranscoderPath('basis/').detectSupport(renderer);
  const loader = new GLTFLoader(manager).setKTX2Loader(ktx).setMeshoptDecoder(MeshoptDecoder);
  const region = (await loader.parseAsync(decode(model).buffer, '')).scene;
  const shingleMask = shingles && await new Promise<Texture>((resolve, reject) => {
    ktx.parse(decode(shingles.mask).buffer, resolve, reject);
  });
  const setShingleVariation = shingles && shingleMask && applyShingleVariation(region, shingleMask, shingles.variation);
  const clipEntries = await Promise.all(Object.entries(clips).map(async ([sex, bytes]) =>
    [sex, (await loader.parseAsync(decode(bytes).buffer, '')).animations] as const));
  const animations = new Map(clipEntries);
  const forest: { mesh: InstancedMesh; meadow: boolean }[] = [];
  region.traverse(object => {
    object.castShadow = true;
    object.receiveShadow = true;
    let ancestor: typeof object | null = object;
    let woodland = false, meadow = false;
    while (ancestor && ancestor !== region) {
      if (/meadow verge/i.test(ancestor.name)) { woodland = true; meadow = true; break; }
      if (/broadleaf|conifer|old-growth|understory|grown (?:oak|beech)|riparian alder/i.test(ancestor.name)) {
        woodland = true;
        break;
      }
      ancestor = ancestor.parent;
    }
    if (object instanceof InstancedMesh && woodland) {
      object.computeBoundingSphere();
      object.frustumCulled = true;
      forest.push({ mesh: object, meadow });
    }
  });
  const alders = candidate.scene.riparianAlders ?? [];
  const grownTreeMaterials = applyWoodlandMaterials(region, [...(candidate.scene.grownTrees ?? []), ...alders]);
  applyGroundSampling(region);
  scene.add(region);
  const water = reviewWater(region, candidate.scene.waterBed !== undefined);
  const grassPreview = await reviewGrass(grass, scene);
  const camera = new PerspectiveCamera(WALKING_FOV, 1, 0.35, 9000);
  const controls = new OrbitControls(camera, renderer.domElement);
  controls.maxPolarAngle = Math.PI * 0.49;
  controls.minDistance = 1.5;
  controls.enablePan = false;
  controls.maxDistance = 5500;
  const eyeHeight = new Vector3(0, 1.65, 0);
  const altitude = document.querySelector<HTMLSelectElement>('#altitude')!;
  const bounds = new Box3().setFromObject(region);
  const middle = bounds.getCenter(new Vector3());
  function overviewOffset() {
    const back = new Vector3(.42, 1.16, 1).normalize();
    const right = new Vector3(0, 1, 0).cross(back).normalize();
    const up = back.clone().cross(right);
    const tangent = Math.tan(camera.fov * Math.PI / 360);
    let distance = 0;
    for (const x of [bounds.min.x, bounds.max.x]) {
      for (const y of [bounds.min.y, bounds.max.y]) {
        for (const z of [bounds.min.z, bounds.max.z]) {
          const point = new Vector3(x, y, z).sub(middle);
          const halfHeight = Math.max(Math.abs(up.dot(point)), Math.abs(right.dot(point)) / camera.aspect);
          distance = Math.max(distance, back.dot(point) + halfHeight / tangent);
        }
      }
    }
    return back.multiplyScalar(distance * 1.06);
  }
  function choices(label: string, entries: [string, string][]) {
    const group = document.createElement('optgroup');
    group.label = label;
    for (const [name, id] of entries) group.append(new Option(name, id));
    select.append(group);
  }
  const people = townResidents(region, district.residents, animations);
  const showConversation = conversations(district);
  choices('District', [['Town square','town'],['Town overview','town-overview'],['Cave mouth','mouth'],['Inside the cave','chamber'],['Hill summit','summit']]);
  const hamlet = candidate.scene.hamlet;
  const garden = candidate.scene.kitchenGarden;
  if (garden) choices('Kitchen garden', [['Vegetable beds', 'garden'], ['Cabbage and carrot foliage', 'garden-crops'], ['Garden gate', 'garden-gate']]);
  const gardenWalk = garden && walkingRoute(garden.walkFromRoad);
  const meadow = candidate.scene.hayMeadow;
  const meadowWalk = meadow && walkingRoute(meadow.walkFromRoad);
  if (meadow) choices('Hay meadow', [['Mown swaths', 'hay-meadow'], ['Cart entrance', 'meadow-gate']]);
  const buildingLabels = { house: 'Quarry house', hut: 'Working hut', tower: 'Lookout tower' };
  const buildings = new Map(hamlet?.structures.map(building => ['hamlet-' + building.id, {
    building, route: walkingRoute(building.walkFromRoad),
    label: (building.houseForm ? building.houseForm.charAt(0).toUpperCase() + building.houseForm.slice(1) : buildingLabels[building.kind]) + (building.kind === 'house' ? ' ' + Number(building.id.split('-').at(-1)) : ''),
  }] as const));
  if (hamlet) choices('Quarry hamlet', [...buildings].map(([id, entry]) => [entry.label, id]));
  const entrances = new Map([...buildings.values()].filter(({ building }) => building.kind === 'house')
    .map(entry => ['entry-' + entry.building.id, entry] as const));
  if (entrances.size) choices('House entrances', [...entrances].map(([id, entry]) => [entry.label + ' entrance', id]));
  const interiors = new Map([...entrances.values()].filter(({ building }) => building.floor?.material === 'planks')
    .map(entry => ['interior-' + entry.building.id, entry] as const));
  if (interiors.size) choices('House interiors', [...interiors].map(([id, entry]) => [entry.label + ' interior', id]));
  const workrooms = new Map([...interiors.values()].filter(({ building }) => building.workroom)
    .map(entry => ['workroom-' + entry.building.id, entry] as const));
  if (workrooms.size) choices('Side workrooms', [...workrooms].map(([id, entry]) => [entry.label + ' workroom', id]));
  const hearths = new Map([...interiors.values()].flatMap(entry => {
    const { building } = entry;
    if (!building.parts?.some(part => part.name === 'furniture-hearth')) return [];
    const parent = region.children.find(child => child.userData.name === building.node);
    const hearth = parent?.getObjectByName(PropertyBinding.sanitizeNodeName(building.node + ' / furniture-hearth'));
    if (!hearth) return [];
    let fire: Vector3 | undefined;
    hearth.traverse(node => {
      if (/^fire(?:_\d+)?$/.test(node.name)) fire = node.getWorldPosition(new Vector3());
    });
    if (!fire) return [];
    const origin = hearth.getWorldPosition(new Vector3());
    const front = hearth.localToWorld(new Vector3(0, 0, 1)).sub(origin).normalize();
    return [['hearth-' + building.id, { ...entry, fire, front }] as const];
  }));
  if (hearths.size) choices('Cooking hearths', [...hearths].map(([id, entry]) => [entry.label + ' hearth', id]));
  const selectedBuilding = () => buildings.get(select.value) ?? entrances.get(select.value)
    ?? interiors.get(select.value) ?? workrooms.get(select.value) ?? hearths.get(select.value);
  const stand = new Map<string, GrownTree>((candidate.scene.grownTrees ?? []).filter(tree => tree.inspectionStand)
    .map(tree => ['grown-' + tree.model.split('.').at(-1), tree] as const));
  if (stand.size) {
    choices('Grown woodland', Array.from(stand, ([id, tree]) => [tree.model.split('.').at(-1)!, id]));
  }
  const shrubs = new Map<string, WoodlandShrub>((candidate.scene.woodlandShrubs ?? []).map(shrub =>
    ['shrub-' + shrub.species, shrub] as const));
  if (shrubs.size) choices('Woodland shrubs', Array.from(shrubs, ([id, shrub]) =>
    [shrub.species.charAt(0).toUpperCase() + shrub.species.slice(1), id]));
  const patches = new Map<string, { shrub: WoodlandShrub; roots: Point[] }>();
  const seenPatches = new Set<string>();
  for (const shrub of shrubs.values()) {
    const roots = shrub.patchPositions;
    if (!roots || roots.length < 2) continue;
    const first = roots[0]!.join(',');
    if (seenPatches.has(first)) continue;
    seenPatches.add(first);
    patches.set('patch-' + shrub.species, { shrub, roots });
  }
  if (patches.size) choices('Woodland patches', Array.from(patches, ([id, { shrub, roots }]) =>
    [roots.length + ' shrubs near ' + shrub.species, id]));
  const foliageViews: [string, string][] = [['Grass verge', 'grass-verge'], ['Woodland track', 'woodland-track']];
  if (alders.length) foliageViews.push(['Streamside alders', 'riparian-alders']);
  const waterSurface = region.getObjectByName(PropertyBinding.sanitizeNodeName('Atlas water'));
  const bankPatch = waterSurface && streamsidePatch(candidate.scene.streamsideShrubPatches ?? [], waterSurface);
  if (bankPatch) foliageViews.push(['Streamside understory', 'streamside-understory']);
  choices('Foliage', foliageViews);
  choices('Residents', people.map(({person}) => [person.name + ' · ' + person.role, person.id]));
  select.add(new Option('Spline detail', 'bend'));
  for (const site of candidate.sites) {
    select.add(new Option(site.id.replace('-', ' '), site.id));
  }
  for (let i = 0; i < tracks.length; i++) {
    select.add(new Option('Haul track ' + (i + 1), 'track-' + i));
  }
  select.disabled = false;
  travel.disabled = tracks.length === 0;
  const routes = tracks.map(walkingRoute);
  const { town, cave } = district;
  const lamplight = new PointLight(0xffcb88, 55, 14, 2);
  lamplight.position.set(...cave.lantern);
  scene.add(lamplight);
  const hearthStudyLight = new PointLight(0xffe6c6, 4, 4, 2);
  hearthStudyLight.visible = false;
  scene.add(hearthStudyLight);
  const fromTown = walkingRoute(district.townToChamber);
  const toTown = walkingRoute([...district.townToChamber].reverse());
  const passage = walkingRoute(cave.path.slice(cave.mouthIndex));
  const ascent = cave.summitPath.length ? walkingRoute(cave.summitPath) : undefined;
  const townCentre = new Vector3(town.x, town.height, town.z);
  const progress = document.querySelector<HTMLElement>('#tour-progress')!;
  const station = document.querySelector<HTMLInputElement>('#station')!;
  const mileage = document.querySelector<HTMLOutputElement>('#mileage')!;
  station.oninput = () => { distance = station.valueAsNumber; previous = performance.now(); if (!moving) lookAlongRoute(); };
  document.querySelector<HTMLButtonElement>('#walk-back')!.onclick = () => stepRoute(-3);
  document.querySelector<HTMLButtonElement>('#walk-forward')!.onclick = () => stepRoute(3);
  const isolate = document.querySelector<HTMLInputElement>('#isolate-asset')!;
  const isolateLabel = document.getElementById('isolate-label')!;
  const hiddenDuringStudy = new Set<typeof region.children[number]>();
  function selectedSpecimen() {
    const tree = stand.get(select.value);
    const node = shrubs.get(select.value)?.node ?? selectedBuilding()?.building.node;
    return region.children.find(child =>
      (node && child.userData.name === node) || (tree && child.userData.publishedScene === tree.path));
  }
  const planButton = document.querySelector<HTMLButtonElement>('#open-house-plan')!;
  const planDialog = document.querySelector<HTMLDialogElement>('#house-plan')!;
  planButton.onclick = () => {
    const entry = selectedBuilding();
    if (!entry?.building.footprint?.length) return;
    const site = entry.building;
    document.getElementById('house-plan-title')!.textContent = entry.label + ' · footprint';
    const deepest = drawHousePlan(document.querySelector<HTMLCanvasElement>('#house-plan-canvas')!, site);
    document.getElementById('house-plan-key')!.textContent = (site.porchFootprint?.length ? 'Ochre shows the covered porch. ' : '')
      + (site.floor ? 'The pale timber area shows the fitted boards. ' : '')
      + (site.workroom ? 'The gap in the side partition shows the workroom passage. ' : '')
      + (site.workroom?.use === 'weaving' ? 'L marks the loom and W marks the spinning wheel. ' : '')
      + (site.parts?.some(part => part.name === 'furniture-hearth') ? 'H marks the cooking hearth. ' : '')
      + (site.entry ? 'Blue shows the covered entrance recess. ' : '')
      + (deepest ? 'Purple dots show deeper stone footings, up to ' + deepest.toFixed(1) + ' m. ' : '')
      + 'The dashed walk connects the road (square) to the entrance approach (dot).';
    planDialog.showModal();
  };
  const shingleControls = document.getElementById('shingle-controls');
  const shingleSlider = document.querySelector<HTMLInputElement>('#shingle-variation');
  const shingleValue = document.querySelector<HTMLOutputElement>('#shingle-value');
  if (shingles && setShingleVariation && shingleSlider && shingleValue) {
    shingleSlider.value = String(Math.round(shingles.variation * 100));
    shingleValue.value = shingleSlider.value + '%';
    shingleSlider.oninput = () => {
      setShingleVariation(shingleSlider.valueAsNumber / 100);
      shingleValue.value = shingleSlider.value + '%';
      draw();
    };
  }
  function updateIsolation() {
    for (const child of hiddenDuringStudy) child.visible = true;
    hiddenDuringStudy.clear();
    const specimen = selectedSpecimen();
    isolateLabel.hidden = !specimen;
    if (!specimen) isolate.checked = false;
    if (specimen && isolate.checked) {
      for (const child of region.children) {
        if (child !== specimen && child.visible) {
          hiddenDuringStudy.add(child);
          child.visible = false;
        }
      }
    }
  }
  let destination = '';
  let tourLabel = 'Follow haul track';
  let active: ReturnType<typeof walkingRoute> | undefined = routes[0];
  let waterInView = false;
  const render = () => grassPreview.render(renderer, camera, outdoors, !isolate.checked);
  const draw = () => {
    sky.position.copy(camera.position);
    // The haze starts behind what the camera looks at: from the overview's height it hid the whole region.
    const viewed = camera.position.distanceTo(controls.target);
    haze.near = HAZE_NEAR + viewed;
    haze.far = HAZE_FAR + viewed;
    for (const {mesh, meadow} of forest) {
      const centre = mesh.boundingSphere?.center.clone().applyMatrix4(mesh.matrixWorld);
      const distance2 = centre ? camera.position.distanceToSquared(centre) : Infinity;
      // Account for tile radius so nearby grass at the edge does not disappear.
      if (meadow) mesh.visible = distance2 < (60 + (mesh.boundingSphere?.radius ?? 0)) ** 2;
      mesh.castShadow = distance2 < (meadow ? 75 : 280) ** 2;
    }
    if (water) {
      waterInView = water.render(camera, outdoors, render);
    } else {
      render();
    }
  };
  grassPreview.onChange(draw);
  controls.addEventListener('change', draw);
  // Inside Procgen Studio's variation comparison, follow and share the orbit camera.
  linkStudioCamera(camera, controls, draw);
  let distance = 0;
  let moving = false;
  let previous = 0;
  let frame = 0;
  const sunDirection = new Vector3(-.7, 1, .6);
  function lightAt(target: Vector3, span: number) {
    const shadow = sunlight.shadow.camera;
    shadow.left = shadow.bottom = -span;
    shadow.right = shadow.top = span;
    shadow.far = span * 6;
    shadow.updateProjectionMatrix();
    sunlight.target.position.copy(target);
    sunlight.position.copy(target).addScaledVector(sunDirection, span * 2);
  }
  function place(target: Vector3, offset: Vector3) {
    lightAt(target, Math.max(50, Math.min(1400, offset.length())));
    controls.target.copy(target);
    camera.position.copy(target).add(offset);
    controls.update();
  }
  function setLens(fov: number) {
    if (camera.fov === fov) return;
    camera.fov = fov;
    camera.updateProjectionMatrix();
  }
  function stop() {
    moving = false;
    cancelAnimationFrame(frame);
    travel.textContent = tourLabel;
  }
  function inCaveRoute() {
    return active === passage || active === fromTown && distance >= fromTown.length - passage.length - 4 ||
      active === toTown && distance < passage.length + 4;
  }
  function lookAlongRoute(reverse = false) {
    if (!active) return;
    hearthStudyLight.visible = false;
    setLens(WALKING_FOV);
    atmosphere(inCaveRoute());
    const eye = active.at(distance).add(eyeHeight);
    let ahead = active.at(reverse ? Math.max(0, distance - 4) : Math.min(active.length, distance + 4));
    if (ahead.distanceToSquared(active.at(distance)) < .01) {
      const back = active.at(Math.max(0, distance - 4));
      ahead = active.at(distance).multiplyScalar(2).sub(back);
    }
    // Look slightly down from human eye height so the immediate walking surface is visible.
    ahead.y += 0.9;
    lightAt(ahead, 50);
    controls.target.copy(ahead);
    camera.position.copy(eye);
    camera.lookAt(ahead);
    controls.update();
    draw();
  }
  function stepRoute(metres: number) {
    if (!active) return;
    if (moving) stop();
    distance = Math.min(active.length, Math.max(0, distance + metres));
    station.value = String(distance);
    mileage.value = Math.round(distance) + ' / ' + Math.round(active.length) + ' m';
    progress.hidden = false;
    lookAlongRoute();
  }
  function showRoute() {
    if (!active) { progress.hidden = true; return; }
    distance = 0;
    station.max = String(active.length);
    station.value = '0';
    mileage.value = '0 / ' + Math.round(active.length) + ' m';
    progress.hidden = false;
  }
  const compare = document.querySelector<HTMLButtonElement>('#open-fit')!;
  function nearestRoad(root: Vector3) {
    let nearest = tracks[0]![0]!;
    const groundDistance = ([x,,z]: Point) => (root.x - x) ** 2 + (root.z - z) ** 2;
    for (const track of tracks) for (const station of track) {
      if (groundDistance(station) < groundDistance(nearest)) nearest = station;
    }
    return nearest;
  }
  function focus() {
    const hearth = hearths.get(select.value);
    setLens(hearth ? HEARTH_FOV : workrooms.get(select.value)?.building.workroom?.use === 'weaving' ? WEAVING_FOV : WALKING_FOV);
    hearthStudyLight.visible = Boolean(hearth);
    updateIsolation();
    const house = selectedBuilding()?.building;
    planButton.hidden = house?.kind !== 'house' || !house.footprint?.length;
    if (shingleControls) {
      const building = house && selectedSpecimen();
      shingleControls.hidden = !setShingleVariation || !(select.value === 'town' || select.value === 'town-overview'
        || (building && hasTimberShingles(building)));
    }
    compare.hidden = select.value !== 'bend';
    destination = '';
    tourLabel = 'Follow haul track';
    travel.disabled = false;
    stop();
    progress.hidden = true;
    showConversation(select.value);
    atmosphere(select.value === 'chamber');
    const specimen = stand.get(select.value);
    if (specimen) {
      const root = new Vector3(...specimen.position);
      const nearest = nearestRoad(root);
      const towardRoad = new Vector3(...nearest).sub(root).setY(0).normalize();
      const height = specimen.unscaledHeight * specimen.scale[1];
      const target = root.clone().add(new Vector3(0, height * 0.53, 0));
      const distance = height * 0.66 / Math.tan(camera.fov * Math.PI / 360);
      const eye = root.clone().addScaledVector(towardRoad, distance);
      eye.y = Math.max(root.y + height * 0.4, nearest[1] + 3);
      place(target, eye.sub(target));
      status.textContent = specimen.model + ' · ' + specimen.seasons + ' growth seasons · '
        + specimen.leafyShoots.toLocaleString() + ' leafy shoots · ' + height.toFixed(1) + ' m';
      active = undefined;
      travel.disabled = true;
      travel.textContent = 'Follow haul track';
      return;
    }
    const patch = patches.get(select.value);
    if (patch) {
      const roots = patch.roots.map(p => new Vector3(...p));
      const area = new Box3().setFromPoints(roots);
      const centre = area.getCenter(new Vector3());
      centre.y += .9;
      const back = new Vector3(...nearestRoad(centre)).sub(centre).setY(0).normalize();
      const size = area.getSize(new Vector3());
      const radius = size.length() / 2 + 2;
      const tangent = Math.tan(camera.fov * Math.PI / 360) * Math.min(camera.aspect, 1);
      const distance = radius * Math.hypot(1, tangent) / tangent;
      place(centre, shrubPatchOffset(region, centre, back, distance, roots));
      status.textContent = patch.roots.length + ' shrubs · ' + patch.shrub.species + ' in ' + patch.shrub.habitat.toLowerCase();
      active = undefined;
      travel.disabled = true;
      return;
    }
    const shrub = shrubs.get(select.value);
    const shrubNode = shrub && selectedSpecimen();
    if (shrub && shrubNode) {
      const root = new Vector3(...shrub.position);
      const towardRoad = new Vector3(...nearestRoad(root)).sub(root).setY(0).normalize();
      const { target, offset, height } = shrubCamera(shrubNode, region, towardRoad, camera);
      place(target, offset);
      status.textContent = shrub.model + ' · ' + shrub.habitat + ' · ' + height.toFixed(2) + ' m tall';
      active = undefined;
      travel.disabled = true;
      return;
    }
    if (select.value === 'streamside-understory' && bankPatch) {
      const roots = bankPatch.patch.positions.map(position => new Vector3(...position));
      const area = new Box3().setFromPoints(roots);
      const target = area.getCenter(new Vector3());
      target.y += .8;
      const back = target.clone().sub(bankPatch.water).setY(0).normalize();
      const radius = area.getSize(new Vector3()).length() / 2 + 1.5;
      const tangent = Math.tan(camera.fov * Math.PI / 360) * Math.min(camera.aspect, 1);
      const distance = Math.max(8, radius * 1.5 / tangent);
      place(target, streamsidePatchOffset(region, target, back, distance, roots));
      status.textContent = `${roots.length} streamside shrubs around an alder · ${(candidate.scene.streamsideShrubPatches ?? []).length} streamside patches`;
      active = undefined;
      travel.disabled = true;
      return;
    }
    if (select.value === 'riparian-alders' && alders.length) {
      const positions = alders.map(({ position }) => new Vector3(...position));
      const groups = positions.map(root => positions.filter(other => root.distanceToSquared(other) <= 16 ** 2));
      const grove = groups.reduce((largest, group) => group.length > largest.length ? group : largest);
      const target = new Box3().setFromPoints(grove).getCenter(new Vector3());
      const towardRoad = new Vector3(...nearestRoad(target)).sub(target).setY(0).normalize();
      target.y += 4;
      place(target, towardRoad.multiplyScalar(24).add(new Vector3(0, 7, 0)));
      status.textContent = `${alders.length.toLocaleString()} alders on dry banks across the district`;
      active = undefined;
      travel.disabled = true;
      return;
    }
    if (select.value === 'grass-verge' || select.value === 'woodland-track') {
      // Anchor review cameras to the network so variants can be inspected from the same station.
      if (select.value === 'grass-verge') {
        const street = walkingRoute(town.streets[0]!);
        const here = street.at(street.length * 0.25);
        const heading = street.at(street.length * 0.25 + 1).sub(here).setY(0).normalize();
        const towardsVerge = new Vector3(-heading.z, 0, heading.x);
        const eye = here.clone().addScaledVector(towardsVerge, 2).addScaledVector(heading, -1.5);
        eye.y += 1.2;
        const target = here.addScaledVector(towardsVerge, 6);
        target.y += .30;
        place(target, eye.sub(target));
        status.textContent = 'Town grass verge';
      } else {
        const line = tracks[Math.min(3, tracks.length - 1)]!;
        const eye = new Vector3(...line[Math.round((line.length - 1) * 0.585)]!).add(eyeHeight);
        const target = new Vector3(...line[Math.round((line.length - 1) * 0.555)]!).add(eyeHeight);
        place(target, eye.sub(target));
        const { treeInstances, understoryInstances, forestFloorInstances, woodlandStands } = candidate.scene;
        const floor = forestFloorInstances === undefined
          ? `${understoryInstances.toLocaleString()} fern patches`
          : `${forestFloorInstances.toLocaleString()} forest-floor patches`;
        const openings = woodlandStands?.removedStems ?? 0;
        status.textContent = ['Woodland track', `${treeInstances.toLocaleString()} trees`, floor,
          ...(openings ? [`${openings.toLocaleString()} stems cleared in openings`] : [])].join(' · ');
      }
      active = undefined;
      travel.disabled = true;
      travel.textContent = 'Follow haul track';
      return;
    }
    if (select.value === 'garden-crops' && garden?.beds.length) {
      // From the central aisle, look into the last bed on the right of the gate.
      const plant = new Vector3(...garden.beds[garden.beds.length - 1]!.position);
      const offset = new Vector3(-1.36, 1.22, 1.48).applyAxisAngle(new Vector3(0, 1, 0), garden.yaw);
      place(plant.add(new Vector3(0, .30, 0)), offset);
      status.textContent = 'Cabbage and carrot foliage · eye-height view';
      active = undefined;
      travel.disabled = true;
      return;
    }
    if (garden && gardenWalk && (select.value === 'garden' || select.value === 'garden-gate')) {
      const centre = new Vector3(...garden.center);
      const outward = new Vector3(...garden.gate).sub(centre).setY(0).normalize();
      const sideways = new Vector3(outward.z, 0, -outward.x);
      const atGate = select.value === 'garden-gate';
      const offset = outward.multiplyScalar(garden.size[1] / 2 + (atGate ? 3.2 : 5.2));
      offset.addScaledVector(sideways, atGate ? -0.5 : -1.6);
      offset.y = atGate ? 1.24 : 3.95;
      centre.y += atGate ? 0.45 : 0.25;
      place(centre, offset);
      const crops = [...new Set(garden.beds.flatMap(bed => bed.crops))].join(' and ');
      status.textContent = garden.beds.length + ' ' + crops + ' beds · '
        + (garden.size[0] * garden.size[1]).toFixed(2) + ' m² · ' + garden.maxGradePercent.toFixed(2) + '% approach grade';
      active = gardenWalk;
      destination = select.value;
      tourLabel = 'Walk to the kitchen garden';
      travel.textContent = tourLabel;
      showRoute();
      draw();
      return;
    }
    if (meadow && meadowWalk && (select.value === 'hay-meadow' || select.value === 'meadow-gate')) {
      const centre = new Vector3(...meadow.center);
      const gate = new Vector3(...meadow.gate);
      const outward = gate.clone().sub(centre).setY(0).normalize();
      const side = new Vector3(outward.z, 0, -outward.x);
      const [width, depth] = meadow.size;
      if (select.value === 'meadow-gate') {
        const eye = gate.clone().addScaledVector(outward, 1.4).add(eyeHeight);
        centre.y += .65;
        place(centre, eye.sub(centre));
      } else {
        const span = Math.max(width / Math.min(camera.aspect, 1.6), depth);
        const offset = outward.multiplyScalar(depth * .48 + span * .74).addScaledVector(side, width * .39);
        offset.y = span * .82;
        place(centre, offset);
      }
      status.textContent = Math.round(width * depth) + ' m² of meadow · ' + meadow.haystacks.length
        + (meadow.haystacks.length === 1 ? ' haystack' : ' haystacks') + ' · '
        + meadow.maxGradePercent.toFixed(2) + '% approach grade';
      active = meadowWalk;
      destination = select.value;
      tourLabel = 'Walk the cart track';
      travel.textContent = tourLabel;
      showRoute();
      draw();
      return;
    }
    const resident = people.find(p => p.person.id === select.value);
    const hamletView = selectedBuilding();
    if (hamletView) {
      const { building, route, label } = hamletView;
      if (hearth) {
        const { fire, front } = hearth;
        const side = new Vector3(front.z, 0, -front.x);
        const target = fire.clone().add(new Vector3(0, .87, 0));
        const eye = fire.clone().addScaledVector(front, 2.75).addScaledVector(side, .59);
        eye.y += 1.18;
        hearthStudyLight.position.copy(fire).addScaledVector(front, .95).addScaledVector(side, -.48);
        hearthStudyLight.position.y += .68;
        place(target, eye.sub(target));
        status.textContent = label + ' · stone cooking hearth and iron cauldron';
      } else if (workrooms.has(select.value) && building.workroom && building.floor) {
        const weaving = building.workroom.use === 'weaving';
        const { target, offset } = weaving
          ? weavingCamera(building, building.workroom, building.floor.elevation)
          : workroomCamera(building.workroom, building.floor.elevation, building.yaw);
        place(target, offset);
        status.textContent = label + (weaving ? ' · weaving room with loom and spinning wheel' : ' · side workroom seen from the passage');
      } else if (interiors.has(select.value) && building.floor) {
        const { target, offset } = interiorCamera(building, building.floor);
        place(target, offset);
        const area = Math.abs(ShapeUtils.area(building.floor.outline.map(([x, z]) => new Vector2(x, z))));
        status.textContent = label + ' · ' + area.toFixed(2) + ' m² timber floor looking toward the entrance';
      } else if (entrances.has(select.value)) {
        const { target, offset } = entranceCamera(building, camera.aspect);
        place(target, offset);
        status.textContent = label + (building.entry ? ' · ' + building.entry.depth.toFixed(2) + ' m recessed entrance' : ' · flush entrance');
      } else {
        const { target, offset, attachmentCenter } = exteriorCamera(building, building.kind === 'tower');
        const buildingNode = selectedSpecimen();
        place(target, buildingNode && !isolate.checked
          ? buildingOffset(buildingNode, region, target, offset, new Vector3(...building.approach), attachmentCenter)
          : offset);
        status.textContent = label + ' · ' + Math.round(route.length) + ' m from the haul road';
      }
      active = route;
      destination = select.value;
      tourLabel = 'Walk from the haul road';
      travel.textContent = tourLabel;
      showRoute();
      draw();
      return;
    }
    const districtView = ['town', 'town-overview', 'mouth', 'summit', 'chamber'].includes(select.value) || resident;
    if (districtView) {
      const [dx, dz] = cave.direction;
      if (select.value === 'mouth') {
        place(new Vector3(...cave.mouth).add(eyeHeight), new Vector3(-dx * 10, 1, -dz * 10));
        active = passage; destination = 'chamber'; tourLabel = 'Enter the cave';
        status.textContent = 'Stone arch · ' + Math.round(passage.length) + ' m to the chamber';
      } else if (select.value === 'chamber') {
        const eye = passage.at(passage.length * .45).add(eyeHeight);
        const target = passage.at(passage.length).add(eyeHeight).lerp(new Vector3(...cave.lantern), .79);
        place(target, eye.sub(target));
        active = toTown; destination = 'town'; tourLabel = 'Return to the square';
        status.textContent = 'Inside the hill · limestone chamber';
      } else if (select.value === 'summit') {
        place(new Vector3(...cave.summit), new Vector3(-dx * 25 + dz * 12, 12, -dz * 25 - dx * 12));
        active = ascent; destination = 'summit'; tourLabel = 'Climb from the trail fork';
        travel.disabled = !ascent;
        status.textContent = ascent ? 'Hill summit · ' + Math.round(ascent.length) + ' m of hillside trail' : 'Hill summit';
      } else {
        if (resident) {
          const face = resident.node.rotation.y;
          place(resident.node.position.clone().add(new Vector3(0, 1, 0)), new Vector3(Math.sin(face + .28)*4.5, 1.3, Math.cos(face + .28)*4.5));
          status.textContent = resident.person.name + ' has stopped to talk.';
        } else if (select.value === 'town-overview') {
          place(new Vector3(town.x, town.height + 2, town.z + 8), new Vector3(36, 34, 43));
          status.textContent = 'Town and surrounding streets';
        } else {
          status.textContent = town.buildings.length + ' buildings · ' + people.length + ' residents · ' + (fromTown.length / 1000).toFixed(2) + ' km to the cave by road';
        }
        active = fromTown; destination = 'chamber'; tourLabel = 'Walk from town to the cave';
      }
      travel.textContent = tourLabel;
      if (!resident) showRoute();
      if (select.value === 'town' && active) {
        // Start just beyond the busy square on the connected street, clear of residents.
        distance = Math.min(28, active.length);
        station.value = String(distance);
        mileage.value = Math.round(distance) + ' / ' + Math.round(active.length) + ' m';
        lookAlongRoute(true);
      }
      draw();
      return;
    }
    const site = candidate.sites.find(s => s.id === select.value);
    if (site) {
      const offset = new Vector3(Math.sin(site.yaw) * .85 + Math.cos(site.yaw) * .45, .68,
        Math.cos(site.yaw) * .85 - Math.sin(site.yaw) * .45).multiplyScalar(site.radius * 2.25);
      place(new Vector3(site.x, site.grade + 2, site.z), offset);
      status.textContent = site.kind === 'quarry' ? 'Hillside quarry and haul approach' : 'Charcoal working and surrounding coppice';
    } else if (select.value === 'bend') {
      const { x, z, height, branch } = candidate.reviewBend;
      place(new Vector3(x, height, z), new Vector3(15, 110, 64));
      status.textContent = 'Fitted bend · haul track ' + (branch + 1);
    } else if (select.value.startsWith('track-')) {
      active = routes[Number(select.value.slice(6))];
      if (!active) return;
      const b = active.bounds;
      const size = b.getSize(new Vector3()).length();
      place(b.getCenter(new Vector3()), new Vector3(.3, 1, .6).multiplyScalar(Math.max(100, size)));
      status.textContent = 'Haul track · ' + Math.round(active.length) + ' m';
      showRoute();
    } else {
      place(middle, overviewOffset());
      status.textContent = (candidate.areaM2 / 1e6).toFixed(3) + ' km² · ' + candidate.sites.length + ' workings';
    }
  }
  travel.onclick = () => {
    if (isolate.checked) {
      isolate.checked = false;
      updateIsolation();
    }
    if (moving) { focus(); return; }
    if (!destination && !select.value.startsWith('track-')) {
      const site = candidate.sites.find(s => s.id === select.value);
      let nearest = select.value === 'bend' ? candidate.reviewBend.branch : 0;
      if (site) {
        let closest = Infinity;
        for (const [index, route] of routes.entries()) {
          const first = route.points[0];
          if (!first) continue;
          const d = Math.hypot(first.x - site.x, first.z - site.z);
          if (d < closest) { nearest = index; closest = d; }
        }
      }
      select.value = 'track-' + nearest;
    }
    const startingRoute = active;
    const startingDistance = distance;
    focus();
    if (!active) return;
    document.querySelector<HTMLElement>('#conversation')!.hidden = true;
    previous = performance.now();
    distance = active === startingRoute ? Math.min(startingDistance, active.length) : 0;
    hearthStudyLight.visible = false;
    moving = true;
    station.max = String(active.length);
    station.value = String(distance);
    mileage.value = Math.round(distance) + ' / ' + Math.round(active.length) + ' m';
    progress.hidden = false;
    travel.textContent = 'Stop tour';
    frame = requestAnimationFrame(tick);
  };
  const map = document.querySelector<HTMLDialogElement>('#map')!;
  function showMap(detail: boolean) {
    if (moving) focus();
    map.querySelector<HTMLImageElement>('img')!.hidden = detail;
    map.querySelector<HTMLImageElement>('#fit-image')!.hidden = !detail;
    map.showModal();
  }
  document.querySelector<HTMLButtonElement>('#open-map')!.onclick = () => showMap(false);
  compare.onclick = () => showMap(true);
  const ray = new Raycaster();
  const canvas = renderer.domElement;
  const pointer = new Vector2();
  canvas.addEventListener('pointerdown', e => { pointer.set(e.clientX, e.clientY); });
  canvas.addEventListener('pointerup', e => {
    if (e.button || pointer.distanceTo(new Vector2(e.clientX, e.clientY)) > 4) return;
    ray.setFromCamera(new Vector2(e.clientX / canvas.clientWidth * 2 - 1, 1 - e.clientY / canvas.clientHeight * 2), camera);
    const hit = ray.intersectObjects(people.map(p => p.node))[0];
    const resident = hit && people.find(p => p.node === hit.object || p.node.getObjectById(hit.object.id));
    if (resident && hit.distance < 90) { select.value = resident.person.id; focus(); }
  });
  const bookmark = readCameraFragment(location.hash.slice(1));
  const hasView = [...select.options].some(option => option.value === bookmark.view);
  select.value = hasView ? bookmark.view : bookmark.pose ? 'region' : 'town';
  const saveCamera = document.querySelector<HTMLButtonElement>('#save-camera')!;
  saveCamera.onclick = async () => {
    const url = new URL(location.href);
    url.hash = cameraFragment(select.value, { eye: camera.position.toArray(), target: controls.target.toArray() });
    history.replaceState(null, '', url.href);
    const feedback = document.querySelector<HTMLOutputElement>('#camera-feedback')!;
    try {
      await navigator.clipboard.writeText(url.href);
      feedback.value = 'Camera link copied.';
    } catch {
      feedback.value = 'Camera saved in the address bar.';
    }
  };
  isolate.onchange = () => {
    updateIsolation();
    draw();
  };
  select.onchange = focus;
  controls.addEventListener('start', () => { if (moving) stop(); });
  function resize() {
    renderer.setSize(innerWidth, innerHeight, false);
    camera.aspect = innerWidth / innerHeight;
    camera.updateProjectionMatrix();
    draw();
  }
  window.addEventListener('resize', resize);
  resize();
  focus();
  if (bookmark.pose) {
    const target = new Vector3(...bookmark.pose.target);
    place(target, new Vector3(...bookmark.pose.eye).sub(target));
    if (!hasView) status.textContent = 'Saved camera position';
  }
  function tick(time: number) {
    if (!moving || !active) return;
    const inPassage = inCaveRoute();
    atmosphere(inPassage);
    const groundLevel = altitude.value === 'ground' || inPassage;
    distance += (groundLevel ? 1.5 : 30) * Math.min(.5, (time - previous) / 1000);
    previous = time;
    const length = active.length;
    station.value = String(distance);
    mileage.value = Math.min(Math.round(length), Math.round(distance)) + ' / ' + Math.round(length) + ' m';
    if (distance >= length) {
      stop();
      if (destination) { select.value = destination; focus(); }
      return;
    }
    const point = active.at(distance);
    const ahead = active.at(Math.min(length, distance + 6));
    if (groundLevel) {
      // Ground-level review follows the authored centreline. It has no player collision body.
      point.y += 1.7;
      ahead.y += 1.7;
      camera.position.copy(point);
      controls.target.copy(ahead);
      camera.lookAt(ahead);
      lightAt(ahead, 50);
      draw();
    } else {
      const dir = ahead.sub(point).normalize();
      point.y += 6;
      place(point, new Vector3(-dir.x * 17, 7, -dir.z * 17));
    }
    frame = requestAnimationFrame(tick);
  }
  let lastPopulationUpdate = performance.now();
  function animatePeople(time: number) {
    if (time - lastPopulationUpdate >= 80) {
      const elapsed = Math.min(1, (time - lastPopulationUpdate) / 1000);
      lastPopulationUpdate = time;
      if (!map.open) {
        const nearTown = camera.position.distanceToSquared(townCentre) < 160 ** 2;
        if (nearTown) {
          for (const p of people) p.advance(elapsed, !moving && p.person.id === select.value);
        }
        const studyingTrees = select.value.startsWith('grown-') || select.value === 'riparian-alders';
        if (!moving && (nearTown || waterInView || grassPreview.animates() || (outdoors && grownTreeMaterials && studyingTrees))) { draw(); }
      }
    }
    requestAnimationFrame(animatePeople);
  }
  requestAnimationFrame(animatePeople);
}
explore().catch(error => { status.textContent = 'Unable to display this 3D scene: ' + error.message; });
