type Json = Record<string, unknown>;

/** The strict readers of one WASM JSON export: unknown shapes fail closed, naming the `label` export. */
export function strictDecoder(label: string) {
  const fail: (message: string) => never = (message) => { throw new Error(`Invalid ${label}: ${message}.`); };
  return {
    fail,
    object(value: unknown, keys: readonly string[], name: string): Json {
      if (typeof value !== "object" || value === null || Array.isArray(value)) {
        fail(`${name} must be an object`);
      }
      const record = value as Json;
      if (Object.keys(record).length !== keys.length || keys.some((key) => !Object.hasOwn(record, key))) {
        fail(`${name} must have exactly ${keys.join(", ")}`);
      }
      return record;
    },
    int(value: unknown, name: string, min = -(2 ** 31), max = 2 ** 31 - 1): number {
      if (typeof value !== "number" || !Number.isInteger(value) || value < min || value > max) {
        fail(`${name} must be an integer in [${min}, ${max}]`);
      }
      return value;
    },
    /** An array of at most `maximum` entries, or of any length without one (content counts such as quests, Atlas 2.2.i882). */
    list(value: unknown, name: string, maximum = Infinity): readonly unknown[] {
      if (!Array.isArray(value)) {
        fail(`${name} must be an array`);
      }
      if (value.length > maximum) {
        fail(`${name} must be an array of at most ${maximum} entries`);
      }
      return value;
    },
    text(value: unknown, name: string, limit = 64): string {
      if (typeof value !== "string" || value.trim().length === 0 || value.length > limit) {
        fail(`${name} must be non-empty text`);
      }
      return value;
    },
    /** The export's content revision: a decimal u64, as a string so JavaScript never rounds it. */
    revision(value: unknown): bigint {
      if (typeof value !== "string" || !/^(0|[1-9][0-9]{0,19})$/.test(value)) {
        fail("content revision must be a canonical decimal u64");
      }
      const revision = BigInt(value);
      if (revision > 0xffff_ffff_ffff_ffffn) {
        fail("content revision exceeds u64");
      }
      return revision;
    },
  };
}
