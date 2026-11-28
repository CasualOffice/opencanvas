// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// WS-DEMO: the Workspace demo on the website (canvas.casualoffice.org/workspace-demo/), with no
// server: the Workspace's API answered in the browser, files opened in the editor's `#demo`.
// Served here the way the site publishes it: the editor at /app/ and the demo at /workspace-demo/.
//
// Needs both built (no Rust, no server):
//   cd web && OC_EDITOR_BASE=./ pnpm --filter @opencanvas/editor build && pnpm --filter @opencanvas/workspace build:demo
//   cd e2e && npx playwright test -c demo.config.ts
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { ROOT, port } from "../env";

const PORT = port(8291);
const BASE = `http://localhost:${PORT}`;
const ROOTS: [string, string][] = [
  ["/app/", path.join(ROOT, "web/packages/editor/dist")],
  ["/workspace-demo/", path.join(ROOT, "web/packages/workspace/dist-demo")],
];
const TYPES: Record<string, string> = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".woff": "font/woff", ".png": "image/png", ".json": "application/json", ".wasm": "application/wasm", ".pdf": "application/pdf", ".webmanifest": "application/manifest+json" };
let server: http.Server | null = null;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  const missing = ROOTS.filter(([, d]) => !fs.existsSync(path.join(d, "index.html")));
  test.skip(missing.length > 0, `not built: ${missing.map(([, d]) => path.relative(ROOT, d)).join(", ")}`);
  server = http.createServer((req, res) => {
    const url = decodeURIComponent((req.url ?? "/").split(/[?#]/)[0]!);
    const hit = ROOTS.find(([p]) => url.startsWith(p));
    if (!hit) return void (res.writeHead(404), res.end());
    let f = path.join(hit[1], url.slice(hit[0].length));
    if (!f.startsWith(hit[1])) return void (res.writeHead(403), res.end());
    if (fs.existsSync(f) && fs.statSync(f).isDirectory()) f = path.join(f, "index.html");
    if (!fs.existsSync(f)) return void (res.writeHead(404), res.end());
    res.writeHead(200, { "content-type": TYPES[path.extname(f)] ?? "application/octet-stream", "cache-control": "no-store" });
    fs.createReadStream(f).pipe(res);
  });
  await new Promise<void>((r) => server!.listen(PORT, "127.0.0.1", r));
});

test.afterAll(() => {
  server?.close();
});

const open = async (page: Page) => {
  await page.goto(`${BASE}/workspace-demo/`);
  await expect(page.locator(".sb")).toBeVisible();
};

test("opens signed in to Acme, with the demo banner and the sample workspaces", async ({ page }) => {
  await open(page);
  const banner = page.getByRole("region", { name: "Demo" });
  await expect(banner).toContainText("Demo: runs in your browser, nothing is saved.");
  await expect(banner.locator("code")).toContainText("docker run");
  await expect(page.locator(".sb").getByText("General")).toBeVisible();
  await expect(page.locator(".sb").getByText("Welcome")).toBeVisible();
  await expect(page.getByText("Launch budget").first()).toBeVisible();
});

test("New spreadsheet opens an empty grid in app mode, and a cell takes typing", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "New" }).first().click();
  await page.getByRole("menu", { name: "New" }).getByRole("menuitem", { name: /^Spreadsheet/ }).click();
  await expect(page.locator(".file-page .cv-t .cname")).toHaveText("Untitled spreadsheet");
  const ed = page.frameLocator("iframe.editor-frame");
  await expect(ed.locator(".ocsh-full")).toBeVisible({ timeout: 20_000 });
  // `chrome = "host"`: the Workspace header is the only one.
  await expect(ed.locator(".wsp > .top")).toHaveCount(0);
  const a1 = ed.locator(".ocsh-grid").first().locator('[data-r="0"][data-c="0"]');
  await expect(a1).toHaveText("");
  await a1.click();
  await page.keyboard.type("Hello demo");
  await page.keyboard.press("Enter");
  await expect(a1).toHaveText("Hello demo");
});

test("a sample whiteboard opens as the full board", async ({ page }) => {
  await open(page);
  await page.locator(".mn").getByText("Launch plan board").first().click();
  const ed = page.frameLocator("iframe.editor-frame");
  await expect(ed.locator(".ocbd.ocbd-full")).toBeVisible({ timeout: 20_000 });
});

test("the share dialog turns on a public link", async ({ page }) => {
  await open(page);
  await page.locator(".mn").getByText("Launch budget").first().click();
  await page.locator(".file-page").getByRole("button", { name: /Share/ }).first().click();
  const dialog = page.getByRole("dialog", { name: /Share/ });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel("General access").selectOption("public");
  await expect(dialog.getByLabel("Link expiry")).toBeVisible();
});

test("search finds a sample file by its text", async ({ page }) => {
  await open(page);
  await page.keyboard.press("ControlOrMeta+k");
  await page.getByRole("combobox", { name: "Search files" }).fill("catering");
  await expect(page.getByRole("listbox", { name: "Results" }).getByRole("option").first()).toContainText("Launch budget");
});

for (const scheme of ["light", "dark"] as const)
  test(`Home and the banner pass axe (WCAG 2.2 AA, ${scheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);
    const r = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze();
    expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`)).toEqual([]);
  });
