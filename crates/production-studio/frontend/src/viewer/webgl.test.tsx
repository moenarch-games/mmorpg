import { describe, expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";

import type { ArtifactRef, Revision } from "../api";
import { ViewerBoundary } from "./Fallback";
import Viewer from "./Viewer";
import { isWebGLError, previewImages, probeWebGL, WEBGL_DISABLED } from "./webgl";

const ref = (name: string, media_type?: string): ArtifactRef => ({ name, sha256: "0".repeat(64), bytes: 1, ...(media_type ? { media_type } : {}) });

function revision(artifacts: ArtifactRef[] = []): Revision {
  return {
    number: 1, identity: "id", based_on: null, submitted_by: "producer:dev", submitted_at: 0,
    manifest: { schema: "s", asset: "a", candidate: ref("candidate.json", "application/json"), artifacts, game_revision: "g", review_config: {}, technical: [] },
  };
}

// The owner's Brave with hardware acceleration off: three.js throws this while React renders (#1620).
const BRAVE = new Error("THREE.WebGLRenderer: Error creating WebGL context.");

describe("asking for WebGL before building the review (#1620)", () => {
  test("a browser that gives no context is reported, not thrown", () => {
    expect(probeWebGL(() => ({ getContext: () => null }))).toEqual({ ok: false, reason: WEBGL_DISABLED });
    expect(probeWebGL(() => ({ getContext: () => { throw BRAVE; } })).ok).toBe(false);
    expect(probeWebGL(() => null).ok).toBe(false);
  });

  test("WebGL2, else WebGL1, passes and the probe's context is released", () => {
    let released = 0;
    const context = { getExtension: () => ({ loseContext: () => { released += 1; } }) };
    expect(probeWebGL(() => ({ getContext: (kind) => kind === "webgl2" ? context : null }))).toEqual({ ok: true });
    expect(probeWebGL(() => ({ getContext: (kind) => kind === "webgl" ? context : null }))).toEqual({ ok: true });
    expect(released).toBe(2);
  });

  test("three.js's construction failure is recognized as WebGL", () => {
    expect(isWebGLError(BRAVE)).toBe(true);
    expect(isWebGLError(new Error("The models could not be read"))).toBe(false);
  });
});

describe("the fallback in the viewer's place", () => {
  const props = { token: "t", project: "p", previous: null, onAnchor: () => {}, request: null };

  test("a mocked WebGL failure renders the panel with the hints and Retry, and fetches nothing", () => {
    const html = renderToStaticMarkup(<Viewer {...props} revision={revision()} probe={() => ({ ok: false, reason: WEBGL_DISABLED })} />);
    expect(html).toContain('data-testid="viewer-fallback"');
    expect(html).toContain(WEBGL_DISABLED);
    expect(html).toContain("brave://settings/system");
    expect(html).toContain("brave://gpu");
    expect(html).toContain("Shields");
    expect(html).toContain('data-testid="viewer-retry"');
    expect(html).toContain("submitted no static preview images");
    expect(html).not.toContain("review-canvas");
  });

  test("submitted pictures are offered instead of the none note", () => {
    const html = renderToStaticMarkup(<Viewer {...props} revision={revision([ref("lod0.glb"), ref("thumb.png", "image/png")])} probe={() => ({ ok: false, reason: WEBGL_DISABLED })} />);
    expect(html).toContain("Loading 1 preview image");
    expect(html).not.toContain("submitted no static preview images");
  });

  test("with WebGL the review itself is built", () => {
    const html = renderToStaticMarkup(<Viewer {...props} revision={revision()} probe={() => ({ ok: true })} />);
    expect(html).not.toContain("viewer-fallback");
    expect(html).toContain("Loading and verifying");
  });

  test("the boundary turns a thrown construction failure into the panel beside the rest of the view", () => {
    const boundary = new ViewerBoundary({ token: "t", project: "p", revision: revision(), children: <p>viewer</p> });
    boundary.state = { ...boundary.state, ...ViewerBoundary.getDerivedStateFromError(BRAVE) };
    const html = renderToStaticMarkup(<main>{boundary.render()}<section id="checks">Technical checks</section><section id="decision">Decide</section></main>);
    expect(html).toContain("brave://gpu");
    expect(html).not.toContain("<p>viewer</p>");
    expect(html).toContain("Technical checks");
    expect(html).toContain("Decide");
  });

  test("an unrelated error shows its own message without the WebGL hints", () => {
    const boundary = new ViewerBoundary({ token: "t", project: "p", revision: revision(), children: null });
    boundary.state = { ...boundary.state, ...ViewerBoundary.getDerivedStateFromError(new Error("chunk failed to load")) };
    const html = renderToStaticMarkup(<>{boundary.render()}</>);
    expect(html).toContain("chunk failed to load");
    expect(html).not.toContain("brave://gpu");
  });
});

describe("static previews", () => {
  test("pictures by declared type or extension, once each, in submission order", () => {
    const listed = previewImages(revision([ref("lod0.glb"), ref("render-front.PNG"), ref("thumb.webp", "image/webp"), ref("notes.png", "text/plain"), ref("render-front.PNG")]).manifest);
    expect(listed.map((r) => r.name)).toEqual(["render-front.PNG", "thumb.webp"]);
  });
});
