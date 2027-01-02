import { expect, test } from "bun:test";
import { deriveWorld, type DerivedWorldMessage, type DerivedWorldWorker } from "../src/world/derived-world";

// Entering before the world-build worker derived the static scene hung for good (#1964): the page ended the worker and
// then waited for its answer. Every answer settles now, whenever the page stops asking.

function harness() {
  const sent: string[] = [];
  const state = { terminated: false };
  const worker: DerivedWorldWorker = {
    onmessage: null, onerror: null,
    postMessage: (message) => { sent.push(message.kind); },
    terminate: () => { state.terminated = true; },
  };
  const world = deriveWorld({} as WebAssembly.Module, () => worker);
  const answer = (data: DerivedWorldMessage) => { worker.onmessage!({ data } as MessageEvent<DerivedWorldMessage>); };
  return { world, answer, sent, state };
}

const scene = { layout: new Uint8Array([1]), vertices: new Float32Array(), indices: new Uint32Array(), models: new Float32Array(), skeleton: new Uint8Array() };
const request = { character: "a", zone: 1, entry: undefined, classId: 0, sex: 0, checkpoint: undefined, look: undefined, physique: undefined };

test("stopped before the scene is derived, the worker finishes it and ends after its last answer", async () => {
  const { world, answer, sent, state } = harness();
  world.supplyCached({ zone: 1, name: "greyhaven" }, null, null);
  world.supplyDressing([new Uint8Array()]);
  const asked = world.projection(request);
  world.stop();
  // No more entry projections, neither the one under way nor a later one.
  expect(await asked).toBeNull();
  const before = sent.length;
  expect(await world.projection(request)).toBeNull();
  expect(sent.length).toBe(before);
  expect(state.terminated).toBe(false);
  answer({ kind: "scene", ...scene });
  expect((await world.scene)?.layout).toEqual(scene.layout);
  answer({ kind: "far", prefix: "p", levels: new Float32Array() });
  expect(state.terminated).toBe(false);
  answer({ kind: "grass", grass: new Uint8Array([2]) });
  expect(await world.grass).toEqual(new Uint8Array([2]));
  expect(state.terminated).toBe(true);
});

test("stopped after its last answer, the worker ends at once", async () => {
  const { world, answer, state } = harness();
  world.supplyDressing([new Uint8Array()]);
  answer({ kind: "grass", grass: new Uint8Array() });
  expect(state.terminated).toBe(false);
  world.stop();
  expect(state.terminated).toBe(true);
});

test("stopped without the dressing it waits for, every answer is null", async () => {
  const { world, state } = harness();
  world.stop();
  expect(state.terminated).toBe(true);
  expect(await Promise.all([world.content, world.scenery, world.scene, world.far, world.grass])).toEqual([null, null, null, null, null]);
});
