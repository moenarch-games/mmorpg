import { describe, expect, test } from "bun:test";
import { GpuArt, type ArtModule } from "../src/world/gpu-art";

/** A module stand-in that records what it was handed and given back, and asks for what a test queues. */
function moduleWith(essential: string[]): ArtModule & { provided: string[]; unavailable: string[]; ask(...paths: string[]): void } {
  let wanted: string[] = [];
  const provided: string[] = [];
  const unavailable: string[] = [];
  return {
    provided, unavailable,
    ask: (...paths) => { wanted.push(...paths); },
    essentialBundlePaths: () => essential,
    provideBundleFile: (path) => { provided.push(path); },
    sceneryTexturePaths: () => ["kits/rock.ktx2"],
    provideBundleTexture: (path, bytes, mips) => { provided.push(`${path} ${bytes.byteLength} ${mips.byteLength}`); },
    provideUnitTexture: (path, bytes, mips) => { provided.push(`unit ${path} ${bytes.byteLength} ${mips.byteLength}`); },
    bundleFilesWanted: () => wanted.length > 0,
    wantedBundleFiles: () => { const asked = wanted; wanted = []; return asked; },
    bundleFileUnavailable: (path) => { unavailable.push(path); },
  };
}

/** Requests held until a test settles them, by URL. */
function network() {
  const pending = new Map<string, { resolve: (bytes: Uint8Array) => void; reject: (error: Error) => void }>();
  const requested: string[] = [];
  return {
    requested,
    fetch: (url: string) => new Promise<Uint8Array>((resolve, reject) => { requested.push(url); pending.set(url, { resolve, reject }); }),
    arrive: async (url: string, bytes = 4) => { pending.get(url)!.resolve(new Uint8Array(bytes)); pending.delete(url); await Bun.sleep(0); },
    fail: async (url: string) => { pending.get(url)!.reject(new Error(`${url}: 503`)); pending.delete(url); await Bun.sleep(0); },
    waiting: () => [...pending.keys()],
  };
}

