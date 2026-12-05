// The 3D review's place when it cannot draw (#1620): why, how to turn WebGL back on, a retry, and
// the revision's own static pictures. An error boundary keeps any failure of the viewer inside this
// panel, so checks, comments, decisions, baseline and history stay usable.

import { Component, useEffect, useState, type ReactNode } from "react";

import { api, type ArtifactRef, type Revision } from "../api";
import { verifiedBytes } from "../terrain/review";
import { imageType, isWebGLError, previewImages, WEBGL_DISABLED } from "./webgl";

export type FallbackKind = "webgl" | "lost" | "error";

type Picture = { name: string; url: string } | { name: string; problem: string };

function Previews({ token, project, revision }: { token: string; project: string; revision: Revision }) {
  const refs = previewImages(revision.manifest);
  const [pictures, setPictures] = useState<Picture[] | null>(refs.length ? null : []);
  useEffect(() => {
    if (!refs.length) { return; }
    let alive = true;
    const urls: string[] = [];
    Promise.all(refs.map(async (ref: ArtifactRef): Promise<Picture> => {
      try {
        const bytes = await verifiedBytes(ref, await api.blob(token, project, ref.sha256));
        const url = URL.createObjectURL(new Blob([bytes], { type: imageType(ref)! }));
        urls.push(url);
        return { name: ref.name, url };
      } catch (error) {
        return { name: ref.name, problem: (error as Error).message };
      }
    })).then((loaded) => { if (alive) { setPictures(loaded); } });
    return () => { alive = false; urls.forEach((url) => URL.revokeObjectURL(url)); };
  }, [token, project, revision.identity]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!refs.length) {
    return <p className="small" data-testid="no-previews">This revision submitted no static preview images (thumbnails or review renders), so there is nothing to show without the 3D view.</p>;
  }
  if (!pictures) { return <p className="small" aria-busy="true">Loading {refs.length} preview image{refs.length === 1 ? "" : "s"}…</p>; }
  return (
    <div className="previews" data-testid="previews">
      {pictures.map((picture) => (
        <figure key={picture.name}>
          {"url" in picture ? <img src={picture.url} alt={`Submitted preview ${picture.name}`} loading="lazy" /> : <p className="problem">{picture.problem}</p>}
          <figcaption><code>{picture.name}</code></figcaption>
        </figure>
      ))}
    </div>
  );
}

/** The panel in the 3D review's place. `previews` is false only in tests without a studio. */
export function ViewerFallback({ token, project, revision, kind, reason, onRetry, previews = true }: {
  token: string;
  project: string;
  revision: Revision;
  kind: FallbackKind;
  reason: string;
  onRetry: () => void;
  previews?: boolean;
}) {
  return (
    <section className="review3d viewer-fallback" aria-labelledby="viewer-heading" data-testid="viewer-fallback">
      <h3 id="viewer-heading">3D review</h3>
      <div className="fallback-box" role="status">
        <p><strong>{kind === "error" ? "The 3D view stopped with an error." : "The 3D view is not available in this browser."}</strong> {reason}</p>
        {kind !== "error" && (
          <>
            <p className="small">The rest of this task works as usual: checks, comments, decisions, baseline and history are below. To draw the 3D review:</p>
            <ul className="small">
              <li>Brave or Chrome: open <code>brave://settings/system</code> (<code>chrome://settings/system</code>), turn on <em>Use graphics acceleration when available</em> and relaunch.</li>
              <li>Open <code>brave://gpu</code> (<code>chrome://gpu</code>): <em>WebGL</em> and <em>WebGL2</em> should read <em>Hardware accelerated</em>.</li>
              <li>Brave Shields: lower <em>Block fingerprinting</em> for this site, or allow it, then reload.</li>
              <li>Firefox: <code>about:config</code> → <code>webgl.disabled</code> must be <code>false</code>.</li>
            </ul>
          </>
        )}
        <button type="button" className="primary" onClick={onRetry} data-testid="viewer-retry">Retry the 3D view</button>
      </div>
      <h4>Submitted previews</h4>
      {previews ? <Previews token={token} project={project} revision={revision} /> : null}
    </section>
  );
}

type BoundaryProps = { token: string; project: string; revision: Revision; children: ReactNode };

/** Catches anything the review throws while rendering or in its effects and shows the fallback. */
export class ViewerBoundary extends Component<BoundaryProps, { error: unknown; attempt: number }> {
  state = { error: null as unknown, attempt: 0 };

  static getDerivedStateFromError(error: unknown) { return { error }; }

  componentDidCatch(error: unknown) { console.warn("production studio: the 3D review failed", error); }

  retry = () => { this.setState((state) => ({ error: null, attempt: state.attempt + 1 })); };

  render() {
    const { error, attempt } = this.state;
    if (error !== null) {
      const webgl = isWebGLError(error);
      const message = error instanceof Error ? error.message : String(error);
      return <ViewerFallback token={this.props.token} project={this.props.project} revision={this.props.revision}
        kind={webgl ? "webgl" : "error"} reason={webgl ? WEBGL_DISABLED : message} onRetry={this.retry} />;
    }
    // A new key on retry builds the review again from scratch.
    return <div key={attempt} className="viewer-slot">{this.props.children}</div>;
  }
}
