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
  await page.getByRole("button", { name: "New", exact: true }).first().click();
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

// WSUX-01 (owner, P0): no browser dialogs anywhere. prompt, confirm and alert are stubbed to
// record a call; every flow that used one now runs in an in-app dialog.
const noBrowserDialogs = async (page: Page) => {
  await page.addInitScript(() => {
    const w = window as unknown as { __dialogs: string[] } & Record<string, unknown>;
    w.__dialogs = [];
    for (const k of ["prompt", "confirm", "alert"]) w[k] = (m?: string) => (w.__dialogs.push(`${k}: ${m}`), null);
  });
};
const dialogsCalled = (page: Page) => page.evaluate(() => (window as unknown as { __dialogs: string[] }).__dialogs);

test("WSUX-01: the source never calls prompt, confirm or alert", () => {
  const dir = path.join(ROOT, "web/packages/workspace/src");
  const bad = fs
    .readdirSync(dir)
    .filter((f) => /\.tsx?$/.test(f))
    .flatMap((f) => fs.readFileSync(path.join(dir, f), "utf8").split("\n").map((l, i) => [f, i + 1, l] as const))
    .filter(([, , l]) => /(^|[^\w.])(window\.)?(prompt|confirm|alert)\s*\(/.test(l) && !/^\s*(\/\/|\/?\*)/.test(l))
    .map(([f, n, l]) => `${f}:${n}: ${l.trim()}`);
  expect(bad).toEqual([]);
});

test("WSUX-01: New folder, Rename and Move to Trash use in-app dialogs, with inline validation and Undo", async ({ page }) => {
  await noBrowserDialogs(page);
  await open(page);
  await page.getByRole("button", { name: "New", exact: true }).first().click();
  await page.getByRole("menu", { name: "New" }).getByRole("menuitem", { name: "Folder" }).click();
  const nf = page.getByRole("dialog", { name: "New folder" });
  await expect(nf).toBeVisible();
  await nf.getByRole("textbox", { name: "Name" }).fill("");
  await page.keyboard.press("Enter");
  await expect(nf.getByText("Give it a name.")).toBeVisible();
  await nf.getByRole("textbox", { name: "Name" }).fill("Specs");
  await page.keyboard.press("Enter");
  await expect(nf).toHaveCount(0);
  await expect(page.locator(".sb").getByText("Specs")).toBeVisible();
  await expect(page.locator(".mn-t .cname")).toHaveText("Specs");

  await page.locator(".sb").getByRole("link", { name: "Home" }).click();
  await page.locator(".mn").getByText("Sprint 42 planning").first().click();
  await page.locator(".file-page").getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  const rn = page.getByRole("dialog", { name: "Rename" });
  await expect(rn.getByRole("textbox", { name: "Name" })).toHaveValue("Sprint 42 planning");
  await page.keyboard.press("Escape");
  await expect(rn).toHaveCount(0);
  await page.locator(".file-page").getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Rename" }).click();
  await rn.getByRole("textbox", { name: "Name" }).fill("Sprint 43 planning");
  await page.keyboard.press("Enter");
  await expect(page.locator(".file-page .cv-t .cname")).toHaveText("Sprint 43 planning");

  await page.locator(".file-page").getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Move to Trash" }).click();
  const toast = page.locator(".app-toast");
  await expect(toast).toContainText("moved to Trash");
  await toast.getByRole("button", { name: "Undo" }).click();
  await page.locator(".sb").getByRole("link", { name: "Trash" }).click();
  await expect(page.getByRole("heading", { name: "Trash" })).toBeVisible();
  await expect(page.locator(".mn")).not.toContainText("Sprint 43 planning");
  expect(await dialogsCalled(page)).toEqual([]);
});

test("WSUX-01: New team and Add person use in-app dialogs", async ({ page }) => {
  await noBrowserDialogs(page);
  await page.goto(`${BASE}/workspace-demo/#/admin/members`);
  await page.getByRole("tab", { name: /Teams/ }).click();
  await page.getByRole("button", { name: "New team" }).click();
  const nt = page.getByRole("dialog", { name: "New team" });
  await nt.getByRole("textbox", { name: "Name" }).fill("Support");
  await nt.getByRole("button", { name: "Create" }).click();
  await expect(page.locator(".tbl")).toContainText("Support");
  await page.getByRole("row", { name: /Support/ }).getByRole("button", { name: "Add person" }).click();
  const ap = page.getByRole("dialog", { name: "Add to Support" });
  await ap.getByRole("button", { name: "Add" }).click();
  await expect(ap.getByText("Pick someone.")).toBeVisible();
  await ap.getByLabel("Person").selectOption({ label: "Ravi Menon · ravi@acme.example" });
  await ap.getByRole("button", { name: "Add" }).click();
  await expect(page.getByRole("row", { name: /Support/ })).toContainText("Ravi Menon");
  expect(await dialogsCalled(page)).toEqual([]);
});

// WSUX-02 (owner): context menus on files, folders, workspaces, sidebar items and empty space;
// the same menu from the ⋯ button, Shift+F10 and a long press on the phone.
const FILE_ITEMS = ["Open", "Open in new tab", "Rename", "Move to…", "Duplicate", "Add to favourites", "Share", "Copy link", "Download", "Move to Trash"];

test("WSUX-02: right-click a file card, a folder, a workspace, a sidebar item and empty space", async ({ page }) => {
  await noBrowserDialogs(page);
  await open(page);
  const budget = page.locator(".cg .card").filter({ hasText: "Launch budget" });
  await budget.click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Launch budget" });
  await expect(menu.getByRole("menuitem")).toHaveText(FILE_ITEMS);
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);

  // Move to…: into the Design folder.
  await budget.click({ button: "right" });
  await menu.getByRole("menuitem", { name: "Move to…" }).click();
  const mv = page.getByRole("dialog", { name: "Move “Launch budget”" });
  await mv.getByLabel("Destination").selectOption({ label: "General › Design" });
  await mv.getByRole("button", { name: "Move" }).click();
  await expect(budget).toContainText("General › Design");

  // A folder in the sidebar.
  await page.locator(".sb").getByRole("treeitem", { name: "General" }).focus();
  await page.keyboard.press("ArrowRight");
  await page.locator(".sb").getByRole("treeitem", { name: "Planning" }).click({ button: "right" });
  const fm = page.getByRole("menu", { name: "Planning" });
  await expect(fm.getByRole("menuitem", { name: "Rename" })).toBeVisible();
  await expect(fm.getByRole("menuitem", { name: "Move to Trash" })).toBeVisible();
  await page.keyboard.press("Escape");

  // A workspace and a plain sidebar item.
  await page.locator(".sb").getByRole("treeitem", { name: "Welcome" }).click({ button: "right" });
  await expect(page.getByRole("menu", { name: "Welcome" }).getByRole("menuitem", { name: "New folder" })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.locator(".sb").getByRole("link", { name: "Recent" }).click({ button: "right" });
  await expect(page.getByRole("menu", { name: "Recent" }).getByRole("menuitem")).toHaveText(["Open", "Open in new tab"]);
  await page.keyboard.press("Escape");

  // Empty space in the main area: New…
  const box = (await page.locator(".mn-b").boundingBox())!;
  await page.mouse.click(box.x + box.width - 20, box.y + box.height - 20, { button: "right" });
  const em = page.getByRole("menu", { name: "New" });
  await expect(em.getByRole("menuitem", { name: /^Document/ })).toBeVisible();
  await expect(em.getByRole("menuitem", { name: /^Folder/ })).toBeVisible();
  await page.keyboard.press("Escape");
  expect(await dialogsCalled(page)).toEqual([]);
});

test("WSUX-02: the ⋯ button and Shift+F10 open the same menu; keys move and Escape returns focus", async ({ page }) => {
  await open(page);
  const more = page.locator(".cg").getByRole("button", { name: "Actions for Launch plan board" });
  await more.click();
  const menu = page.getByRole("menu", { name: "Launch plan board" });
  await expect(menu.getByRole("menuitem").first()).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "Open in new tab" })).toBeFocused();
  await page.keyboard.press("End");
  await expect(menu.getByRole("menuitem", { name: "Move to Trash" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(more).toBeFocused();

  await page.locator(".cg .card").filter({ hasText: "Product backlog" }).locator("a.card-a").focus();
  await page.keyboard.press("Shift+F10");
  await expect(page.getByRole("menu", { name: "Product backlog" })).toBeVisible();
  await page.getByRole("menuitem", { name: "Add to favourites" }).click();
  await expect(page.locator(".sb").getByRole("link", { name: /Favourites/ })).toContainText("2");
});

test("WSUX-02: a long press on the phone opens the menu", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  const page = await ctx.newPage();
  await page.goto(`${BASE}/workspace-demo/#/w/w_general`);
  const card = page.locator(".cg .card").filter({ hasText: "Launch budget" }).locator("a.card-a");
  await expect(card).toBeVisible();
  const b = (await card.boundingBox())!;
  const at = { pointerType: "touch", clientX: b.x + 30, clientY: b.y + 30, bubbles: true, isPrimary: true, pointerId: 1 };
  await card.dispatchEvent("pointerdown", at);
  await page.waitForTimeout(700);
  await card.dispatchEvent("pointerup", at);
  await expect(page.getByRole("menu", { name: "Launch budget" })).toBeVisible();
  await ctx.close();
});

