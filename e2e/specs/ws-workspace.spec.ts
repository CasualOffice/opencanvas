// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// OpenCanvas Workspace (ADR-085, docs/40): the real `opencanvas-workspace` binary (engine and
// Workspace on one port) driven through its web app. First run from the same machine, the typed
// New menu (13a), a spreadsheet and a whiteboard file in app view with no editor top bar
// (13c, 13d, FTY-03/04), search, a passkey added and used with Chromium's virtual
// authenticator (WS-06), and the phone layout (10a).
//
// Needs `opencanvas-workspace` built (release, or E2E_WORKSPACE_BIN) and both web apps built:
//   cargo build --release -p oc-workspace
//   pnpm --filter @opencanvas/editor build && pnpm --filter @opencanvas/workspace build
import { spawn, type ChildProcess } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { ROOT, port } from "../env";

const BASE = `http://localhost:${port(8290)}`;
let child: ChildProcess | null = null;

function binary(): string | null {
  const target = process.env.CARGO_TARGET_DIR ? path.resolve(ROOT, process.env.CARGO_TARGET_DIR) : path.join(ROOT, "target");
  const candidates = [process.env.E2E_WORKSPACE_BIN, path.join(target, "release/opencanvas-workspace")].filter(Boolean) as string[];
  return candidates.find((p) => fs.existsSync(p)) ?? null;
}

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  const bin = binary();
  test.skip(!bin, "opencanvas-workspace is not built (cargo build --release -p oc-workspace)");
  const data = fs.mkdtempSync(path.join(os.tmpdir(), "oc-ws-e2e-"));
  const log = fs.openSync(path.join(data, "log.txt"), "w");
  child = spawn(bin!, [], {
    env: {
      ...process.env,
      WS_DATA_DIR: data,
      WS_BIND: `127.0.0.1:${port(8290)}`,
      WS_WEB_DIR: path.join(ROOT, "web/packages/workspace/dist"),
      OC_WEB_DIR: path.join(ROOT, "web/packages/editor/dist"),
      DATABASE_URL: "",
      REDIS_URL: "",
      OC_HOSTS_FILE: "",
    },
    stdio: ["ignore", log, log],
  });
  for (let i = 0; i < 300; i++) {
    const ok = await fetch(`${BASE}/api/ws/healthz`).then((r) => r.ok, () => false);
    if (ok) return;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`opencanvas-workspace did not start; see ${data}/log.txt`);
});

test.afterAll(() => {
  child?.kill("SIGTERM");
});

const newFile = async (page: Page, type: string) => {
  await page.goto(`${BASE}/ws/`);
  await page.getByRole("button", { name: "New", exact: true }).first().click();
  await expect(page.getByRole("menu", { name: "New" })).toBeVisible();
  await page.getByRole("menuitem", { name: new RegExp(`^${type}`) }).click();
  await expect(page.locator(".file-page")).toBeVisible();
  return page.frameLocator("iframe.editor-frame");
};

test("first run from the same machine needs no setup code and lands on Home", async ({ page }) => {
  await page.goto(`${BASE}/`);
  await expect(page.getByRole("heading", { name: "Name your organisation" })).toBeVisible();
  await page.getByLabel("Organisation name").fill("Acme");
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByLabel("Your name").fill("Priya Nair");
  await page.getByLabel("E-mail").fill("priya@acme.example");
  await page.getByLabel("Password").fill("plum orbit lantern");
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("button", { name: "Finish setup" }).click();
  await expect(page.getByRole("heading", { name: "Acme is ready" })).toBeVisible();
  await page.getByRole("button", { name: "Open Acme" }).click();
  await expect(page.getByRole("heading", { name: /Priya/ })).toBeVisible();
  await expect(page.locator(".sb").getByText("Welcome")).toBeVisible();
});

