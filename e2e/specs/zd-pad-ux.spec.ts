// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// zd. The pad as a new person uses it (UX-01..10, the UX walk of 2026-12-28), at laptop size.
import { expect, test, type Browser } from "@playwright/test";
import { applyTemplate, createFile, editor, person, typeAfterHeading } from "../helpers";

const laptop = { viewport: { width: 1366, height: 768 } };
async function notes(browser: Browser, name: string) {
  const p = await person(browser, "u_priya", laptop);
  await createFile(p, name);
  await applyTemplate(p, "Meeting notes");
  return p;
}

for (const [card, block] of [["Table, board, calendar, gallery", ".node-database"], ["An infinite board to sketch on", ".node-board"]] as const)
  test(`typing right after creating keeps the block (${block})`, async ({ browser }) => {
    const p = await person(browser, "u_priya", laptop);
    await createFile(p, "E2E zd · keep");
    await p.oc.getByText(card).click();
    await expect(editor(p).locator(block)).toHaveCount(1);
    await expect(editor(p)).toBeFocused();
    await p.page.keyboard.type("Hi there");
    await expect(editor(p).locator(":scope > p", { hasText: "Hi there" })).toHaveCount(1);
    await expect(editor(p).locator(block)).toHaveCount(1);
  });

test("right click on a text block opens its menu, with Delete in sight; Shift and selected text keep the browser's", async ({ browser }) => {
  const p = await notes(browser, "E2E zd · right click");
  await typeAfterHeading(p, "Notes", "Remove me");
  const line = editor(p).locator("p", { hasText: "Remove me" });
  const menu = p.oc.getByRole("menu", { name: "Block" });
  await line.click({ button: "right", modifiers: ["Shift"], position: { x: 20, y: 10 } });
  await expect(menu).toHaveCount(0);
  await line.dblclick({ position: { x: 20, y: 10 } });
  await line.click({ button: "right", position: { x: 20, y: 10 } });
  await expect(menu).toHaveCount(0);
  await line.click({ position: { x: 60, y: 10 } });
  await line.click({ button: "right", position: { x: 60, y: 10 } });
  await expect(menu).toBeVisible();
  const del = menu.getByRole("menuitem", { name: "Delete" });
  expect(await menu.evaluate((e) => e.scrollHeight - e.clientHeight)).toBeLessThanOrEqual(1);
  await menu.getByRole("menuitem", { name: /^Turn into/ }).click();
  await menu.getByRole("menuitem", { name: "Heading 2" }).click();
  await expect(editor(p).locator("h2", { hasText: "Remove me" })).toBeVisible();
  await editor(p).locator("h2", { hasText: "Remove me" }).click({ button: "right" });
  await del.click();
  await expect(editor(p).getByText("Remove me")).toHaveCount(0);
  await expect(p.oc.locator(".ftb")).toHaveCount(0);
});

test("the formatting toolbar leaves when a comment is being written", async ({ browser }) => {
  const p = await notes(browser, "E2E zd · toolbar");
  await typeAfterHeading(p, "Notes", "Discuss");
  await editor(p).locator("p", { hasText: "Discuss" }).dblclick();
  await p.oc.locator(".ftb").getByRole("button", { name: "Comment" }).click();
  await expect(p.oc.getByPlaceholder("Add a comment, @ to mention")).toBeFocused();
  await expect(p.oc.locator(".ftb")).toHaveCount(0);
});

test("the page is full width by default, and stays narrow for a person who turned that off", async ({ browser }) => {
  const p = await notes(browser, "E2E zd · width");
  const width = async () => (await p.oc.locator(".doc").boundingBox())!.width;
  expect(await width()).toBeGreaterThan(1300);
  await p.oc.locator(".top button").last().click();
  await p.oc.getByRole("menuitem", { name: "Full width" }).or(p.oc.getByRole("menuitemcheckbox", { name: "Full width" })).click();
  await expect.poll(width).toBeLessThan(800);
  await p.page.reload();
  await expect(editor(p)).toBeVisible();
  expect(await width()).toBeLessThan(800);
});
