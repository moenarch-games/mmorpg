import { expect, test } from "bun:test";
import { githubUrl } from "./route";

test("a task's GitHub reference links to its issue or pull request", () => {
  expect(githubUrl("moenarch-games/mmorpg#1436")).toBe("https://github.com/moenarch-games/mmorpg/issues/1436");
  expect(githubUrl("mmorpg#1436")).toBeNull();
  expect(githubUrl("a/b#0")).toBeNull();
});