test.describe("signed in", () => {
  test.beforeEach(async ({ page }) => {
    await page.goto(`${BASE}/ws/signin`);
    // Wait for either Home or the sign-in form; checking before the page rendered skipped sign-in.
    await page.locator(".sb, #si-e").first().waitFor({ timeout: 15_000 });
    if (await page.locator("#si-e").isVisible()) {
      await page.locator("#si-e").fill("priya@acme.example");
      await page.locator("#si-p").fill("plum orbit lantern");
      await page.getByRole("button", { name: "Sign in", exact: true }).click();
    }
    await expect(page.locator(".sb")).toBeVisible();
  });

  test("the New menu offers the four file types (13a)", async ({ page }) => {
    await page.getByRole("button", { name: "New", exact: true }).first().click();
    const items = page.getByRole("menu", { name: "New" }).getByRole("menuitem");
    await expect(items.nth(0)).toContainText("Document");
    await expect(items.nth(1)).toContainText("Spreadsheet");
    await expect(items.nth(2)).toContainText("Whiteboard");
    await expect(items.nth(3)).toContainText("Database");
  });

  test("a spreadsheet file opens as the full grid, with no editor header and no way back (13c)", async ({ page }) => {
    const ed = await newFile(page, "Spreadsheet");
    await expect(ed.locator(".ocsh-full")).toBeVisible({ timeout: 15_000 });
    await expect(ed.getByRole("button", { name: "Close" })).toHaveCount(0);
    await expect(ed.getByRole("button", { name: "Open full screen" })).toHaveCount(0);
    await expect(ed.locator(".dhead")).toBeHidden();
    // `[host.editor] chrome = "host"`: the Workspace header is the only one.
    await expect(ed.locator(".wsp > .top")).toHaveCount(0);
    await expect(page.locator(".file-page .cv-t .cname")).toHaveText("Untitled spreadsheet");
  });

  test("a whiteboard file opens as the full board (13d)", async ({ page }) => {
    const ed = await newFile(page, "Whiteboard");
    await expect(ed.locator(".ocbd.ocbd-full")).toBeVisible({ timeout: 15_000 });
    await expect(ed.getByRole("button", { name: "Exit full screen" })).toHaveCount(0);
  });

  test("search finds a sample document by its title (6a)", async ({ page }) => {
    await page.keyboard.press("ControlOrMeta+k");
    await page.getByRole("combobox", { name: "Search files" }).fill("meeting");
    await expect(page.getByRole("listbox", { name: "Results" }).getByRole("option").first()).toContainText("Meeting notes");
  });

  test("add a passkey, sign out, and sign in with it (WS-06)", async ({ page, context }) => {
    const cdp = await context.newCDPSession(page);
    await cdp.send("WebAuthn.enable");
    await cdp.send("WebAuthn.addVirtualAuthenticator", {
      options: { protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
    });
    await page.goto(`${BASE}/ws/me/security`);
    await page.getByRole("button", { name: "Add a passkey" }).click();
    await expect(page.locator(".sec-r", { hasText: "Added" }).first()).toBeVisible();
    await page.locator("main").getByRole("button", { name: "Sign out", exact: true }).click();
    await page.waitForURL(/\/ws\/signin/);
    // The virtual authenticator answers the autofill (conditional) request by itself; without
    // it, the button asks explicitly. Either way the passkey alone signs Priya in.
    const button = page.getByRole("button", { name: "Sign in with a passkey" });
    await expect(page.locator(".sb").or(button)).toBeVisible();
    if (await button.isVisible()) await button.click({ timeout: 3_000 }).catch(() => {});
    await expect(page.locator(".sb")).toBeVisible();
    await expect(page.locator(".sb-f .who b")).toHaveText("Priya Nair");
  });

  test("connect an AI app: the copied configuration works, the page says so, and disconnecting ends it (AP-12)", async ({ page, context }) => {
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    await page.goto(`${BASE}/ws/me/ai-apps`);
    await expect(page.getByText("No apps connected")).toBeVisible();
    await page.getByRole("button", { name: "Connect an app" }).click();
    await page.getByLabel("Name").fill("Laptop assistant");
    await page.getByText("Read only", { exact: true }).click();
    await page.getByRole("button", { name: "30 days" }).click();
    await page.getByRole("button", { name: "Continue" }).click();
    const dlg = page.getByRole("dialog", { name: "Add it to Laptop assistant" });
    await expect(dlg.getByRole("status")).toHaveText("Waiting for the app to connect");
    await dlg.getByRole("button", { name: "Copy" }).click();
    const conf = JSON.parse(await page.evaluate(() => navigator.clipboard.readText())).mcpServers.opencanvas;
    // A stray click beside the dialog must not lose a token that is shown only once.
    await page.mouse.click(5, 5);
    await expect(dlg).toBeVisible();
    const list = () =>
      fetch(conf.url, {
        method: "POST",
        headers: { ...conf.headers, "content-type": "application/json", accept: "application/json, text/event-stream" },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
      });
    const r = await list();
    expect(r.status).toBe(200);
    expect(await r.text()).not.toContain('"canvas_create"');
    await expect(dlg.getByRole("status")).toHaveText("Connected", { timeout: 10_000 });
    await dlg.getByRole("button", { name: "Done" }).click();
    const row = page.getByRole("row", { name: /Laptop assistant/ });
    await expect(row).toContainText("Read only");
    await expect(page.locator("body")).not.toContainText("ocp_");
    await page.getByRole("button", { name: "Actions for Laptop assistant" }).click();
    await page.getByRole("menuitem", { name: "Disconnect" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Disconnect" }).click();
    await expect(page.getByText("No apps connected")).toBeVisible();
    expect(await page.evaluate(() => fetch("/api/ws/me/ai-tokens").then((x) => x.json()).then((x) => x.tokens.length))).toBe(0);
  });

  test("the phone layout has the bottom bar (10a)", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(`${BASE}/ws/`);
    const dock = page.getByRole("navigation", { name: "Main" });
    await expect(dock).toBeVisible();
    await expect(dock.getByRole("button", { name: "New", exact: true })).toBeVisible();
    await expect(page.locator(".app > .sb")).toBeHidden();
  });
});

// Site screenshots (WS-24): `WS_SHOTS=<dir>` writes light and dark captures of Home, a spreadsheet
// file, a whiteboard file and the share dialog, at 1440 × 900 and device scale 2, for
// `python3 tools/build-site.py --screens <dir>`. Skipped in normal runs.
test("site screenshots", async ({ browser }) => {
  const dir = process.env.WS_SHOTS;
  test.skip(!dir, "set WS_SHOTS to capture the site screenshots");
  for (const scheme of ["light", "dark"] as const) {
    const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2, colorScheme: scheme });
    const page = await ctx.newPage();
    await page.goto(`${BASE}/ws/signin`);
    // Wait for either Home or the sign-in form; checking before the page rendered skipped sign-in.
    await page.locator(".sb, #si-e").first().waitFor({ timeout: 15_000 });
    if (await page.locator("#si-e").isVisible()) {
      await page.locator("#si-e").fill("priya@acme.example");
      await page.locator("#si-p").fill("plum orbit lantern");
      await page.getByRole("button", { name: "Sign in", exact: true }).click();
    }
    await expect(page.locator(".sb")).toBeVisible();
    await page.waitForTimeout(800);
    await page.screenshot({ path: path.join(dir!, `${scheme}-workspace-home.png`) });
    let ed = await newFile(page, "Spreadsheet");
    await expect(ed.locator(".ocsh-full")).toBeVisible({ timeout: 15_000 });
    await page.waitForTimeout(1500);
    await page.screenshot({ path: path.join(dir!, `${scheme}-workspace-sheet.png`) });
    ed = await newFile(page, "Whiteboard");
    await expect(ed.locator(".ocbd.ocbd-full")).toBeVisible({ timeout: 15_000 });
    await page.waitForTimeout(1500);
    await page.screenshot({ path: path.join(dir!, `${scheme}-workspace-board.png`) });
    await page.locator(".file-page").getByRole("button", { name: /Share/ }).first().click();
    await expect(page.getByRole("dialog").first()).toBeVisible();
    await page.waitForTimeout(600);
    await page.screenshot({ path: path.join(dir!, `${scheme}-workspace-share.png`) });
    // Priya's own AI app writes a page over MCP while she watches (docs/45).
    const made = await page.evaluate(async (name) => {
      const r = await fetch("/api/ws/me/ai-tokens", {
        method: "POST",
        headers: { "content-type": "application/json", "x-requested-with": "opencanvas-workspace" },
        body: JSON.stringify({ name, readOnly: false, days: 1 }),
      });
      return (await r.json()) as { token: string };
    }, `Nova ${scheme}`);
    const mcp = async (name: string, args: Record<string, unknown>) => {
      const r = await fetch(`${BASE}/mcp/workspace`, {
        method: "POST",
        headers: { "content-type": "application/json", authorization: `Bearer ${made.token}` },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }),
      });
      const v = (await r.json()) as { result: { isError?: boolean; content: { text: string }[]; structuredContent: Record<string, any> } };
      if (v.result.isError) throw new Error(v.result.content[0].text);
      return v.result.structuredContent;
    };
    const file = await mcp("canvas_create", {
      title: "Office move: three sites",
      markdown: "Priya asked for a short comparison before Thursday's meeting.",
      outline: [
        { heading: "How the sites compare", intent: "Seats, rent and move-in date for three sites" },
        { heading: "What could change the answer", intent: "Risks to check with legal" },
        { heading: "Next steps", intent: "Who does what before Thursday" },
      ],
    });
    await page.goto(file.url);
    const pad = page.frameLocator("iframe").first();
    await expect(pad.locator(".ProseMirror h2").nth(2)).toBeVisible({ timeout: 15_000 });
    await page.waitForTimeout(1200);
    await mcp("canvas_write", {
      fileId: file.fileId,
      sectionId: file.sections[0].sectionId,
      markdown: "Harbour Street has the most seats and is free first.\n\n| Site | Seats | Rent a month | Free from |\n|---|---|---|---|\n| Harbour Street | 64 | 41,000 | 1 March |\n| Mill Lane | 48 | 36,500 | 1 April |\n| Station Road | 52 | 39,000 | 15 May |",
    });
    await expect.poll(() => pad.locator(".ProseMirror").evaluate((e) => (e as HTMLElement).innerText), { timeout: 20_000, intervals: [100] }).toContain("Mill Lane");
    await page.waitForTimeout(150);
    await page.screenshot({ path: path.join(dir!, `${scheme}-ai-writing.png`) });
    await ctx.close();
  }
});
