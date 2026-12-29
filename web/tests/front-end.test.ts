import { expect, test } from "bun:test";
import { OPENING_CARDS } from "../src/front-end";
import { countedResponse, wasm } from "../src/wasm";

test("the page opens with the wording the shared front end gives once it has loaded", () => {
  expect(OPENING_CARDS).toEqual(wasm.frontEndModes());
});

test("a counted download reports each part, then the end, and passes the bytes on", async () => {
  const chunks = [new Uint8Array(50).fill(1), new Uint8Array(1).fill(2), new Uint8Array(149).fill(3)];
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const chunk of chunks) { controller.enqueue(chunk); }
      controller.close();
    },
  });
  const heard: (number | null)[] = [];
  const counted = countedResponse(new Response(body, { headers: { "Content-Type": "application/wasm" } }), 200, (fraction) => { heard.push(fraction); });
  expect(counted.headers.get("Content-Type")).toBe("application/wasm");
  expect((await counted.arrayBuffer()).byteLength).toBe(200);
  expect(heard).toEqual([0.25, 0.255, 0.99, 1]);
});