// Batch 2 (docs/43): P0 and P1 defects.
const axe = (page: Page) => new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze().then((r) => r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`));

test("WSUX-03: ⌘K results are visible, not just counted", async ({ page }) => {
  await open(page);
  await page.keyboard.press("ControlOrMeta+k");
  await page.getByRole("combobox", { name: "Search files" }).fill("launch");
  const first = page.getByRole("listbox", { name: "Results" }).getByRole("option").first();
  await expect(first).toBeVisible();
  expect((await first.boundingBox())!.height).toBeGreaterThan(30);
  const list = (await page.getByRole("listbox", { name: "Results" }).boundingBox())!;
  expect(list.height).toBeGreaterThan(60);
});

test("WSUX-04, WSUX-05: on the phone a file's header shows its name and folder, presence as a count, and a named Share", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const page = await ctx.newPage();
  await page.goto(`${BASE}/workspace-demo/#/c/c_sprint`);
  const head = page.locator(".file-page .cv-t");
  const name = head.locator(".cname");
  await expect(name).toHaveText("Sprint 42 planning");
  await expect(name).toBeInViewport({ ratio: 0.6 });
  await expect(head.locator(".ph-par")).toHaveText("Planning");
  await expect(head.getByRole("button", { name: "Share" })).toBeVisible();
  await expect(head.locator(".pres-n")).toBeVisible({ timeout: 20_000 });
  await expect(head.locator(".stack")).toBeHidden();
  await ctx.close();
});

