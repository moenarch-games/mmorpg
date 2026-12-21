// Run with Node and a Playwright installation that has Chromium available.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import type { AddressInfo } from "node:net";
import type { Page } from "playwright";

const [artifact, playwrightRoot] = process.argv.slice(2);
if (!artifact || !playwrightRoot) {
  throw new Error(
    "Usage: node editor.browser.ts <workflow.html> <directory-with-playwright-installed>",
  );
}
const { chromium } = createRequire(join(resolve(playwrightRoot), "package.json"))(
  "playwright",
) as typeof import("playwright");
const html = await readFile(artifact);
const errors: string[] = [];
let submitted: unknown;
let polls = 0;
const restoredId = "15b45c83-d436-46ce-86a3-4f0e2bb617e3";
let posts = 0;
const server = createServer(async (request, response) => {
  if (request.url?.split("?")[0] === "/studio" && request.method === "GET") {
    response.writeHead(200, { "content-type": "text/html" }).end(html);
    return;
  }
  response.setHeader("content-type", "application/json");
  if (request.url === "/api/runs" && request.method === "POST") {
    posts++;
    const chunks: Buffer[] = [];
    for await (const chunk of request) {
      chunks.push(chunk);
    }
    submitted = JSON.parse(Buffer.concat(chunks).toString());
    response.writeHead(202).end(JSON.stringify({ id: "local-test-run" }));
    return;
  }
  if (request.url === "/api/runs/local-test-run") {
    polls++;
    response.end(
      JSON.stringify(
        polls === 1
          ? { status: "running", events: ["Survey terrain"] }
          : {
              status: "succeeded",
              events: ["Survey terrain", "Verify the district"],
              viewer: "/viewer.html",
              receipt: "/receipt.json",
              assetOutputs: [
                {
                  key: "greyhaven-meadow.kit",
                  archive: "/assets/greyhaven-meadow.kit.tar",
                  recipe: "/assets/recipe.json",
                },
                { key: "greyhaven.terrain", archive: "https://example.invalid/terrain.tar" },
              ],
            },
      ),
    );
    return;
  }
  if (request.url === `/api/runs/${restoredId}` && request.method === "GET") {
    response.end(
      JSON.stringify({
        status: "succeeded",
        events: [],
        viewer: `/runs/${restoredId}/explore.html`,
        receipt: `/runs/${restoredId}/workflow.receipt.json`,
        assetOutputs: [
          {
            key: "greyhaven.terrain",
            archive: `/runs/${restoredId}/assets/greyhaven.terrain.tar`,
            recipe: `/runs/${restoredId}/assets/recipe.json`,
          },
        ],
      }),
    );
    return;
  }
  response.writeHead(404).end(JSON.stringify({ error: "Not found" }));
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const address = server.address() as AddressInfo;
const origin = `http://127.0.0.1:${address.port}`;

function watch(page: Page) {
  page.on("pageerror", (error) => errors.push(error.message));
  page.setDefaultTimeout(10_000);
}

const selectRelief = (page: Page) =>
  page.getByRole("button", { name: "Relief amplitude", exact: true });
const relief = (page: Page) => page.getByLabel("Value *", { exact: true });
const selectSurvey = (page: Page) =>
  page.getByRole("button", { name: "Survey terrain", exact: true });
const waterBedDepth = (page: Page) => page.getByLabel("Water bed depth (m) *", { exact: true });

const browser = await chromium.launch();
try {
  const offline = await browser.newPage({ offline: true, viewport: { width: 1440, height: 940 } });
  watch(offline);
  const network: string[] = [];
  offline.on("request", (request) => {
    if (/^https?:/u.test(request.url())) {
      network.push(request.url());
    }
  });
  await offline.goto(pathToFileURL(resolve(artifact)).href);
  await selectRelief(offline).click();
  assert.equal(await offline.getByRole("button", { name: "Bake district" }).count(), 0);
  await relief(offline).fill("1.25");
  await offline.getByRole("button", { name: "Apply", exact: true }).click();
  const source = await offline
    .getByRole("button", { name: "Start Meadow budget Value", exact: true })
    .boundingBox();
  const target = await offline
    .getByRole("button", { name: "Connect to Dress the district Vegetation seed", exact: true })
    .boundingBox();
  assert.ok(source && target);
  await offline.mouse.move(source.x + source.width / 2, source.y + source.height / 2);
  await offline.mouse.down();
  await offline.mouse.move(target.x + target.width / 2, target.y + target.height / 2, {
    steps: 12,
  });
  await offline.mouse.up();
  await offline.getByRole("button", { name: "Plan the hamlet", exact: true }).click();
  const hamletSize = offline.getByLabel("Hamlet size *", { exact: true });
  assert.equal(await hamletSize.inputValue(), "2");
  const longhouseLength = offline.getByLabel("Longhouse length *", { exact: true });
  assert.match(await longhouseLength.innerText(), /10 m · Five bays/);
  await longhouseLength.click();
  await offline.getByRole("option", { name: "12 m · Six bays", exact: true }).click();
  const tower = offline.getByLabel("Include tower", { exact: true });
  assert.equal(await tower.getAttribute("aria-checked"), "true");
  await tower.click();
  assert.equal(await tower.getAttribute("aria-checked"), "false");
  await hamletSize.fill("3");
  const footprint = offline.getByLabel("House footprint *", { exact: true });
  assert.match(await footprint.innerText(), /Covered work porch/);
  await footprint.click();
  await offline.getByRole("option", { name: "Main house only", exact: true }).click();
  const frontEntrance = offline.getByLabel("Front entrance *", { exact: true });
  assert.match(await frontEntrance.innerText(), /From house family/);
  const interiorFloor = offline.getByLabel("Interior floor *", { exact: true });
  assert.match(await interiorFloor.innerText(), /Timber planks/);
  await interiorFloor.click();
  await offline.getByRole("option", { name: "Earth", exact: true }).click();
  await interiorFloor.click();
  await offline.getByRole("option", { name: "Timber planks", exact: true }).click();
  await offline.getByLabel("Furnish the houses", { exact: true }).click();
  await offline.getByLabel("Furniture seed *", { exact: true }).fill("8372");
  await offline.getByLabel("House foundation *", { exact: true }).click();
  await offline.getByRole("option", { name: "Stepped hillside stone", exact: true }).click();
  await frontEntrance.click();
  await offline.getByRole("option", { name: "Recessed doorway", exact: true }).click();
  await offline.getByLabel("Roof covering *", { exact: true }).click();
  await offline.getByRole("option", { name: "Slate", exact: true }).click();
  await offline.getByLabel("House seed *", { exact: true }).fill("773");
  await offline.getByRole("button", { name: "Apply", exact: true }).click();
  await offline.getByRole("button", { name: "Fit a kitchen garden", exact: true }).click();
  const beds = offline.getByLabel("Bed pairs *", { exact: true });
  assert.equal(await beds.inputValue(), "2");
  await beds.fill("3");
  await offline.getByRole("button", { name: "Apply", exact: true }).click();
  await offline.getByRole("button", { name: "Build the viewer", exact: true }).click();
  const shingleVariation = offline.getByLabel("Shingle variation *", { exact: true });
  assert.equal(await shingleVariation.inputValue(), "0.6");
  await shingleVariation.fill("0");
  await offline.getByRole("button", { name: "Apply", exact: true }).click();
  await offline.getByRole("button", { name: "Grow broadleaf trees", exact: true }).click();
  await offline.getByLabel("Branch angle multiplier *", { exact: true }).fill("0.9");
  await offline.getByLabel("Include alders", { exact: true }).click();
  await offline.getByRole("button", { name: "Apply", exact: true }).click();
  await offline.getByRole("button", { name: "Plan the woodland", exact: true }).click();
  assert.equal(await offline.getByLabel("Shrub budget *", { exact: true }).inputValue(), "160");
  const streamsideShrubShare = offline.getByLabel("Streamside shrub share (%) *", { exact: true });
  assert.equal(await streamsideShrubShare.inputValue(), "40");
  await streamsideShrubShare.fill("60");
  const localTrees = offline.getByLabel("Grown trees per occupied place *", { exact: true });
  await localTrees.fill("3");
  const density = offline.getByLabel("Woodland density (%) *", { exact: true });
  assert.equal(await density.inputValue(), "100");
  await density.fill("150");
  const standVariation = offline.getByLabel("Woodland stand variation (%) *", { exact: true });
  assert.equal(await standVariation.inputValue(), "100");
  await standVariation.fill("65");
  const alderCover = offline.getByLabel("Streamside alder cover (%) *", { exact: true });
  assert.equal(await alderCover.inputValue(), "100");
  await alderCover.fill("70");
  const conifers = offline.getByLabel("Conifer share (%) *", { exact: true });
  const ferns = offline.getByLabel("Fern density (%) *", { exact: true });
  assert.equal(await conifers.inputValue(), "25");
  assert.equal(await ferns.inputValue(), "100");
  await conifers.fill("40");
  await ferns.fill("80");
  await offline.getByRole("button", { name: "Apply", exact: true }).click();
  await offline.getByRole("button", { name: "Plan the grass", exact: true }).click();
  await offline.getByLabel("Grass density *", { exact: true }).fill("1.5");
  await offline.getByLabel("Woodland grass cover *", { exact: true }).fill("80");
  await offline.getByLabel("Grass patch scale *", { exact: true }).fill("1.25");
  await offline.getByLabel("Include flowers", { exact: true }).click();
  await offline.getByRole("combobox", { name: "Grass mix *", exact: true }).click();
  await offline.getByRole("option", { name: "Tall blades", exact: true }).click();
  await offline.getByRole("button", { name: "Apply", exact: true }).click();
  await offline.getByRole("button", { name: "Prepare assets", exact: true }).click();
  assert.equal(
    await offline.getByLabel("Forest normal scale *", { exact: true }).inputValue(),
    "1",
  );
  assert.equal(await offline.getByLabel(/grass dryness|meadow kit|tall grass height/i).count(), 0);
  await selectSurvey(offline).click();
  assert.equal(await waterBedDepth(offline).inputValue(), "2.4");
  await waterBedDepth(offline).fill("1.65");
  await offline.getByRole("button", { name: "Apply", exact: true }).click();
  const downloading = offline.waitForEvent("download");
  await offline.getByRole("button", { name: "Save workflow" }).click();
  const download = await downloading;
  const saved = await readFile((await download.path())!);
  const file = JSON.parse(saved.toString());
  assert.equal(file.document.nodes.find((node: { id: string }) => node.id === "garden").data.bedPairs, 3);
  assert.equal(file.document.nodes.find((node: { id: string }) => node.id === "viewer").data.shingleVariation, 0);
  assert.equal(
    file.document.nodes.find((node: { id: string }) => node.id === "relief").data.value,
    1.25,
  );
  assert.equal(file.document.nodes.find((node: { id: string }) => node.id === "growth").data.branchAngleMultiplier, 0.9);
  assert.equal(file.document.nodes.find((node: { id: string }) => node.id === "growth").data.includeAlders, false);
  assert.ok(file.document.edges.some((edge: { id: string }) => edge.id === "relief-to-terrain"));
  assert.deepEqual(file.document.nodes.find((node: { id: string }) => node.id === "hamlet").data, {
    hamletSize: 3,
    houseForm: "mixed",
    longhouseLength: "12m",
    houseRoof: "slate",
    houseAttachment: "none",
    houseEntry: "recessed",
    houseFloor: "planks",
    furnishHouses: true,
    houseHearth: true,
    furnitureSeed: 8372,
    houseFoundation: "stepped",
    houseSeed: 773,
    fencedYards: true,
    includeTower: false,
    includeHut: true,
  });
  assert.equal(file.document.nodes.find((node: { id: string }) => node.id === "woodland").data.settlementTreeBudget, 3);
  assert.equal(
    file.document.nodes.find((node: { id: string }) => node.id === "woodland").data.woodlandDensity,
    150,
  );
  assert.equal(
    file.document.nodes.find((node: { id: string }) => node.id === "woodland").data.standVariation,
    65,
  );
  assert.equal(file.document.nodes.find((node: { id: string }) => node.id === "woodland").data.alderCover, 70);
  assert.equal(
    file.document.nodes.find((node: { id: string }) => node.id === "woodland").data.streamsideShrubShare,
    60,
  );
  assert.equal(
    file.document.nodes.find((node: { id: string }) => node.id === "woodland").data.coniferShare,
    40,
  );
  assert.equal(
    file.document.nodes.find((node: { id: string }) => node.id === "woodland").data.fernDensity,
    80,
  );
  assert.deepEqual(
    file.document.nodes.find((node: { id: string }) => node.id === "groundcover").data,
    {
      grassDensity: 1.5,
      grassMix: "tall",
      flowersEnabled: false,
      grassPatchScale: 1.25,
      woodlandGrassCover: 80,
    },
  );
  assert.ok(file.document.edges.some((edge: { id: string }) => edge.id === "groundcover-to-dress"));
  assert.deepEqual(file.document.nodes.find((node: { id: string }) => node.id === "assets").data, {
    forestNormalScale: 1,
    terrainMaterial: "published",
  });
  assert.ok(
    file.document.edges.some(
      (edge: { sourceNodeId: string; targetNodeId: string; targetPortId: string }) =>
        edge.sourceNodeId === "meadow" &&
        edge.targetNodeId === "dress" &&
        edge.targetPortId === "vegetationSeed",
    ),
  );
  assert.deepEqual(network, []);

  const online = await browser.newPage({ viewport: { width: 1440, height: 940 } });
  watch(online);
  await online.goto(`${origin}/studio`);
  await online
    .getByLabel("Workflow file")
    .setInputFiles({ name: "edited.workflow.json", mimeType: "application/json", buffer: saved });
  await online.getByRole("status").filter({ hasText: "Opened edited.workflow.json." }).waitFor();
  await selectRelief(online).click();
  assert.equal(await relief(online).inputValue(), "1.25");
  await selectSurvey(online).click();
  assert.equal(await waterBedDepth(online).inputValue(), "1.65");
  await online.getByRole("button", { name: "Plan the grass", exact: true }).click();
  assert.equal(await online.getByLabel("Grass density *", { exact: true }).inputValue(), "1.5");
  assert.equal(await online.getByLabel("Woodland grass cover *", { exact: true }).inputValue(), "80");
  assert.equal(
    await online.getByLabel("Include flowers", { exact: true }).getAttribute("aria-checked"),
    "false",
  );
  await online.getByRole("button", { name: "Bake district" }).click();
  await online
    .getByRole("status")
    .filter({ hasText: "Verified regional candidate built." })
    .waitFor();
  assert.equal(
    await online.getByRole("link", { name: "Open regional viewer" }).getAttribute("href"),
    `${origin}/viewer.html`,
  );
  assert.equal(
    await online.getByRole("link", { name: "Open run receipt" }).getAttribute("href"),
    `${origin}/receipt.json`,
  );
  await online.locator("summary").filter({ hasText: "Generated assets" }).click();
  assert.equal(
    await online
      .getByRole("link", { name: "Download greyhaven-meadow.kit", exact: true })
      .getAttribute("href"),
    `${origin}/assets/greyhaven-meadow.kit.tar`,
  );
  assert.equal(
    await online
      .getByRole("link", { name: "Download greyhaven-meadow.kit recipe", exact: true })
      .getAttribute("href"),
    `${origin}/assets/recipe.json`,
  );
  assert.equal(
    await online.getByRole("link", { name: "Download greyhaven.terrain", exact: true }).count(),
    0,
  );
  assert.ok(polls >= 2);
  assert.deepEqual((submitted as typeof file).document, file.document);

  const returning = await browser.newPage({ viewport: { width: 1440, height: 940 } });
  watch(returning);
  await returning.goto(`${origin}/studio?run=${restoredId}`);
  await returning
    .getByRole("status")
    .filter({ hasText: "Restored completed regional candidate." })
    .waitFor();
  await returning.locator("summary").filter({ hasText: "Generated assets" }).click();
  assert.equal(
    await returning
      .getByRole("link", { name: "Download greyhaven.terrain", exact: true })
      .getAttribute("href"),
    `${origin}/runs/${restoredId}/assets/greyhaven.terrain.tar`,
  );
  assert.equal(
    await returning
      .getByRole("link", { name: "Download greyhaven.terrain recipe", exact: true })
      .getAttribute("href"),
    `${origin}/runs/${restoredId}/assets/recipe.json`,
  );
  assert.equal(posts, 1, "Restoring links does not start another bake");

  // Older drafts did not define these optional ports at all.
  const legacy = JSON.parse(saved.toString());
  const tools = new Set(["hamlet", "woodland", "groundcover"]);
  legacy.document.nodes = legacy.document.nodes.filter(
    (node: { id: string }) => !tools.has(node.id),
  );
  legacy.document.edges = legacy.document.edges.filter(
    (edge: { sourceNodeId: string }) => !tools.has(edge.sourceNodeId),
  );
  const dress = legacy.document.nodes.find((node: { id: string }) => node.id === "dress");
  dress.inputs = dress.inputs.filter((port: { id: string }) => !tools.has(port.id));
  const legacyAssets = legacy.document.nodes.find((node: { id: string }) => node.id === "assets");
  Object.assign(legacyAssets.data, {
    meadowKit: "rebuild",
    grassTallHeightScale: 1.4,
    grassDryness: 0.9,
  });
  legacyAssets.inputs.push({
    id: "grassTallHeightScale",
    label: "Tall grass height scale",
    type: { kind: "number" },
    optional: true,
    cardinality: { min: 0, max: 1 },
  });
  legacy.document.edges.push({
    id: "old-card-height",
    sourceNodeId: "meadow",
    sourcePortId: "value",
    targetNodeId: "assets",
    targetPortId: "grassTallHeightScale",
  });
  await online.getByLabel("Workflow file").setInputFiles({
    name: "legacy.workflow.json",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify(legacy)),
  });
  await online.getByRole("status").filter({ hasText: "Opened legacy.workflow.json." }).waitFor();
  await online
    .getByRole("button", { name: "Connect to Dress the district Hamlet plan", exact: true })
    .waitFor();
  const downloadingLegacy = online.waitForEvent("download");
  await online.getByRole("button", { name: "Save workflow" }).click();
  const upgraded = JSON.parse(await readFile((await (await downloadingLegacy).path())!, "utf8"));
  assert.deepEqual(
    upgraded.document.edges,
    legacy.document.edges.filter((edge: { id: string }) => edge.id !== "old-card-height"),
  );
  const upgradedAssets = upgraded.document.nodes.find(
    (node: { id: string }) => node.id === "assets",
  );
  assert.deepEqual(upgradedAssets.data, { forestNormalScale: 1, terrainMaterial: "published" });
  assert.deepEqual(
    upgradedAssets.inputs.map((port: { id: string }) => port.id),
    ["forestNormalScale", "growth", "shrubGrowth"],
  );
  assert.deepEqual(
    upgraded.document.nodes
      .find((node: { id: string }) => node.id === "dress")
      .inputs.filter((port: { id: string }) => tools.has(port.id))
      .map((port: { id: string; optional: boolean }) => [port.id, port.optional]),
    [
      ["hamlet", true],
      ["woodland", true],
      ["groundcover", true],
    ],
  );

  const mobile = await browser.newPage({
    offline: true,
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  watch(mobile);
  await mobile.goto(pathToFileURL(resolve(artifact)).href);
  await selectRelief(mobile).tap();
  await mobile.getByRole("button", { name: "Show Inspector", exact: true }).tap();
  await relief(mobile).waitFor();
  assert.equal(await relief(mobile).inputValue(), "1");
  await relief(mobile).scrollIntoViewIfNeeded();
  await relief(mobile).fill("1.2");
  await mobile.getByRole("button", { name: "Apply", exact: true }).tap();
  assert.equal(await relief(mobile).inputValue(), "1.2");
  assert.ok(await mobile.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  assert.deepEqual(errors, []);
  console.log(
    "WorkflowWorkbench inspector edit, native rewiring, legacy import, same-origin run controls, and mobile inspection passed.",
  );
} finally {
  await browser.close();
  await new Promise<void>((resolve, reject) =>
    server.close((error) => (error ? reject(error) : resolve())),
  );
}
