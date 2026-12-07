import { expect, test } from "bun:test";
import { matchesKind } from "./queue";

test("the queue tells established tasks from new candidates", () => {
  const shipped = { established: true }, candidate = { established: false }, older = {};
  expect([shipped, candidate, older].map((task) => matchesKind(task, "all"))).toEqual([true, true, true]);
  expect([shipped, candidate, older].map((task) => matchesKind(task, "established"))).toEqual([true, false, false]);
  expect([shipped, candidate, older].map((task) => matchesKind(task, "candidate"))).toEqual([false, true, true]);
});