test("WSUX-06: the share dialog does not offer you a role menu on yourself", async ({ page }) => {
  await page.goto(`${BASE}/workspace-demo/#/c/c_sprint`);
  await page.locator(".file-page").getByRole("button", { name: "Share" }).click();
  const dialog = page.getByRole("dialog", { name: /Share/ });
  await expect(dialog.getByText("Priya Shah (you)")).toBeVisible();
  await expect(dialog.getByRole("combobox", { name: "Role for Priya Shah" })).toHaveCount(0);
  await expect(dialog.locator(".shr").first()).toContainText("Full access");
});

test("WSUX-08: Members passes axe in the dark theme", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto(`${BASE}/workspace-demo/#/admin/members`);
  await expect(page.getByRole("row", { name: /Asha Rao/ })).toBeVisible();
  expect(await axe(page)).toEqual([]);
});

test("WSUX-10: a spreadsheet opens with the sidebar collapsed; ⌘\\ shows it", async ({ page }) => {
  await page.goto(`${BASE}/workspace-demo/#/c/c_budget`);
  await expect(page.locator(".file-page .cv-t .cname")).toHaveText("Launch budget");
  await expect(page.locator(".app > .sb")).toBeHidden();
  await page.keyboard.press("ControlOrMeta+Backslash");
  await expect(page.locator(".app > .sb")).toBeVisible();
  await page.locator(".sb").getByRole("link", { name: "Home" }).click();
  await page.locator(".mn").getByText("Sprint 42 planning").first().click();
  await expect(page.locator(".app > .sb")).toBeVisible();
});

