import { buildStarterClips } from "./scripts/starter-clips";
import { cpSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig, searchForWorkspaceRoot, type Plugin } from "vite";
import { logoSvg, splashHtml } from "./scripts/ui-logo";
import { themeCss } from "./scripts/ui-theme";
import { contentReload } from "./scripts/content-reload";

const contentRoot = fileURLToPath(new URL("../content", import.meta.url));
const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

/**
 * The interface theme and logo both clients share (content/ui/theme.json, logo.json), written into
 * the page itself: the theme's CSS custom properties and the splash styles in the head, the opening
 * splash and the stage loader's mark in the body. They paint before any script or stylesheet loads.
 */
const sharedInterface: Plugin = {
  name: "mmorpg-shared-interface",
  transformIndexHtml(html) {
    if (!html.includes("<!--ui:splash-->")) { return html; }
    const logo = read("../content/ui/logo.json");
    return html
      .replace("<!--ui:style-->", `<style>${themeCss(read("../content/ui/theme.json"))}${read("./src/splash.css")}</style>`)
      .replace("<!--ui:splash-->", splashHtml(logo))
      .replace("<!--ui:logo-mark-->", logoSvg(logo, false));
  },
};

// Use the transcoder shipped with the pinned Three.js KTX2Loader.
mkdirSync(new URL("./public/basis/", import.meta.url), { recursive: true });
for (const name of ["basis_transcoder.js", "basis_transcoder.wasm"]) {
  cpSync(new URL(`./node_modules/three/examples/jsm/libs/basis/${name}`, import.meta.url), new URL(`./public/basis/${name}`, import.meta.url));
}

// render-engine's tone-mapping LUTs, which the three.js lighting loads at run time (#600).
mkdirSync(new URL("./public/luts/", import.meta.url), { recursive: true });
for (const name of ["tony_mc_mapface.ktx2", "AgX-default_contrast.ktx2"]) {
  cpSync(new URL(`./node_modules/@moritzbrantner/three-lighting/src/luts/${name}`, import.meta.url), new URL(`./public/luts/${name}`, import.meta.url));
}

/**
 * The built page leaves out what it never asks for: the tar and the notes `scripts/fetch-kits.sh` leaves beside each
 * kit's unpacked files, and the pins among the committed kits (#2104). Together they would double its download folder.
 */
const sharedKits: Plugin = {
  name: "mmorpg-shared-kits",
  apply: "build",
  writeBundle({ dir }) {
    for (const name of readdirSync(dir!, { recursive: true, encoding: "utf8" })) {
      if (/(?:\.tar(?:\.sha256)?|\.pin|\.pin\.json|\.sha256sums)$/.test(name)) { rmSync(`${dir}/${name}`); }
    }
  },
};

const certificate = process.env.MMORPG_DEV_WEB_HTTPS_CERT;
const privateKey = process.env.MMORPG_DEV_WEB_HTTPS_KEY;
if (Boolean(certificate) !== Boolean(privateKey)) {
  throw new Error("Browser HTTPS requires both a certificate and private key");
}

export default defineConfig({
  base: "/mmorpg/",
  // The zone simulation's size, for its download progress (src/wasm.ts): it is built before Vite starts.
  define: { "import.meta.env.WASM_BYTES": String(statSync(new URL("./src/generated/mmorpg-wasm/mmorpg_wasm_bg.wasm", import.meta.url), { throwIfNoEntry: false })?.size ?? 0) },
  // The tuning loop (#1591): dev server only.
  plugins: [sharedInterface, sharedKits, contentReload(contentRoot), {
    name: "humanoid-starter-clips",
    buildStart: () => buildStarterClips(fileURLToPath(new URL("./public/characters/", import.meta.url))),
  }],
  // The Maps library's WASM loader finds the .wasm beside its own module (new URL(..., import.meta.url)),
  // which dependency pre-bundling would move away from it; the rest of the library is pre-bundled. The
  // settings adapter and the audio library load their WASM the same way, so they are not pre-bundled either (#1628).
  // three-lighting's grass field starts its placement workers from beside its own module (#1760, render-engine#338),
  // which pre-bundling would hide: the field then places on the main thread.
  optimizeDeps: { exclude: ["@moritzbrantner/maps/wasm", "@moritzbrantner/settings-browser", "@moritzbrantner/game-audio", "@moritzbrantner/three-lighting"] },
  server: {
    // The repository's content/ too: the page fetches files from it by import.meta.url, such as the
    // Greyhaven nature dressing (#1628).
    fs: { allow: [searchForWorkspaceRoot(process.cwd()), contentRoot] },
    https: certificate && privateKey
      ? { cert: readFileSync(certificate), key: readFileSync(privateKey) }
      : undefined,
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: {
      input: { game: "index.html", rangerLoader: "ranger-loader.html" },
      output: {
        manualChunks(id) {
          if (id.endsWith("/three-lighting/dist/backend.js")) return "backend";
          if (id.endsWith("/three/build/three.core.js")) return "three-core";
          if (id.includes("/node_modules/three/")) return "three";
          if (id.includes("/node_modules/@moritzbrantner/three-d-renderer/")) return "renderer";
          if (id.includes("/node_modules/@moritzbrantner/three-lighting/")) return "renderer";
        },
      },
    },
  },
});
