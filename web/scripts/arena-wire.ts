/** Compare the compiled host with the client that players will actually open (battle-royale #67). */
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { ARENA_PROTOCOL } from "../src/world/battle-royale/protocol";
import { generatedDirectory, webRoot } from "./build-wasm";

export const ARENA_MANIFEST = "arena-wire.json";

type ArenaIdentity = {
  modeProtocol: number;
  zoneProtocolId: number;
  arenaContentRevision: string;
  rewindArenaContentRevision: string;
};

export async function browserIdentity(): Promise<ArenaIdentity> {
  const wasm: typeof import("../src/generated/mmorpg-wasm/mmorpg_wasm.js") = await import(join(generatedDirectory, "mmorpg_wasm.js"));
  wasm.initSync({ module: readFileSync(join(generatedDirectory, "mmorpg_wasm_bg.wasm")) });
  const arena = new wasm.ArenaPresentation();
  try {
    return {
      modeProtocol: ARENA_PROTOCOL,
      zoneProtocolId: wasm.wireCatalog().protocolId,
      // The revisions are u64. Preserve them as decimal strings like the host.
      arenaContentRevision: arena.contentRevision().toString(),
      rewindArenaContentRevision: arena.hitRewindContentRevision().toString(),
    };
  } finally {
    arena.free();
  }
}

function valid(value: unknown): value is ArenaIdentity {
  if (!value || typeof value !== "object") { return false; }
  const fields = value as Record<string, unknown>;
  const revision = (v: unknown) => typeof v === "string" && /^(0|[1-9]\d{0,19})$/.test(v) && BigInt(v) <= 0xffff_ffff_ffff_ffffn;
  const unsigned = (v: unknown, max: number) => typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= max;
  return unsigned(fields.modeProtocol, 0xffff) && unsigned(fields.zoneProtocolId, 0xff_ffff)
    && revision(fields.arenaContentRevision) && revision(fields.rewindArenaContentRevision);
}

export function checkArenaPair(host: unknown, client: unknown): void {
  if (!valid(host) || !valid(client) || host.modeProtocol !== client.modeProtocol ||
      host.zoneProtocolId !== client.zoneProtocolId || host.arenaContentRevision !== client.arenaContentRevision ||
      host.rewindArenaContentRevision !== client.rewindArenaContentRevision) {
    throw new Error(`Incompatible Battle Royale builds. Host ${JSON.stringify(host)}, client ${JSON.stringify(client)}. See docs/BATTLE_ROYALE.md.`);
  }
}

async function clientIdentity(source: string): Promise<unknown> {
  switch (source) {
    case "dev": return browserIdentity();
    case "dist": return Bun.file(join(webRoot, "dist", ARENA_MANIFEST)).json();
    case "pages": {
      // The destination of multiplayer-setup-service's MMORPG invitations.
      const url = `https://moenarch-games.github.io/mmorpg/${ARENA_MANIFEST}`;
      const response = await fetch(url, { signal: AbortSignal.timeout(15_000), headers: { "Cache-Control": "no-cache" } });
      if (!response.ok) { throw new Error(`Cannot verify published arena client at ${url} (HTTP ${response.status}).`); }
      return response.json();
    }
    default: throw new Error("Expected dev, dist or pages.");
  }
}

if (import.meta.main) {
  const [source, executable] = process.argv.slice(2);
  if (!source || !executable) { throw new Error("Usage: bun scripts/arena-wire.ts dev|dist|pages HOST"); }
  const host: unknown = JSON.parse(execFileSync(executable, ["--wire-identity"], { encoding: "utf8", timeout: 15_000 }));
  checkArenaPair(host, await clientIdentity(source));
  console.log(`Battle Royale host and ${source} client agree on ${JSON.stringify(host)}`);
}
