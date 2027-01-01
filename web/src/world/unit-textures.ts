/** A worker runs the native client's KTX2-to-RGBA conversion once per requested image, with every mip level or the first. */
export class UnitTextures {
  readonly #worker: Worker;
  #next = 0;
  readonly #waiting = new Map<number, (bytes?: Uint8Array) => void>();
  #stopped = false;

  constructor(module: WebAssembly.Module) {
    this.#worker = new Worker(new URL("./unit-texture.worker.ts", import.meta.url), { type: "module" });
    this.#worker.onerror = () => this.stop();
    this.#worker.onmessage = ({ data }: MessageEvent<{ id: number; bytes?: Uint8Array }>) => {
      this.#waiting.get(data.id)?.(data.bytes);
      this.#waiting.delete(data.id);
    };
    this.#worker.postMessage({ module });
  }

  convert(original: Uint8Array, mips: boolean): Promise<Uint8Array> {
    if (this.#stopped) { return Promise.resolve(original); }
    return new Promise((resolve) => {
      const id = this.#next++;
      this.#waiting.set(id, (bytes) => resolve(bytes ?? original));
      this.#worker.postMessage({ id, bytes: original, mips });
    });
  }

  stop(): void {
    this.#stopped = true;
    this.#worker.terminate();
    for (const resolve of this.#waiting.values()) { resolve(); }
    this.#waiting.clear();
  }
}
