import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

import { TRANSCODER_FILES, transcoderFiles } from "./scripts/basis-transcoder";

/** The KTX2 transcoder (#1471), served beside the page at `basis/` in the build and the dev server. */
function basisTranscoder(): Plugin {
  return {
    name: "basis-transcoder",
    generateBundle() {
      const files = transcoderFiles();
      for (const fileName of TRANSCODER_FILES) { this.emitFile({ type: "asset", fileName, source: files[fileName] }); }
    },
    configureServer(server) {
      const files = transcoderFiles();
      server.middlewares.use((request, response, next) => {
        const name = TRANSCODER_FILES.find((file) => request.url?.split("?")[0].endsWith(`/${file}`));
        if (!name) { return next(); }
        response.setHeader("Content-Type", name.endsWith(".wasm") ? "application/wasm" : "text/javascript");
        response.end(files[name]);
      });
    },
  };
}

export default defineConfig({
  plugins: [react(), basisTranscoder()],
  // Relative asset URLs: the same build serves at / locally and at /production-studio/ on
  // moenarch.com (ADR 0021), and the API is found beside the page.
  base: "./",
  // three.js is one lazily loaded chunk for the 3D review.
  build: { chunkSizeWarningLimit: 1024 },
  server: { proxy: { "/api": "http://127.0.0.1:8738" } },
});