test("WSUX-12: a starred file's star is filled", async ({ page }) => {
  await open(page);
  const star = page.locator(".cg .card").filter({ hasText: "Sprint 42 planning" }).getByRole("button", { name: "Favourite" });
  await expect(star).toHaveAttribute("aria-pressed", "true");
  expect(await star.locator("svg").evaluate((s) => getComputedStyle(s).fill)).not.toBe("none");
});

test("WSUX-13: demo Settings › Backups shows the backup page", async ({ page }) => {
  await page.goto(`${BASE}/workspace-demo/#/admin/settings`);
  await page.getByRole("navigation", { name: "Settings pages" }).getByRole("button", { name: "Backups" }).click();
  await expect(page.getByRole("button", { name: "Back up now" })).toBeVisible();
  await expect(page.getByText("MySQL")).toHaveCount(0);
});

test("WSUX-14: opening a file does not mark it as edited", async ({ page }) => {
  await open(page);
  const card = page.locator(".cg .card").filter({ hasText: "Launch plan board" });
  await expect(card).toContainText("Ravi");
  await card.locator("a.card-a").click();
  await expect(page.locator(".file-page .cv-t .cname")).toHaveText("Launch plan board");
  // A whiteboard opens with the sidebar collapsed (WSUX-10); bring it back to go Home.
  await page.getByRole("button", { name: "Show or hide the sidebar" }).click();
  await page.locator(".sb").getByRole("link", { name: "Home" }).click();
  await expect(page.locator(".cg .card").filter({ hasText: "Launch plan board" })).toContainText("Ravi");
});

// Batch 3 (docs/43): Home, the sidebar and the keyboard against 3a, 10a and 12.
test("WSUX-09: phone Home is 10a: search field, Continue row, Favourites and Recent, no second bar", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const page = await ctx.newPage();
  await page.goto(`${BASE}/workspace-demo/#/`);
  const home = page.locator(".ph-home");
  await expect(home).toBeVisible();
  await expect(page.locator(".mn-t")).toBeHidden();
  await expect(home.getByRole("button", { name: "Search files" })).toBeVisible();
  await expect(home.getByRole("heading", { name: "Continue" })).toBeVisible();
  await expect(home.getByRole("heading", { name: "Favourites" })).toBeVisible();
  await expect(home.locator(".ph-fav").getByRole("link", { name: /Sprint 42 planning/ })).toBeVisible();
  await expect(home.getByRole("heading", { name: "Recent" })).toBeVisible();
  // The checklist's close button sits in its top row.
  const chk = (await page.locator(".chkl").boundingBox())!;
  const x = (await page.getByRole("button", { name: "Dismiss checklist" }).boundingBox())!;
  expect(x.y - chk.y).toBeLessThan(40);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
  await home.getByRole("button", { name: "Search files" }).click();
  await expect(page.getByRole("combobox", { name: "Search files" })).toBeFocused();
  await ctx.close();
});

