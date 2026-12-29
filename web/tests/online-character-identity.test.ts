import { expect, test } from "bun:test";
import { hasOnlineCharacterId, onlineCharacterId } from "../src/world/online-character-identity";
import { MemoryStorage } from "./support/local-characters";

test("online aliases persist per profile and retire local slots without storing progression", () => {
  const first = new MemoryStorage();
  const second = new MemoryStorage();
  const one = () => "1".repeat(32);
  const two = () => "2".repeat(32);
  const id = onlineCharacterId(first, "local-1", one);
  expect(onlineCharacterId(first, "local-1", two)).toBe(id);
  expect(onlineCharacterId(second, "local-1", two)).not.toBe(id);
  expect(hasOnlineCharacterId(first, "local-1")).toBe(true);
  expect(hasOnlineCharacterId(first, "local-2")).toBe(false);
  expect(onlineCharacterId(first, "aelric-stormward", two)).toBe(`online-${two()}`);
});
