// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// The Workspace web app (ADR-085, docs/40): served by `opencanvas-workspace` at /ws/.
// In dev it talks to a running `opencanvas-workspace` on :8080 through this proxy.
//
// `vite build --mode demo` (`pnpm build:demo`) is the website's demo (WS-DEMO): relative asset
// paths into dist-demo/, the API answered in the browser (src/demo.ts) and files opened in the
// editor's `#demo` at ../app/. The site publishes it at /workspace-demo/.
export default defineConfig(({ mode }) => {
  const demo = mode === "demo";
  return {
    base: demo ? "./" : "/ws/",
    plugins: [react()],
    define: demo ? { "import.meta.env.VITE_WS_DEMO": JSON.stringify("1") } : {},
    server: {
      port: 5174,
      strictPort: true,
      proxy: {
        "/api": { target: "http://localhost:8080" },
        "/v1": { target: "http://localhost:8080", ws: true },
        "/app": { target: "http://localhost:8080" },
      },
    },
    build: { outDir: demo ? "dist-demo" : "dist", emptyOutDir: true, sourcemap: false, target: "es2022" },
  };
});
