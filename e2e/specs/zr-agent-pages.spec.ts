// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// Agent pages (docs/45): Priya's own AI writes a page over MCP while she and Sam have it open.
// Real server, real host, two browsers; the host has no built-in assistant.
import crypto from "node:crypto";
import { expect, test, type Browser } from "@playwright/test";
import { HOST_RELOAD, OC } from "../env";
// The host calls AI "Nova" (`[host.ai] name`), whatever the app calls itself.
import { clickEndOf, editor, openFile, person, setAccess, type Person } from "../helpers";

const b64 = (v: unknown) => Buffer.from(JSON.stringify(v)).toString("base64url");
function token() {
  const now = Math.floor(Date.now() / 1000);
  const head = b64({ alg: "HS256", typ: "JWT" });
  const body = b64({
    iss: "sample-reload", aud: `${OC}/mcp/sample-reload`, sub: "u_priya", name: "Priya Shah", exp: now + 600, role: "edit",
    scope: "canvas:read canvas:comment canvas:write canvas:create", client_id: "app-e2e", client_name: "Some app",
  });
  return `${head}.${body}.${crypto.createHmac("sha256", "dev-secret-change-me").update(`${head}.${body}`).digest("base64url")}`;
}
async function mcp(name: string, args: Record<string, unknown>) {
  const r = await fetch(`${OC}/mcp/sample-reload`, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${token()}` },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }),
  });
  const v = (await r.json()) as { result: { isError?: boolean; content: { text: string }[]; structuredContent: Record<string, any> } };
  return { error: v.result.isError ? v.result.content[0].text : null, data: v.result.structuredContent };
}
async function page(browser: Browser) {
  const made = await mcp("canvas_create", {
    title: "Office move",
    outline: [
      { heading: "How the sites compare", intent: "Seats, rent and move-in date for three sites" },
      { heading: "Risks", intent: "What could change the answer" },
    ],
  });
  expect(made.error).toBeNull();
  const fileId = made.data.fileId as string;
  const priya = await person(browser, "u_priya");
  await setAccess(priya, fileId, "u_sam", "edit", HOST_RELOAD);
  const sam = await person(browser, "u_sam");
  await openFile(priya, fileId, HOST_RELOAD);
  await openFile(sam, fileId, HOST_RELOAD);
  const write = (i: number, markdown: string, more = {}) => mcp("canvas_write", { fileId, sectionId: made.data.sections[i].sectionId, markdown, ...more });
  return { fileId, priya, sam, write };
}
const button = (p: Person, name: string) => p.oc.getByRole("button", { name, exact: true });
const close = (...ps: Person[]) => Promise.all(ps.map((p) => p.ctx.close()));

test("a page fills in live; Keep ends it; a person's words only get suggestions", async ({ browser }) => {
  const { fileId, priya, sam, write } = await page(browser);
  const notes = priya.oc.locator(".ag-ph");
  await expect(notes).toHaveText(["Seats, rent and move-in date for three sites", "What could change the answer"]);
  await expect(priya.oc.getByText("Nova is writing, 0 of 2").first()).toBeVisible();
  await expect(sam.oc.getByRole("button", { name: /^Nova, working for Priya Shah/ })).toBeVisible();

  // Nova is shown, but only people are counted.
  await expect(priya.oc.getByText("2 people here now")).toBeVisible();

  await write(0, "| Site | Seats |\n|---|---|\n| Harbour Street | 64 |");
  await expect(editor(sam).locator("table")).toContainText("Harbour Street");
  // Nova has a cursor with its name, like a person.
  await expect(editor(sam).locator(".ag-caret")).toHaveText("Nova");
  await expect(notes).toHaveText(["What could change the answer"]);
  await expect(sam.oc.getByText("Nova is writing, 1 of 2").first()).toBeVisible();
  await write(1, "The lease may end sooner.");
  await mcp("run_finish", { fileId, summary: "Compared the sites" });

  await expect(notes).toHaveCount(0);
  await expect(priya.oc.getByText("Nova wrote 2 sections").first()).toBeVisible();
  await expect(button(sam, "Undo all")).toHaveCount(0);
  await button(priya, "Keep").click();
  await expect(button(priya, "Undo all")).toHaveCount(0);

  // Sam adds to Nova's text: from then on Nova can only suggest there.
  await clickEndOf(sam, "The lease may end sooner.");
  await sam.page.keyboard.type(" Ask legal.");
  await expect(editor(priya)).toContainText(/Ask legal\./);
  const s = await write(1, "No risks.", { replace: true, mode: "direct" });
  expect(s.data.mode).toBe("suggest");
  await mcp("run_finish", { fileId });
  await expect(priya.oc.getByText("Nova: 1 to review").first()).toBeVisible();
  // A name cursor standing between the words splits the struck text into two elements.
  await expect.poll(async () => (await priya.oc.locator(".ai-del").allTextContents()).join("")).toBe("The lease may end sooner. Ask legal.");
  // The old words show once, struck where they stand.
  expect((await editor(priya).innerText()).split("Ask legal.").length).toBe(2);
  await expect(editor(sam)).toContainText(/Ask legal\./);
  await button(priya, "Accept all").click();
  await expect(editor(sam).locator("p", { hasText: "No risks." })).toBeVisible();
  await expect(editor(sam)).not.toContainText("Ask legal.");
  await expect(priya.oc.getByText("Nova: 1 to review")).toHaveCount(0);
  await close(priya, sam);
});

test("AI text is typed out behind its cursor while a person writes", async ({ browser }) => {
  const { priya, sam, write } = await page(browser);
  const text = "Harbour Street has the most seats, but the rent goes up in the second year and the lease is long.";
  const seenBy = (p: Person) => editor(p).evaluate((el) => (el as HTMLElement).innerText);
  await expect(editor(sam).locator(".ag-caret")).toHaveCount(1);
  await write(0, text);
  await expect.poll(async () => /Harbour/.test(await seenBy(sam))).toBe(true);
  // Partly there: it does not appear all at once.
  expect(await seenBy(sam)).not.toContain("the lease is long.");
  await expect(editor(sam)).toContainText("the lease is long.");
  await clickEndOf(priya, "Risks");
  await priya.page.keyboard.type(" and costs");
  await expect.poll(() => seenBy(sam)).toContain("Risks and costs");
  await expect.poll(() => seenBy(sam), { timeout: 15_000 }).toContain(text);
  await expect.poll(() => seenBy(priya)).toContain(text);
  await close(priya, sam);
});

test("someone can write in the paragraph AI is still typing", async ({ browser }) => {
  const { priya, sam, write } = await page(browser);
  const text = "Harbour Street has the most seats, but the rent goes up in the second year and the lease is long.";
  const seen = () => editor(sam).evaluate((el) => (el as HTMLElement).innerText);
  await expect(editor(sam).locator(".ag-caret")).toHaveCount(1);
  await write(0, text);
  await expect.poll(async () => /Harbour/.test(await seen())).toBe(true);
  expect(await seen()).not.toContain("the lease is long.");
  await clickEndOf(sam, "Harbour Street");
  await sam.page.keyboard.type(" We need 60 seats.", { delay: 40 });
  for (const p of [sam, priya]) await expect(editor(p).locator("p", { hasText: "Harbour" })).toContainText(/the lease is long\..* We need 60 seats\./, { timeout: 10_000 });
  await close(priya, sam);
});

test("Stop refuses the next write; Undo all keeps what people added", async ({ browser }) => {
  const { priya, sam, write } = await page(browser);
  await write(0, "Harbour Street seats 64.");
  await expect(editor(sam)).toContainText("seats 64.");
  await clickEndOf(sam, "Harbour Street seats 64.");
  await sam.page.keyboard.type(" We need 60.");
  await expect(editor(priya)).toContainText(/We need 60\./);

  await button(priya, "Stop").click();
  await expect(priya.oc.getByText("Nova was stopped. 1 of 2 sections written.").first()).toBeVisible();
  await expect(priya.oc.locator(".ag-ph")).toHaveCount(0);
  expect((await write(1, "Too late.")).error).toContain("RUN_STOPPED");

  await button(priya, "Undo all").click();
  await expect(editor(sam)).not.toContainText("How the sites compare");
  await expect(editor(sam)).toContainText(/Harbour Street seats 64\..*We need 60\./);
  await expect(editor(sam)).not.toContainText("Too late.");
  await close(priya, sam);
});

// ADR-092: AI uses everything a person can put on a page, and changes it while people watch.
test("AI writes every kind of element, and changes them, live", async ({ browser }) => {
  test.setTimeout(120_000);
  const { fileId, priya, sam, write } = await page(browser);
  const errors: string[] = [];
  sam.page.on("pageerror", (e) => errors.push(e.message));
  const call = async (name: string, args: Record<string, unknown>) => {
    const r = await mcp(name, { fileId, ...args });
    expect(r.error, name).toBeNull();
    return (r.data.data ?? r.data) as Record<string, any>;
  };
  const text = editor(sam);

  const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
  const up = await call("asset_add", { name: "dot.png", mime: "image/png", data: png });
  const sheet = await call("sheet_write", {
    name: "Rent",
    ops: [
      { op: "set", at: "A1", values: [["Site", "Rent"], ["Harbour", 41000], ["Mill", 36500], ["Total", "=SUM(B2:B3)"]] },
      { op: "format", range: "A1:B1", style: { bold: true, fill: "#f3f4f6" } },
    ],
  });
  const db = await call("db_create", {
    name: "Sites",
    fields: [{ name: "Site", type: "title" }, { name: "Seats", type: "number" }, { name: "Twice", type: "formula", formula: 'prop("Seats") * 2' }],
    rows: [{ values: { Site: "Harbour", Seats: 64 } }],
  });
  const board = await call("board_add_shapes", {
    layout: "flow",
    shapes: [
      { kind: "sticky", ref: "a", text: "Visit" },
      { kind: "uml:class", ref: "b", text: "Lease" },
      { kind: "arrow", from: "a", to: "b" },
    ],
  });
  const md = [
    "> [!WARNING]\n> The price changes on 1 March.",
    "<details open><summary>How we counted</summary>\n\n- Desks\n  - Hot desks\n\n</details>",
    "```canvas:columns 50,50\n+++ Pros\nFast\n+++ Cons\nCosts more\n```",
    "[@Sam Okafor](canvas:user/u_sam) decides by [Dec 4](canvas:date/2026-12-04). [Late](canvas:color/red) <u>now</u>.",
    `![A dot](${up.url})`,
    '```canvas:bookmark\n{"url": "https://example.com/post", "title": "The post"}\n```',
    "```canvas:chart\n" + JSON.stringify({ sheetId: sheet.sheetId, range: "A1:B3", kind: "bar" }) + "\n```",
  ].join("\n\n");
  expect((await write(0, md)).error).toBeNull();

  await expect(text.locator(".callout")).toContainText("The price changes on 1 March.");
  await expect(text.getByText("Hot desks")).toBeVisible();
  await expect(text.locator("[data-type=columns], .columns").locator(":scope > .column")).toHaveCount(2);
  await expect(text.locator(".mention")).toContainText("Sam");
  await expect(text.locator(".datechip")).toBeVisible();
  await expect(text.locator("img[alt='A dot']")).toBeVisible();
  await expect.poll(() => text.locator("img[alt='A dot']").evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(1);
  await expect(text.locator(".bookmark")).toContainText("The post");
  await expect(text.locator("[data-chart]")).toBeVisible();
  await expect(text.getByText("77500").first()).toBeVisible();
  await expect(text.getByText("128").first()).toBeVisible();
  await expect(text.locator(".ocbd[data-board]")).toContainText("Lease");

  // Changed in place, on Sam's open page.
  await call("sheet_write", { sheetId: sheet.sheetId, ops: [{ op: "set", at: "B2", values: [[50000]] }] });
  await expect(text.getByText("86500").first()).toBeVisible();
  await call("db_update", { dbId: db.dbId, ops: [{ op: "updateField", field: "Seats", name: "Desks" }, { op: "set", name: "Shortlist" }] });
  await expect(text.getByText("Desks", { exact: true }).last()).toBeVisible();
  await expect(text.getByText("128").first()).toBeVisible();
  await call("board_update", { boardId: board.boardId, ops: [{ op: "update", id: board.shapeIds.b, set: { text: "Signed lease" } }] });
  await expect(text.locator(".ocbd[data-board]")).toContainText("Signed lease");
  await call("canvas_set", { title: "Office move 2027" });
  await call("run_finish", {});
  if (process.env.E2E_SHOTS) {
    await sam.page.setViewportSize({ width: 1400, height: 3600 });
    await sam.page.waitForTimeout(800);
    await sam.page.screenshot({ path: `${process.env.E2E_SHOTS}/every-element.png` });
  }

  await button(priya, "Undo all").click();
  await expect(text.locator("[data-board], [data-chart], .callout, .bookmark")).toHaveCount(0);
  await expect(text.getByText("86500")).toHaveCount(0);
  expect(errors).toEqual([]);
  await close(priya, sam);
});