test("WSUX-15: the sidebar makes a new workspace and opens templates", async ({ page }) => {
  await open(page);
  await page.locator(".sb").getByRole("button", { name: "New workspace" }).click();
  const d = page.getByRole("dialog", { name: "New workspace" });
  await d.getByRole("textbox", { name: "Name" }).fill("Marketing");
  await page.keyboard.press("Enter");
  await expect(page.locator(".sb").getByRole("treeitem", { name: "Marketing" })).toBeVisible();
  await expect(page.locator(".mn-t .cname")).toHaveText("Marketing");
  await page.locator(".sb").getByRole("button", { name: "Templates" }).click();
  await expect(page.getByRole("dialog", { name: "New from a template" })).toBeVisible();
});

test("WSUX-16, WSUX-17: Home sorts by name and has the notifications bell", async ({ page }) => {
  await open(page);
  await expect(page.locator(".mn-t").getByRole("link", { name: /Notifications/ })).toBeVisible();
  await page.getByLabel("Sort").selectOption("name");
  await expect(page.locator(".cg .card .card-b b > span:last-child")).toHaveText(["Launch budget", "Launch plan board", "Product backlog", "Sprint 42 planning"]);
  await page.getByLabel("Sort").selectOption("created");
  await expect(page.locator(".cg .card")).toHaveCount(4);
});

test("WSUX-18: the sidebar is an ARIA tree with arrow keys, and shows the open file's folder", async ({ page }) => {
  await open(page);
  const tree = page.getByRole("tree", { name: "Workspaces" });
  const general = tree.getByRole("treeitem", { name: "General" });
  await general.focus();
  await expect(general).toHaveAttribute("aria-expanded", "false");
  await page.keyboard.press("ArrowRight");
  await expect(general).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("ArrowDown");
  await expect(tree.getByRole("treeitem", { name: "Planning" })).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(general).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(general).toHaveAttribute("aria-expanded", "false");
  await page.keyboard.press("ArrowDown");
  await expect(tree.getByRole("treeitem", { name: "Welcome" })).toBeFocused();
  await page.goto(`${BASE}/workspace-demo/#/c/c_board`);
  await expect(page.locator(".file-page .cv-t .cname")).toHaveText("Launch plan board");
  await page.getByRole("button", { name: "Show or hide the sidebar" }).click();
  await expect(tree.getByRole("treeitem", { name: "Design" })).toHaveAttribute("aria-current", "location");
});

test("WSUX-19: G then F goes to Favourites; S stars the focused card", async ({ page }) => {
  await open(page);
  await page.locator(".mn-h h2").click();
  await page.keyboard.press("g");
  await page.keyboard.press("f");
  await expect(page.getByRole("heading", { name: "Favourites", level: 2 })).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("h");
  await expect(page.locator(".mn-t .cname")).toHaveText("Home");
  const card = page.locator(".cg .card").filter({ hasText: "Launch budget" });
  await card.locator("a.card-a").focus();
  await page.keyboard.press("s");
  await expect(card.getByRole("button", { name: "Favourite" })).toHaveAttribute("aria-pressed", "true");
});

// Batch 4 (docs/43): dialogs, admin pages and wording against 3b, 5a, 8a and 9a.
test("WSUX-21: the share dialog has a Share button, people in their own colours and a way to the inherited source", async ({ page }) => {
  await page.goto(`${BASE}/workspace-demo/#/c/c_sprint`);
  await page.locator(".file-page").getByRole("button", { name: "Share" }).click();
  const d = page.getByRole("dialog", { name: /Share/ });
  await expect(d.getByText("Priya Shah (you)")).toBeVisible();
  const colours = await d.locator(".shr .av").evaluateAll((els) => new Set(els.map((e) => getComputedStyle(e).backgroundColor)).size);
  expect(colours).toBeGreaterThan(1);
  await expect(d.getByRole("link", { name: "Change in workspace" })).toBeVisible();
  await d.getByLabel("Add people, teams or e-mails").fill("ravi");
  await d.getByRole("button", { name: "Share", exact: true }).click();
  await expect(d.locator(".shr").filter({ hasText: "Ravi Menon" })).toBeVisible();
});

