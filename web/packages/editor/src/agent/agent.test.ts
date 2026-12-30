// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

import { describe, expect, it } from "vitest";
import { Editor, Extension } from "@tiptap/core";
import StarterKit from "@tiptap/starter-kit";
import type { Suggestion } from "../assistant/suggestions";
import { agentPlugin } from "./deco";
import { pickBar, readRuns, type AgentRun } from "./model";

const entry = (run: Record<string, unknown>, more: Record<string, unknown> = {}) => ({
  agent: true,
  user: { id: "mcp:c#1", name: "Claude" },
  cursor: null,
  run: { id: "r1", client: "Claude", forId: "u_a", status: "writing", blocks: 1, sections: [], ...run },
  ...more,
});
const two = [
  { id: "h1", heading: "Prices", intent: "Three quotes", done: true },
  { id: "h2", heading: "Risks", intent: "<b>What could go wrong</b>", done: false },
];
const runs = (run: Record<string, unknown>, more = {}) => readRuns(new Map([[1, entry(run, more)]]));
const sugg = (id: string, origin: string, status: Suggestion["status"] = "pending"): Suggestion => ({ id, origin, client: "Claude", status, ops: [], at: 1 });

describe("runs from presence", () => {
  it("reads only what the server marked as an agent, and survives odd values", () => {
    expect(runs({}, { agent: undefined })).toEqual([]);
    expect(runs({ status: "dancing" })).toEqual([]);
    expect(runs({ sections: [null, 4], blocks: "x" })[0]).toMatchObject({ blocks: 0, sections: [{ id: "", done: false }, { id: "", done: false }] });
  });
});

describe("the one bar", () => {
  const text = (r: AgentRun[], s: Suggestion[] = [], me = "u_a") => pickBar(r, s, me)?.text ?? null;
  it("says who is writing, to everyone", () => {
    expect(text(runs({ sections: two }), [], "u_b")).toBe("Claude is writing, 1 of 2");
    expect(text(runs({}))).toBe("Claude is writing");
  });
  it("shows how it ended only to the person it worked for", () => {
    expect(text(runs({ status: "done", sections: [two[0]] }))).toBe("Claude wrote 1 section");
    expect(text(runs({ status: "done", blocks: 3 }))).toBe("Claude wrote 3 blocks");
    expect(text(runs({ status: "stopped", sections: two }))).toBe("Claude was stopped. 1 of 2 sections written.");
    expect(text(runs({ status: "lost" }))).toBe("Claude stopped responding.");
    expect(text(runs({ status: "done" }), [], "u_b")).toBeNull();
  });
  it("then offers one app's suggestions, not the assistant's", () => {
    const s = [sugg("1", "ai:run"), sugg("2", "mcp:c#1"), sugg("3", "mcp:c#2"), sugg("4", "mcp:other#1"), sugg("5", "mcp:c#1", "accepted")];
    expect(pickBar([], s, "u_a")).toMatchObject({ kind: "review", text: "Claude: 2 to review", group: { ids: ["2", "3"] } });
    // A run that only suggested has nothing to keep or undo.
    expect(text(runs({ status: "done", blocks: 0 }), s)).toBe("Claude: 2 to review");
  });
});

describe("notes under empty headings", () => {
  const Ids = Extension.create({
    name: "ids",
    addGlobalAttributes: () => [{ types: ["heading", "paragraph"], attributes: { blockId: { default: null } } }],
  });
  it("are drawn as text, never in the document, and go when the run ends", () => {
    const editor = new Editor({ element: document.createElement("div"), extensions: [StarterKit, Ids], content: "<h2>Prices</h2><p>A</p><h2>Risks</h2>" });
    let n = 0;
    editor.state.doc.forEach((node, pos) => {
      if (node.type.name === "heading") editor.view.dispatch(editor.state.tr.setNodeAttribute(pos, "blockId", `h${++n}`));
    });
    const draw = (r: AgentRun[]) => {
      editor.unregisterPlugin("agent-runs");
      editor.registerPlugin(agentPlugin({ runs: r, suggestions: [], canAccept: true, onAccept() {}, onReject() {} }));
      return [...editor.view.dom.querySelectorAll(".ag-ph")];
    };
    const notes = draw(runs({ sections: two }));
    expect(notes.map((e) => e.textContent)).toEqual(["<b>What could go wrong</b>"]);
    expect(notes[0].previousElementSibling?.textContent).toBe("Risks");
    expect(notes[0].querySelector("b")).toBeNull();
    expect(editor.getText()).not.toContain("go wrong");
    for (const status of ["done", "stopped", "lost"]) expect(draw(runs({ status, sections: two }))).toHaveLength(0);
    editor.destroy();
  });
});
