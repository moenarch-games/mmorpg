import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  // Relative asset URLs: the same build serves at / locally and at /production-studio/ on
  // moenarch.com (ADR 0021), and the API is found beside the page.
  base: "./",
  // three.js is one lazily loaded chunk for the 3D review.
  build: { chunkSizeWarningLimit: 1024 },
  server: { proxy: { "/api": "http://127.0.0.1:8738" } },
});