test("WSUX-22: the template dialog picks where to create, and templates show their type", async ({ page }) => {
  await open(page);
  await expect(page.locator(".sb").getByRole("treeitem", { name: "General" })).toBeVisible();
  await page.keyboard.press("c");
  const d = page.getByRole("dialog", { name: "New from a template" });
  await expect(d.getByRole("button", { name: /Sprint 42 planning/ })).toContainText("Document");
  await d.getByLabel("Where").selectOption({ label: "General › Design" });
  await d.getByRole("button", { name: /Blank spreadsheet/ }).click();
  await d.getByRole("button", { name: "Create" }).click();
  await expect(page.locator(".file-page .cv-t .ph-title .cname")).toHaveText("Untitled spreadsheet");
  await page.goto(`${BASE}/workspace-demo/#/f/f_design`);
  await expect(page.locator(".cg .card").filter({ hasText: "Untitled spreadsheet" })).toBeVisible();
});

test("WSUX-23: settings pages have icons, in 9a's order", async ({ page }) => {
  await page.goto(`${BASE}/workspace-demo/#/admin/settings`);
  const nav = page.getByRole("navigation", { name: "Settings pages" }).getByRole("button");
  await expect(nav).toHaveText(["General", "Branding", "Sign-in", "Sharing", "Storage", "E-mail", "Backups", "About"]);
  expect(await nav.evaluateAll((b) => b.every((x) => !!x.querySelector("svg")))).toBe(true);
});

test("WSUX-24, WSUX-34: phone Trash and Members keep their actions on screen; Members follows 8a", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const page = await ctx.newPage();
  await page.goto(`${BASE}/workspace-demo/#/trash`);
  await expect(page.getByRole("button", { name: "Restore" }).first()).toBeInViewport({ ratio: 1 });
  await page.goto(`${BASE}/workspace-demo/#/admin/members`);
  const row = page.getByRole("row", { name: /Asha Rao/ });
  await expect(row.getByRole("button", { name: "Actions for Asha Rao" })).toBeInViewport({ ratio: 1 });
  await row.getByRole("button", { name: "Actions for Asha Rao" }).click();
  await expect(page.getByRole("menu", { name: "Asha Rao" }).getByRole("menuitem", { name: "Suspend" })).toBeVisible();
  await page.keyboard.press("Escape");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
  await ctx.close();
  // Desktop: your own role is text, search and the role filter narrow the list.
  const p2 = await browser.newPage();
  await p2.goto(`${BASE}/workspace-demo/#/admin/members`);
  await expect(p2.getByRole("combobox", { name: "Role for Priya Shah" })).toHaveCount(0);
  await p2.getByRole("searchbox", { name: "Search members" }).fill("lin");
  await expect(p2.locator("tbody tr")).toHaveCount(1);
  await p2.getByRole("searchbox", { name: "Search members" }).fill("");
  await p2.getByLabel("Filter by role").selectOption("guest");
  await expect(p2.locator("tbody tr")).toHaveCount(1);
  await expect(p2.locator("tbody tr")).toContainText("Sam Ortiz");
  await p2.close();
});

