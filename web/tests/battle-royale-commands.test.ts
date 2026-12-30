import { expect, test } from "bun:test";
import { canSendCharacterCommand } from "../src/world/battle-royale/protocol";

test("a jump and a released ability send nothing a match host refuses (#2027)", () => {
  const release = { kind: "release-ability", ability: 1, retired: false } as const;
  for (const phase of ["waiting", "drop", "combat"] as const) {
    expect(canSendCharacterCommand({ kind: "jump" }, phase)).toBe(true);
    // Held Space also asks to rise in water; the arena has none.
    expect(canSendCharacterCommand({ kind: "rise", rise: 1 }, phase)).toBe(false);
    expect(canSendCharacterCommand(release, phase)).toBe(phase === "combat");
  }
});
