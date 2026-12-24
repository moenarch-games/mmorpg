import { expect, test } from "bun:test";
import { EntryReadiness, PREPARE_LIMIT_MS } from "../src/entry-readiness";

// Enter World waits for the world prepared behind the character screen (#1964), but never for good.

function harness() {
  const page = { time: 0, asked: 0, checks: [] as (() => void)[] };
  const readiness = new EntryReadiness(() => { page.asked += 1; }, () => page.time, (check) => { page.checks.push(check); });
  return { page, readiness };
}

test("it is ready once the world is prepared, and stays so for the next character", () => {
  const { page, readiness } = harness();
  expect(readiness.ready(false)).toBe(false);
  // Asked again meanwhile, it still looks again only once.
  expect(readiness.ready(false)).toBe(false);
  expect(page.checks.length).toBe(1);
  page.checks.pop()!();
  expect(page.asked).toBe(1);
  expect(readiness.ready(true)).toBe(true);
  expect(readiness.ready(false)).toBe(true);
  expect(page.checks.length).toBe(0);
});

test("a preparation that never finishes holds the button only so long", () => {
  const { page, readiness } = harness();
  page.time = 5_000;
  expect(readiness.ready(false)).toBe(false);
  page.time += PREPARE_LIMIT_MS - 1;
  expect(readiness.ready(false)).toBe(false);
  page.time += 1;
  expect(readiness.ready(false)).toBe(true);
});