// WSUX-27 (13c-13e): a typed file in app mode under the Workspace header has no title row of its own.
test("WSUX-27: spreadsheet, whiteboard and database files show no title row of their own", async ({ page }) => {
  await page.goto(`${BASE}/workspace-demo/#/c/c_budget`);
  let ed = page.frameLocator("iframe.editor-frame");
  await expect(ed.locator(".ocsh-full .ocsh-grid").first()).toBeVisible({ timeout: 20_000 });
  await expect(ed.locator(".ocsh-full .ocsh-tt")).toHaveCount(0);
  await expect(ed.locator(".ocsh-full .ocsh-h")).toHaveCount(0);
  await page.goto(`${BASE}/workspace-demo/#/c/c_board`);
  ed = page.frameLocator("iframe.editor-frame");
  await expect(ed.locator(".ocbd.ocbd-full")).toBeVisible({ timeout: 20_000 });
  await expect(ed.getByText("Whiteboard", { exact: true })).toHaveCount(0);
  await page.goto(`${BASE}/workspace-demo/#/c/c_backlog`);
  ed = page.frameLocator("iframe.editor-frame");
  await expect(ed.getByRole("tab", { name: /Table/ }).first()).toBeVisible({ timeout: 20_000 });
  await expect(ed.locator(".ocdb-h").first()).toBeHidden();
});

test("WSUX-24, WSUX-25: no page scrolls sideways at 320 px, and no table hides its actions", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: { width: 320, height: 700 } });
  const page = await ctx.newPage();
  const bad: string[] = [];
  for (const r of ["/", "/recent", "/favourites", "/trash", "/admin/members", "/admin/settings", "/inbox", "/me", "/me/security", "/me/ai-apps", "/w/w_general"]) {
    await page.goto(`${BASE}/workspace-demo/#${r}`);
    await page.waitForTimeout(300);
    const over = await page.evaluate(() => {
      const W = document.documentElement.clientWidth;
      return [...document.querySelectorAll<HTMLElement>(".mn button, .mn select, .stg-n .nv")]
        .filter((e) => e.getClientRects().length && !e.closest(".ph-cont"))
        .filter((e) => e.getBoundingClientRect().right > W + 1)
        .map((e) => (e.getAttribute("aria-label") || e.textContent || "").trim().slice(0, 30));
    });
    if (over.length) bad.push(`${r}: ${over.join(", ")}`);
  }
  expect(bad).toEqual([]);
  await ctx.close();
});

test("WSUX-28..32: wording: invites, the members-create line, the demo banner, inbox, checklist", async ({ browser }) => {
  const page = await browser.newPage();
  await page.goto(`${BASE}/workspace-demo/#/admin/members`);
  await page.getByRole("tab", { name: /Invites/ }).click();
  await expect(page.locator("tbody tr").first()).toContainText("Member");
  await expect(page.locator("tbody tr").first()).toContainText(/Expires (\d{1,2} \w{3}|\w{3} \d{1,2})/);
  await page.goto(`${BASE}/workspace-demo/#/admin/settings`);
  await expect(page.getByText("Off: only admins can.")).toHaveCount(0);
  await page.goto(`${BASE}/workspace-demo/#/inbox`);
  const joined = page.locator(".note-row").filter({ hasText: "joined Acme" });
  await expect(joined).toBeVisible();
  expect(await joined.evaluate((e) => e.tagName)).not.toBe("A");
  await page.goto(`${BASE}/workspace-demo/#/`);
  await expect(page.getByRole("region", { name: "Finish setting up" })).toContainText("Finish setting up Acme");
  await expect(page.getByRole("button", { name: "Choose sign-in methods" })).toBeVisible();
  await page.close();
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const ph = await ctx.newPage();
  await ph.goto(`${BASE}/workspace-demo/#/`);
  expect((await ph.getByRole("region", { name: "Demo" }).boundingBox())!.height).toBeLessThan(52);
  await ctx.close();
});

test("the sidebar collapses and opens from any page, and whiteboard files open with it collapsed", async ({ page }) => {
  await open(page);
  await expect(page.locator(".sb")).toBeVisible();
  await page.getByRole("button", { name: "Hide the sidebar" }).click();
  await expect(page.locator(".sb")).toBeHidden();
  await page.getByRole("button", { name: "Show the sidebar" }).click();
  await expect(page.locator(".sb")).toBeVisible();
  await page.getByText("Launch plan board").first().click();
  await expect(page.locator(".file-page")).toBeVisible();
  await expect(page.locator(".sb")).toBeHidden();
  // A sideways swipe cannot become browser Back: the page refuses horizontal overscroll.
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).overscrollBehaviorX)).toBe("none");
});

