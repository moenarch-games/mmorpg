import { expect } from "bun:test";
import { readFile } from "node:fs/promises";
import path from "node:path";
import { record, sha256 } from "../../scripts/asset-operation-api";

/** Checks the saved package's adapter, its dependencies and every listed file against the manifest's hashes. */
export async function expectPackageProvenance(manifest: Record<string, unknown>, directory: string, adapterUrl: URL): Promise<void> {
  const adapter = record(manifest.consumerAdapter);
  expect(adapter.sha256).toBe(sha256(await readFile(adapterUrl)));
  for (const [filename, hash] of Object.entries(record(adapter.dependencies))) {
    expect(sha256(await readFile(path.resolve(import.meta.dir, "../../..", filename)))).toBe(hash as string);
  }
  for (const group of ["sourceFiles", "outputs"]) {
    for (const [name, value] of Object.entries(record(manifest[group]))) {
      const bytes = await readFile(path.join(directory, name));
      expect(record(value)).toEqual({ sha256: sha256(bytes), byteLength: bytes.length });
    }
  }
}
