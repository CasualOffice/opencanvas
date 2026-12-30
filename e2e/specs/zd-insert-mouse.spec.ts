// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// zd. The "/" and "@" menus with a real mouse (INS-02): the pointer moves in steps, so it crosses
// what lies between two places, as a hand does (locator.click() jumps straight to its target).
import { expect, test, type Locator } from "@playwright/test";
import { editor, sharedFile, typeAfterHeading, type Person } from "../helpers";

const menuOf = (p: Person) => p.oc.getByRole("listbox", { name: "Insert a block" });

async function centre(l: Locator) {
  await expect(l).toBeVisible();
  const b = (await l.boundingBox())!;
  return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
}

async function moveTo(p: Person, l: Locator, steps = 12) {
  const c = await centre(l);
  await p.page.mouse.move(c.x, c.y, { steps });
}

async function slash(p: Person, text = "/") {
  await expect(async () => {
    await typeAfterHeading(p, "Notes", text);
    await expect(menuOf(p)).toBeVisible({ timeout: 1000 });
  }).toPass({ timeout: 15_000 });
}

test("the lowest block of a category is reached by moving the mouse straight to it", async ({ browser }) => {
  const { priya } = await sharedFile(browser, { name: "E2E zd · mouse path", samRole: "view" });
  await slash(priya);
  await moveTo(priya, menuOf(priya).getByRole("option", { name: "Content" }));
  const fly = priya.oc.getByRole("listbox", { name: "Content" });
  const code = fly.getByRole("option", { name: "Code" });
  await moveTo(priya, code); // crosses Data & planning, Visual & diagrams, Layout
  await expect(fly).toBeVisible();
  await priya.page.mouse.down();
  await priya.page.mouse.up();
  await expect(menuOf(priya)).toHaveCount(0);
  await expect(editor(priya).locator("pre")).toHaveCount(1);
});

test("resting on another category, or moving straight down to it, opens it", async ({ browser }) => {
  const { priya } = await sharedFile(browser, { name: "E2E zd · mouse rest", samRole: "view" });
  // Tall enough for every category to show without scrolling the menu.
  await priya.page.setViewportSize({ width: 1280, height: 1200 });
  await slash(priya);
  const cat = (name: string) => menuOf(priya).getByRole("option", { name });
  const fly = (name: string) => priya.oc.getByRole("listbox", { name });
  await moveTo(priya, cat("Content"));
  await expect(fly("Content")).toBeVisible();
  await moveTo(priya, cat("Layout"));
  await expect(fly("Layout")).toBeVisible();
  // Towards the flyout, but stopping on a category on the way.
  await moveTo(priya, cat("Content"));
  await expect(fly("Content")).toBeVisible();
  const from = await centre(cat("Content"));
  const row = await centre(cat("Data & planning"));
  await priya.page.mouse.move(from.x + 60, row.y, { steps: 8 });
  await expect(fly("Data & planning")).toBeVisible();
});

test("a right click picks the block under it, like Enter", async ({ browser }) => {
  const { priya } = await sharedFile(browser, { name: "E2E zd · right click", samRole: "view" });
  const ed = editor(priya);
  await slash(priya, "/callout");
  const callouts = await ed.locator(".callout").count();
  await menuOf(priya).getByRole("option", { name: "Callout, Info" }).click({ button: "right" });
  await expect(menuOf(priya)).toHaveCount(0);
  await expect(ed.locator(".callout")).toHaveCount(callouts + 1);
});

test("a right click picks a person in the @ list", async ({ browser }) => {
  const { priya } = await sharedFile(browser, { name: "E2E zd · right click @", samRole: "view" });
  const ed = editor(priya);
  const chips = await ed.locator(".mention").count();
  await typeAfterHeading(priya, "Decisions", "Owner @Sam");
  await priya.oc.getByRole("listbox", { name: "Mention" }).getByRole("option", { name: /Sam Ortiz/ }).click({ button: "right" });
  await expect(ed.locator(".mention")).toHaveCount(chips + 1);
});

test("Browse all blocks sits inside the menu", async ({ browser }) => {
  const { priya } = await sharedFile(browser, { name: "E2E zd · browse row", samRole: "view" });
  await slash(priya);
  const menu = (await menuOf(priya).boundingBox())!;
  const browse = menuOf(priya).getByRole("option", { name: "Browse all blocks" });
  await browse.scrollIntoViewIfNeeded();
  const b = (await browse.boundingBox())!;
  expect(b.x).toBeGreaterThanOrEqual(menu.x);
  expect(b.x + b.width).toBeLessThanOrEqual(menu.x + menu.width);
  expect(b.y + b.height).toBeLessThanOrEqual(menu.y + menu.height + 1);
  await browse.click();
  await expect(menuOf(priya)).toHaveCount(0);
  await expect(priya.oc.getByRole("dialog").first()).toBeVisible();
});

test("a left click picks from a / menu that hangs below the last line", async ({ browser }) => {
  const { priya } = await sharedFile(browser, { name: "E2E zd · last line", samRole: "view" });
  const ed = editor(priya);
  // An almost empty canvas: everything in the menu is below the end of the text.
  await ed.locator("h1, h2, h3").first().click();
  await priya.page.keyboard.press("Control+a");
  await priya.page.keyboard.press("Control+a");
  await priya.page.keyboard.press("Delete");
  for (const [label, sel] of [["Heading, Heading 2", "h2"], ["List, Bulleted list", "ul"]] as const) {
    const before = await ed.locator(sel).count();
    await priya.page.keyboard.press("Control+End");
    await priya.page.keyboard.press("Enter");
    await priya.page.keyboard.type("/");
    const o = menuOf(priya).getByRole("group", { name: "Quick insert" }).getByRole("option", { name: label });
    const end = (await ed.locator(":scope > *").last().boundingBox())!;
    expect((await centre(o)).y).toBeGreaterThan(end.y + end.height);
    await moveTo(priya, o);
    await priya.page.mouse.down();
    await priya.page.mouse.up();
    await expect(menuOf(priya)).toHaveCount(0);
    await expect(ed.locator(sel)).toHaveCount(before + 1);
    await expect(ed).not.toContainText("/");
    await priya.page.keyboard.type("Typed");
  }
});
