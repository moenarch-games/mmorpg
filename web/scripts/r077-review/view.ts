import { Box3, Color, LinearInterpolant, DirectionalLight, HemisphereLight, PerspectiveCamera, PCFShadowMap, Scene, Vector3, WebGLRenderer } from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';

type Working = { id: string; kind: string; x: number; z: number; grade: number; yaw: number; radius: number };
type Point = [number, number, number];
type Region = { model: string; tracks: Point[][]; candidate: { areaM2: number; sites: Working[]; reviewBend: { x: number; z: number; height: number; branch: number } } };
const status = document.querySelector<HTMLParagraphElement>('#status')!;
const select = document.querySelector<HTMLSelectElement>('#viewpoint')!;
const travel = document.querySelector<HTMLButtonElement>('#travel')!;
async function explore() {
  const { model, tracks, candidate } = JSON.parse(document.getElementById('region-data')!.textContent!) as Region;
  const renderer = new WebGLRenderer({ canvas: document.querySelector<HTMLCanvasElement>('#view')!, antialias: true });
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = PCFShadowMap;
  renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
  const scene = new Scene();
  scene.background = new Color(0xe0e5df);
  scene.add(new HemisphereLight(0xfff2d9, 0x8c9383, 1.65));
  const sunlight = new DirectionalLight(0xffe6bf, 2.45);
  sunlight.position.set(-0.7, 1.0, 0.6);
  sunlight.castShadow = true;
  sunlight.shadow.mapSize.set(2048, 2048);
  sunlight.shadow.bias = -0.0003;
  sunlight.shadow.normalBias = 0.14;
  scene.add(sunlight, sunlight.target);
  const bytes = Uint8Array.from(atob(model), c => c.charCodeAt(0));
  const region = (await new GLTFLoader().parseAsync(bytes.buffer, '')).scene;
  region.traverse(object => { object.castShadow = true; object.receiveShadow = true; });
  scene.add(region);
  const camera = new PerspectiveCamera(43, 1, 0.35, 9000);
  const controls = new OrbitControls(camera, renderer.domElement);
  controls.maxPolarAngle = Math.PI * 0.49;
  controls.minDistance = 3;
  controls.maxDistance = 5500;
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
  select.add(new Option('Spline detail', 'bend'));
  for (const site of candidate.sites) {
    select.add(new Option(site.id.replace('-', ' '), site.id));
  }
  for (let i = 0; i < tracks.length; i++) {
    select.add(new Option('Haul track ' + (i + 1), 'track-' + i));
  }
  select.disabled = false;
  travel.disabled = tracks.length === 0;
  const routes = tracks.map(line => {
    const points = line.map(p => new Vector3(...p));
    const stations = [];
    let prior: Vector3 | undefined;
    let length = 0;
    for (const point of points) {
      if (prior) length += prior.distanceTo(point);
      stations.push(length);
      prior = point;
    }
    const position = new LinearInterpolant(Float64Array.from(stations), Float64Array.from(line.flat()), 3);
    const at = (metres: number) => new Vector3().fromArray(position.evaluate(metres));
    return { at, length, bounds: new Box3().setFromPoints(points), points };
  });
  let active = routes[0];
  const draw = () => renderer.render(scene, camera);
  controls.addEventListener('change', draw);
  let distance = 0;
  let moving = false;
  let previous = 0;
  let frame = 0;
  function place(target: Vector3, offset: Vector3) {
    const span = Math.max(50, Math.min(1400, offset.length()));
    const shadow = sunlight.shadow.camera;
    shadow.left = shadow.bottom = -span;
    shadow.right = shadow.top = span;
    shadow.far = span * 6;
    shadow.updateProjectionMatrix();
    sunlight.target.position.copy(target);
    sunlight.position.copy(target).addScaledVector(new Vector3(-.7, 1, .6), span * 2);
    controls.target.copy(target);
    camera.position.copy(target).add(offset);
    controls.update();
  }
  function stop() {
    moving = false;
    cancelAnimationFrame(frame);
    travel.textContent = 'Follow haul track';
  }
  const compare = document.querySelector<HTMLButtonElement>('#open-fit')!;
  function focus() {
    compare.hidden = select.value !== 'bend';
    stop();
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
    } else {
      place(middle, overviewOffset());
      status.textContent = (candidate.areaM2 / 1e6).toFixed(3) + ' km² · ' + candidate.sites.length + ' workings';
    }
  }
  travel.onclick = () => {
    if (moving) { stop(); return; }
    if (!select.value.startsWith('track-')) {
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
    focus();
    if (!active) return;
    if (altitude.value === "ground") place(active.at(0), new Vector3(15, 15, 15));
    previous = performance.now();
    distance = 0;
    moving = true;
    travel.textContent = 'Stop tour';
    frame = requestAnimationFrame(tick);
  };
  const map = document.querySelector<HTMLDialogElement>('#map')!;
  function showMap(detail: boolean) {
    stop();
    map.querySelector<HTMLImageElement>('img')!.hidden = detail;
    map.querySelector<HTMLImageElement>('#fit-image')!.hidden = !detail;
    map.showModal();
  }
  document.querySelector<HTMLButtonElement>('#open-map')!.onclick = () => showMap(false);
  compare.onclick = () => showMap(true);
  select.onchange = focus;
  controls.addEventListener('start', stop);
  function resize() {
    renderer.setSize(innerWidth, innerHeight, false);
    camera.aspect = innerWidth / innerHeight;
    camera.updateProjectionMatrix();
    draw();
  }
  window.addEventListener('resize', resize);
  resize();
  focus();
  function tick(time: number) {
    if (!moving || !active) return;
    const groundLevel = altitude.value === "ground";
    distance += (groundLevel ? 6.3 : 30) * Math.min(.1, (time - previous) / 1000);
    previous = time;
    const length = active.length;
    if (distance >= length) { stop(); return; }
    const point = active.at(distance);
    const ahead = active.at(Math.min(length, distance + 6));
    if (groundLevel) {
      // Ground-level review follows the authored centreline. It has no player collision body.
      point.y += 1.7;
      ahead.y += 1.7;
      camera.position.copy(point);
      controls.target.copy(ahead);
      camera.lookAt(ahead);
      sunlight.target.position.copy(ahead);
      sunlight.position.copy(ahead).add(new Vector3(-75, 110, 65));
      draw();
    } else {
      const dir = ahead.sub(point).normalize();
      point.y += 6;
      place(point, new Vector3(-dir.x * 17, 7, -dir.z * 17));
    }
    frame = requestAnimationFrame(tick);
  }
}
explore().catch(error => { status.textContent = 'Unable to display this 3D scene: ' + error.message; });