describe("the WebGPU world's art files (#1470)", () => {
  test("a world waits for the essential files only, and a unit's files are fetched when the module asks", async () => {
    const module = moduleWith(["scenery/a.gltf", "scenery/a.bin"]);
    const net = network();
    const art = new GpuArt(module, "/site/", net.fetch);
    let entered = false;
    void art.essential.then(() => { entered = true; });
    expect(net.requested).toEqual(["/site/scenery/a.gltf", "/site/scenery/a.bin"]);
    await net.arrive("/site/scenery/a.gltf", 10);
    expect(entered).toBe(false);
    await net.arrive("/site/scenery/a.bin", 30);
    expect(entered).toBe(true);
    expect(art.progress).toMatchObject({ loaded: 2, total: 2, essentialBytes: 40, bytes: 40, asked: 0 });

    // Nothing else is requested until the module asks; then exactly what it asked for, once.
    art.collect();
    expect(net.requested.length).toBe(2);
    module.ask("characters/wolf.gltf", "characters/wolf.bin");
    art.collect();
    art.collect();
    expect(net.requested.slice(2)).toEqual(["/site/characters/wolf.gltf", "/site/characters/wolf.bin"]);
    await net.arrive("/site/characters/wolf.gltf", 5);
    await net.arrive("/site/characters/wolf.bin", 5);
    expect(module.provided).toEqual(["scenery/a.gltf", "scenery/a.bin", "characters/wolf.gltf", "characters/wolf.bin"]);
    expect(art.progress).toMatchObject({ asked: 2, arrived: 2, unavailable: 0, bytes: 50, essentialBytes: 40 });
  });

  test("a scenery image and a building's are handed over with the levels the worker made, or alone where it made none (#1919)", async () => {
    const module = moduleWith([]);
    const net = network();
    const art = new GpuArt(module, "/", net.fetch);
    const made: string[] = [];
    art.convertTexture = async (bytes, levels) => { made.push(levels); return bytes.byteLength > 4 ? new Uint8Array(64) : bytes; };
    for (const size of [8, 4]) {
      module.ask("kits/rock.ktx2", "kits/house.ktx2");
      art.collect();
      await net.arrive("/kits/rock.ktx2", size);
      await net.arrive("/kits/house.ktx2", size);
    }
    expect(module.provided).toEqual(["kits/rock.ktx2 8 64", "unit kits/house.ktx2 8 64", "kits/rock.ktx2", "kits/house.ktx2"]);
    expect(made).toEqual(["file", "filtered", "file", "filtered"]);
  });

  test("requests run a few at a time, essential files before asked ones", async () => {
    const essential = Array.from({ length: 12 }, (_, index) => `scenery/${index}.bin`);
    const module = moduleWith(essential);
    const net = network();
    const art = new GpuArt(module, "/", net.fetch);
    expect(net.requested.length).toBe(8);
    module.ask("characters/hat.gltf");
    art.collect();
    // Each arrival frees a request for the next essential file; the asked one follows them.
    for (const path of essential.slice(0, 5)) { await net.arrive(`/${path}`); }
    expect(net.requested.slice(8)).toEqual(["/scenery/8.bin", "/scenery/9.bin", "/scenery/10.bin", "/scenery/11.bin", "/characters/hat.gltf"]);
  });

  test("a selected viewer shares the essential fetch slots and precedes other units", async () => {
    const essential = Array.from({ length: 16 }, (_, index) => `scenery/${index}`);
    const module = moduleWith(essential);
    const net = network();
    const art = new GpuArt(module, "/", net.fetch);
    module.ask("npc");
    art.collect();
    module.ask(...["body", "plate", "hair", "sword", "shield"]);
    art.collect(true);
    for (const path of essential.slice(0, 5)) { await net.arrive(`/${path}`); }
    expect(net.requested.slice(8)).toEqual(["/body", "/plate", "/hair", "/sword", "/scenery/8"]);
    await net.arrive("/body", 17);
    expect(net.requested.at(-1)).toBe("/shield");
    expect(art.progress.viewerBytes).toBe(17);
  });

  test("an asked file that failed is given back after a wait, a longer one each time", async () => {
    const module = moduleWith([]);
    const net = network();
    const waits: { run: () => void; ms: number }[] = [];
    const art = new GpuArt(module, "/", net.fetch, (run, ms) => { waits.push({ run, ms }); });
    await art.essential;
    module.ask("characters/cape.bin");
    art.collect();
    await net.fail("/characters/cape.bin");
    // Not given back yet: the module would ask again at once and the request would fail again.
    expect(module.unavailable).toEqual([]);
    expect(waits.map((wait) => wait.ms)).toEqual([2_000]);
    waits[0]!.run();
    expect(module.unavailable).toEqual(["characters/cape.bin"]);
    // The module asks again because the unit is still shown; a second failure waits twice as long.
    module.ask("characters/cape.bin");
    art.collect();
    await net.fail("/characters/cape.bin");
    expect(waits.map((wait) => wait.ms)).toEqual([2_000, 4_000]);
    expect(art.progress).toMatchObject({ asked: 2, arrived: 0, unavailable: 2, failed: null });
  });

  test("stalled unit requests leave capacity for nearby static art, and leaving gives back queued files", async () => {
    const module = moduleWith([]);
    const net = network();
    const art = new GpuArt(module, "/", net.fetch);
    module.ask(...Array.from({ length: 10 }, (_, index) => `characters/${index}.bin`));
    art.collect();
    expect(net.requested.length).toBe(6);
    module.ask("scenery/tree.gltf", "scenery/tree.bin");
    art.collect();
    expect(net.requested.slice(6)).toEqual(["/scenery/tree.gltf", "/scenery/tree.bin"]);
    art.drop();
    expect(art.progress.cancelled).toBe(4);
    expect(module.unavailable).toEqual(["characters/6.bin", "characters/7.bin", "characters/8.bin", "characters/9.bin"]);
    // The requests under way finish and are handed over.
    await net.arrive("/characters/0.bin");
    expect(module.provided).toEqual(["characters/0.bin"]);
    expect(net.requested.length).toBe(8);
  });

  test("an essential file that cannot be fetched fails the entry and requests no further essential file", async () => {
    const module = moduleWith(Array.from({ length: 10 }, (_, index) => `scenery/${index}.bin`));
    const net = network();
    const art = new GpuArt(module, "/", net.fetch);
    let failure: string | null = null;
    art.essential.catch((error: Error) => { failure = error.message; });
    await net.fail("/scenery/0.bin");
    expect(failure).toContain("/scenery/0.bin");
    expect(art.progress.failed).toContain("/scenery/0.bin");
    expect(net.requested.length).toBe(8);
  });
});
