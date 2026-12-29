import { expect, test } from "bun:test";
import { browserIdentity, checkArenaPair } from "../scripts/arena-wire";
import { wasm } from "../src/wasm";

test("the compiled arena client rejects another inner codec under the same mode protocol", async () => {
  const client = await browserIdentity();
  expect(client.zoneProtocolId).toBe(wasm.wireCatalog().protocolId);
  const host = JSON.parse(JSON.stringify(client));
  checkArenaPair(host, client);
  host.zoneProtocolId ^= 1;
  expect(() => checkArenaPair(host, client)).toThrow(`Host ${JSON.stringify(host)}, client ${JSON.stringify(client)}`);
});

test("both arena revisions must match without rounding to JS numbers", async () => {
  const client = await browserIdentity();
  for (const key of ["arenaContentRevision", "rewindArenaContentRevision"] as const) {
    const next = (BigInt(client[key]) + 1n).toString();
    expect(() => checkArenaPair({ ...client, [key]: next }, client)).toThrow("Incompatible");
    expect(() => checkArenaPair(client, { ...client, [key]: Number(client[key]) })).toThrow("Incompatible");
  }
});