// ---------- AP-12: the person's own pages ----------

test("AP-12: You has three pages, and AI apps lists access, last use and end, and disconnects", async ({ page }) => {
  await page.goto(`${BASE}/workspace-demo/#/me`);
  const nav = page.getByRole("navigation", { name: "Your settings" });
  await expect(nav.getByRole("link")).toHaveText(["Profile", "Sign-in and security", "AI apps"]);
  await nav.getByRole("link", { name: "AI apps" }).click();
  await expect(page).toHaveURL(/#\/me\/ai-apps$/);
  const table = page.getByRole("table", { name: "Connected apps" });
  await expect(table.getByRole("row", { name: /Laptop assistant/ })).toContainText("Read and write");
  await expect(table.getByRole("row", { name: /Meeting notes/ })).toContainText(/Read only.*Ends in 5 days/);
  await expect(table.getByRole("row", { name: /Old desktop/ })).toContainText("Ended");
  // The demo has no server to connect to: the dialog says so and stays open.
  await page.getByRole("button", { name: "Connect an app" }).click();
  const dlg = page.getByRole("dialog", { name: "Connect an app" });
  await dlg.getByRole("button", { name: "Continue" }).click();
  await expect(dlg.getByRole("alert")).toHaveText("Name the app that will use it.");
  await dlg.getByLabel("Name").fill("Work laptop");
  await expect(dlg.getByRole("alert")).toHaveCount(0);
  await dlg.getByRole("button", { name: "Continue" }).click();
  await expect(dlg.getByRole("alert")).toContainText("Demo");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Actions for Old desktop" }).click();
  await page.getByRole("menuitem", { name: "Disconnect" }).click();
  await page.getByRole("dialog", { name: "Disconnect Old desktop?" }).getByRole("button", { name: "Disconnect" }).click();
  await expect(table.getByRole("row", { name: /Old desktop/ })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Connect an app" })).toBeFocused();
});

for (const scheme of ["light", "dark"] as const)
  test(`AP-12: the You pages and the connect dialog pass axe (${scheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    for (const [r, h] of [["/me", "Profile"], ["/me/security", "Sign-in and security"], ["/me/ai-apps", "AI apps"]]) {
      await page.goto(`${BASE}/workspace-demo/#${r}`);
      await expect(page.getByRole("heading", { name: h, exact: true })).toBeVisible();
      expect(await axe(page)).toEqual([]);
    }
    await page.getByRole("button", { name: "Connect an app" }).click();
    await expect(page.getByRole("dialog")).toBeVisible();
    expect(await axe(page)).toEqual([]);
  });

test("AP-12: a secondary button is not styled as a card, and nothing sits under the hide-sidebar button", async ({ page }) => {
  await page.goto(`${BASE}/workspace-demo/#/me`);
  const save = page.getByRole("button", { name: "Save" });
  await expect(save).toHaveCSS("margin-bottom", "0px");
  await expect(save).toHaveCSS("border-top-left-radius", "8px");
  await expect(page.locator(".sb .org svg")).toHaveCount(0);
});

test("AP-12: on the phone a setting's text is not squeezed beside its field", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const page = await ctx.newPage();
  await page.goto(`${BASE}/workspace-demo/#/admin/settings`);
  const box = await page.locator(".sec-r .m").first().boundingBox();
  expect(box!.width).toBeGreaterThan(250);
  // The apps are stacked here, so the table's column names go.
  await page.goto(`${BASE}/workspace-demo/#/me/ai-apps`);
  await expect(page.getByText("Laptop assistant")).toBeVisible();
  await expect(page.locator(".ap-h")).toBeHidden();
  await ctx.close();
});
