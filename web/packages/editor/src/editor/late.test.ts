// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// The late plugins (slash, @mentions, links) load after first paint. Someone who types "@Ra"
// before they arrive must still get the mention menu once they do. p-people failed on CI: the
// menu was opened by the collaboration plugin's re-render, closed again when the next late plugin
// was registered (every reconfigure destroys the plugin views), and never reopened, because the
// suggestion stayed active with the same query.
import { afterEach, expect, it } from "vitest";
import { Editor } from "@tiptap/core";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import Collaboration from "@tiptap/extension-collaboration";
import * as Y from "yjs";
import { BASE_EXTENSIONS } from "./base";
import { mentionNode } from "./link";
import { installLate } from "./late";
import { dismissSuggest, suggestStore } from "./suggest";

const editors: Editor[] = [];
afterEach(() => {
  while (editors.length) editors.pop()!.destroy();
  suggestStore.set(null);
});

const settle = () => new Promise<void>((r) => setTimeout(r, 0));

it("an @query typed before the late plugins load opens the mention menu once they are installed", async () => {
  const doc = new Y.Doc();
  const editor = new Editor({
    element: document.createElement("div"),
    extensions: [...BASE_EXTENSIONS, mentionNode(() => "#888"), Collaboration.configure({ document: doc, field: "content" })],
  });
  editors.push(editor);
  editor.commands.insertContent("Owner @Ra");
  expect(editor.state.doc.textContent).toBe("Owner @Ra");
  installLate(editor, async () => [{ id: "u_ravi", label: "Ravi Menon", color: "#888" }]);
  await settle();
  await settle();
  const s = suggestStore.get();
  expect(s?.kind).toBe("mention");
  expect(s?.query).toBe("Ra");
  expect((s?.items as { id: string }[]).map((u) => u.id)).toContain("u_ravi");
});

// RLB-04-Q1: other code registers plugins after first paint too (links: 3, assistant, tables,
// code highlighting), each a reconfigure that destroys the suggestion's view and with it the open
// menu. On CI "Owner @Ravi" was typed, the members came back, and the menu was never seen.
it.each([
  ["while the members are being fetched", true],
  ["after the menu has its items", false],
])("an open @ menu survives another plugin being registered %s", async (_, early) => {
  const editor = new Editor({
    element: document.createElement("div"),
    extensions: [...BASE_EXTENSIONS, mentionNode(() => "#888")],
  });
  editors.push(editor);
  let release = () => undefined as void;
  const gate = new Promise<void>((r) => (release = r));
  installLate(editor, async () => {
    await gate;
    return [{ id: "u_ravi", label: "Ravi Menon", color: "#888" }];
  });
  editor.commands.insertContent("Owner @Ravi");
  await settle();
  expect(suggestStore.get()?.query).toBe("Ravi");
  if (!early) {
    release();
    await settle();
    await settle();
  }
  editor.registerPlugin(new Plugin({ key: new PluginKey("someLatePlugin") }));
  release();
  for (let i = 0; i < 4; i++) await settle();
  const s = suggestStore.get();
  expect(s?.kind).toBe("mention");
  expect(s?.query).toBe("Ravi");
  expect((s?.items as { id: string }[]).map((u) => u.id)).toEqual(["u_ravi"]);
  expect(s?.rect).not.toBeNull();
});

it("a menu closed with Escape stays closed when another plugin is registered", async () => {
  const editor = new Editor({
    element: document.createElement("div"),
    extensions: [...BASE_EXTENSIONS, mentionNode(() => "#888")],
  });
  editors.push(editor);
  installLate(editor, async () => [{ id: "u_ravi", label: "Ravi Menon", color: "#888" }]);
  editor.commands.insertContent("Owner @Ravi");
  for (let i = 0; i < 3; i++) await settle();
  expect(suggestStore.get()?.query).toBe("Ravi");
  dismissSuggest();
  editor.registerPlugin(new Plugin({ key: new PluginKey("someLatePlugin") }));
  for (let i = 0; i < 4; i++) await settle();
  expect(suggestStore.get()).toBeNull();
});
