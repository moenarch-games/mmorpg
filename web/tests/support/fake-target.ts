/** An event target that delivers what a test emits. */
export class FakeTarget {
  readonly #listeners = new Map<string, Set<(event: unknown) => void>>();
  hidden = false;
  visibilityState = "visible";

  addEventListener(type: string, listener: (event: unknown) => void): void {
    const listeners = this.#listeners.get(type) ?? new Set();
    listeners.add(listener);
    this.#listeners.set(type, listeners);
  }

  removeEventListener(type: string, listener: (event: unknown) => void): void {
    this.#listeners.get(type)?.delete(listener);
  }

  emit(type: string, event: unknown = {}): void {
    for (const listener of this.#listeners.get(type) ?? []) {
      listener(event);
    }
  }

  get listenerCount(): number {
    return [...this.#listeners.values()].reduce((total, listeners) => total + listeners.size, 0);
  }
}

/** A key event for `code`. */
export function key(code: string, target?: unknown, repeat = false) {
  return { key: code, code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, repeat, target, preventDefault() {} };
}
