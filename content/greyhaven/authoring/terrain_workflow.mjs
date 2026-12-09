// Offline host. The editor compiles the saved document and the runner schedules
// its edges, validates selective reruns, and records the nodes actually reused.
import { readFile, mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { pathToFileURL, fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";

const configFile = process.argv[2];
const config = JSON.parse(await readFile(configFile, "utf8"));
const read = async (path) => JSON.parse(await readFile(path, "utf8"));
const save = (path, value) => writeFile(path, JSON.stringify(value, null, 2) + "\n");
const load = (repo, entry) => import(pathToFileURL(join(repo, "dist", entry)).href);
const persistence = await load(config.editor, "persistence.js");
const { compileWorkflowEditorDocument } = await load(config.editor, "compiler.js");
const { createWorkflowRunner, createWorkflowRunEvidence } = await load(config.runner, "index.js");
const folder = join(config.out, "workflow");
const saved = persistence.parseWorkflowEditorDocumentFile(
  await readFile(join(folder, "document.json"), "utf8"),
);
const { document } = persistence.restoreWorkflowEditorDocumentFile(saved);
const workflow = compileWorkflowEditorDocument(document);
const erosion = workflow.nodes.filter((node) => node.kind === "worldgen.erode");
const packagers = workflow.nodes.filter((node) => node.kind === "greyhaven.package");
if (erosion.length !== 1 || packagers.length !== 1)
  throw Error("The refinement requires one erosion and one candidate output");
const input = await read(join(folder, "inputs.json"));
await save(join(folder, "compiled.json"), workflow);
const worker = fileURLToPath(new URL("./terrain_workflow.py", import.meta.url));

async function bake(out, prior, priorEvidence, runId) {
  await mkdir(join(out, "workflow"), { recursive: true });
  const runner = createWorkflowRunner();
  const measured = {};
  for (const kind of [
    "greyhaven.fixture",
    "worldgen.amplify.preview",
    "worldgen.amplify.coarse",
    "worldgen.erode",
    "greyhaven.package",
  ]) {
    runner.registerExecutor(kind, async ({ node, inputs, workflowInput, signal }) => {
      const call = { kind, inputs, workflowInput, data: node.data, out, prior };
      const child = Bun.spawn([config.python, worker, configFile], {
        stdin: new Blob([JSON.stringify(call)]),
        stdout: "pipe",
        stderr: "inherit",
        signal,
      });
      const [code, text] = await Promise.all([child.exited, new Response(child.stdout).text()]);
      if (code !== 0) throw Error(`${kind} exited with code ${code}`);
      const { outputs, metrics } = JSON.parse(text);
      measured[node.id] = metrics;
      return { outputs };
    });
  }
  const request = {
    runId,
    workflow,
    input,
    ...(priorEvidence ? { rerun: { evidence: priorEvidence, nodeIds: [erosion[0].id] } } : {}),
  };
  const result = await runner.dispatch(request);
  if (result.status !== "succeeded") throw Error(JSON.stringify(result.error ?? result.status));
  if (result.nodeResults[packagers[0].id]?.status !== "succeeded")
    throw Error("The graph produced no candidate");
  return {
    evidence: createWorkflowRunEvidence(request, result),
    measured,
    rerun: result.events.find((event) => event.type === "run.rerun") ?? null,
  };
}

const priorEvidence = config.prior
  ? await read(join(config.prior, "workflow", "evidence.json"))
  : null;
const runId = crypto.randomUUID();
const first = await bake(config.out, config.prior, priorEvidence, runId);
const repeat = await bake(config.repeat, config.out, first.evidence, `${runId}-repeat-erosion`);
const firstCandidate = await read(join(config.out, "candidate.json"));
const secondCandidate = await read(join(config.repeat, "candidate.json"));
for (const key of [
  "output",
  "checks",
  "worldgenChecks",
  "conflicts",
  "keptDepressions",
  "sourceFindings",
]) {
  if (!isDeepStrictEqual(firstCandidate[key], secondCandidate[key]))
    throw Error(`Repeat bake differs at ${key}`);
}
const eroded = erosion[0].id;
if (
  !isDeepStrictEqual(
    first.evidence.results[eroded].outputs,
    repeat.evidence.results[eroded].outputs,
  )
)
  throw Error("Repeat erosion artifact differs");
await save(join(folder, "evidence.json"), first.evidence);
await save(join(folder, "report.json"), {
  inputDigest: first.evidence.inputDigest,
  workflowDigest: first.evidence.workflowDigest,
  first: { measured: first.measured, rerun: first.rerun },
  repeat: { measured: repeat.measured, rerun: repeat.rerun },
  candidateSha256: firstCandidate.output.candidateSha256,
  artifacts: {
    geography: "fixture/fixture.json",
    preview: "amplified/amplified.json",
    coarse: "coarse/amplified.json",
    erosion: "eroded/eroded.json",
    diagnostics: "candidate.json",
    maps: "maps/",
  },
});
