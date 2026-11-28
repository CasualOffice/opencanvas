// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// WS-DEMO: the site's Workspace demo (specs/ws-demo.spec.ts) without the suite's stack: no
// server, no Rust build. It serves the built editor and the demo bundle itself.
//
//   cd e2e && npx playwright test -c demo.config.ts --workers=2
import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "./specs",
  testMatch: /ws-demo\.spec\.ts$/,
  retries: 0,
  timeout: 60_000,
  expect: { timeout: 5_000 },
  reporter: "list",
  use: { ...devices["Desktop Chrome"], viewport: { width: 1280, height: 900 }, trace: "retain-on-failure", actionTimeout: 10_000 },
});
