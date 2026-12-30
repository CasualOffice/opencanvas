// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// AP-01 (docs/45 F1): an agent suggests changes to a person's text through the real server; Accept
// changes the page for everyone. Before the fix, Accept on anything but `editText` did nothing
// and still marked the suggestion accepted.
import { expect, test } from "@playwright/test";
import { OC } from "../env";
import { clickEndOf, editor, expectSaved, openFile, sharedFile, typeAfterHeading } from "../helpers";

const KEY = { "x-opencanvas-host": "sample", "x-opencanvas-key": "dev-api-key-change-me" };

test("an agent's replace, insert and delete are applied when a person accepts them", async ({ browser }) => {
  const { priya, sam, fileId } = await sharedFile(browser, { name: "Agent suggestions", samRole: "edit" });
  await priya.ctx.route(`${OC}/v1/launch**`, async (route) => {
    const res = await route.fetch({ maxRedirects: 0 });
    const loc = res.headers()["location"];
    if (res.status() !== 303 || !loc?.startsWith("/app/#")) return route.fulfill({ response: res });
    await route.fulfill({ response: res, headers: { ...res.headers(), location: loc.replace("/app/#", "/app/?ai=1#") } });
  });
  await openFile(priya, fileId);
  const heading = (await editor(priya).locator("h1, h2, h3").first().textContent())!;
  await typeAfterHeading(priya, heading, "Old plan");
  await priya.page.keyboard.press("Enter");
  await priya.page.keyboard.type("Drop this");
  await priya.page.keyboard.press("Enter");
  await priya.page.keyboard.type("Edited later");
  await expectSaved(priya);
  await expect(editor(sam)).toContainText("Edited later");

  const api = `${OC}/api/v1/files/${fileId}`;
  const idOf = (text: string) => editor(priya).locator("p", { hasText: new RegExp(`^${text}`) }).first().getAttribute("data-block-id");
  const suggest = async (ops: unknown[]) => {
    const r = await priya.page.request.post(`${api}/blocks:batch`, { headers: KEY, data: { mode: "suggest", ops } });
    expect(r.ok(), await r.text()).toBe(true);
    expect((await r.json()).suggestionId).toBeTruthy();
  };
  await suggest([{ op: "replace", blockId: await idOf("Old plan"), markdown: "New **plan**" }]);
  await suggest([{ op: "delete", blockId: await idOf("Drop this") }]);
  await suggest([{ op: "append", markdown: "Added at the end" }]);
  await suggest([{ op: "replace", blockId: await idOf("Edited later"), markdown: "Agent wins" }]);

  // Nothing changes until a person accepts.
  await expect(editor(sam)).toContainText("Old plan");
  const accept = (label: string) => editor(priya).getByRole("button", { name: `Accept: ${label}` }).click();
  await accept("remove “Old plan”, add “New plan”");
  await accept("remove “Drop this”");
  await accept("add “Added at the end”");
  await expect(editor(sam).locator("strong", { hasText: "plan" })).toBeVisible();
  await expect(editor(sam)).not.toContainText("Old plan");
  await expect(editor(sam)).not.toContainText("Drop this");
  await expect(editor(sam)).toContainText("Added at the end");

  // Sam changes the text first: accepting never overwrites it, and Priya is told.
  await clickEndOf(sam, "Edited later");
  await sam.page.keyboard.type(" by Sam");
  await expect(editor(priya)).toContainText(/Edited later(Sam Ortiz)? by Sam/);
  await accept("remove “Edited later”, add “Agent wins”");
  await expect(priya.oc.getByText("1 suggestion wasn’t applied: the text changed since.")).toBeVisible();
  // Priya's caret label sits in the line in Sam's view.
  await expect(editor(sam)).toContainText(/Edited later(Priya Shah)? by Sam/);
  await expect(editor(sam)).not.toContainText("Agent wins");
  for (const p of [priya, sam]) await p.ctx.close();
});
