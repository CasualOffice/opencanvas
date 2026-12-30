// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Editor } from "@tiptap/core";
import Collaboration from "@tiptap/extension-collaboration";
import * as Y from "yjs";
import { Awareness } from "y-protocols/awareness";
import { BASE_EXTENSIONS } from "../editor/base";
import { BlockId } from "../editor/blockId";
import { typingRuns } from "./state";
import { installTyping } from "./typing";

const AI = 77;
const TEXT = "We meet on Friday and agree the plan for the next quarter together.";
let server: Y.Doc;
let editor: Editor;
let aw: Awareness;
let stop: () => void;
let calm = false;

const block = (id: string, t: string, tag = "paragraph") => {
  const p = new Y.XmlElement(tag);
  p.setAttribute("blockId", id);
  p.insert(0, [new Y.XmlText(t)]);
  return p;
};
/** Awareness as it comes from the server. */
const presence = (state: Record<string, unknown> | null) => {
  if (state) aw.states.set(AI, state);
  else aw.states.delete(AI);
  aw.emit("change", [{ added: [], updated: [AI], removed: [] }, "remote"]);
};
const run = (cursor: unknown, status = "writing") => ({ agent: true, user: { name: "Nova", color: "#7a45f0" }, cursor, run: { id: "r1", status } });
const account = (cursor: unknown) => ({ user: { id: "u_bot", name: "Report bot", color: "#0e9a78" }, cursor });
const root = () => server.getXmlFragment("content");
/** One tool call: the mark, the text, then where it stands. */
function write(change: () => void, at: string, as: (cursor: unknown) => Record<string, unknown> = run) {
  presence(as({ typing: true }));
  server.transact(change);
  presence(as({ blockId: at }));
}
/** What the page shows: everything outside hidden parts and cursors. */
function shown(): string {
  const c = editor.view.dom.cloneNode(true) as HTMLElement;
  c.querySelectorAll(".ag-hide,.ag-caret").forEach((e) => e.remove());
  return c.textContent!;
}
const carets = () => [...editor.view.dom.querySelectorAll<HTMLElement>(".ag-caret")];
const run_for = (ms: number) => vi.advanceTimersByTime(ms);

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "requestAnimationFrame", "cancelAnimationFrame", "performance", "Date"] });
  calm = false;
  vi.stubGlobal("matchMedia", () => ({ matches: calm, addEventListener() {}, removeEventListener() {} }));
  server = new Y.Doc();
  root().insert(0, [block("a", "Mine.")]);
  const doc = new Y.Doc();
  Y.applyUpdate(doc, Y.encodeStateAsUpdate(server));
  server.on("update", (u: Uint8Array, o: unknown) => o !== "back" && Y.applyUpdate(doc, u, "server"));
  doc.on("update", (u: Uint8Array, o: unknown) => o !== "server" && Y.applyUpdate(server, u, "back"));
  aw = new Awareness(doc);
  editor = new Editor({ element: document.body.appendChild(document.createElement("div")), extensions: [...BASE_EXTENSIONS, BlockId, Collaboration.configure({ document: doc, field: "content" })] });
  run_for(50);
  stop = installTyping(editor, aw);
});
afterEach(() => {
  stop();
  editor.destroy();
  aw.destroy();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("an AI types like a person", () => {
  it("shows its text little by little behind a cursor with its name; the document has it all", () => {
    write(() => root().insert(1, [block("b", TEXT)]), "b");
    expect(editor.getText()).toContain(TEXT);
    expect(shown()).toBe("Mine.");
    run_for(900);
    const part = shown().slice(5);
    expect(part.length).toBeGreaterThan(3);
    expect(part.length).toBeLessThan(TEXT.length);
    expect(TEXT.startsWith(part)).toBe(true);
    expect(carets().map((c) => c.textContent)).toEqual(["Nova"]);
    expect(typingRuns.get()).toEqual(["r1"]);
    run_for(6000);
    expect(shown()).toBe("Mine." + TEXT);
    // It stays where it stopped while its app is still working.
    expect(carets()).toHaveLength(1);
    expect(typingRuns.get()).toEqual([]);
  });

  it("types only the words it changed", () => {
    write(() => ((root().get(0) as Y.XmlElement).get(0) as Y.XmlText).insert(4, " and yours"), "a");
    expect(shown()).toBe("Mine.");
    run_for(3000);
    expect(shown()).toBe("Mine and yours.");
  });

  it("never holds back what people write, theirs or yours", () => {
    presence(run({ blockId: "a" }));
    server.transact(() => root().insert(1, [block("p", "From a colleague")]));
    expect(shown()).toContain("From a colleague");
    write(() => root().insert(2, [block("b", TEXT)]), "b");
    run_for(600);
    const part = shown().length;
    editor.commands.insertContentAt(1, "Hi! ");
    server.transact(() => ((root().get(1) as Y.XmlElement).get(0) as Y.XmlText).insert(0, "Now: "));
    expect(shown()).toContain("Hi! Mine.");
    expect(shown()).toContain("Now: From a colleague");
    expect(shown().length).toBe(part + 9);
    run_for(6000);
    expect(shown()).toContain(TEXT);
  });

  it("shows the rest of a paragraph at once when you step into it, and types on elsewhere", () => {
    write(() => root().insert(1, [block("b", TEXT), block("c", TEXT)]), "c");
    run_for(600);
    expect(shown().length).toBeLessThan(5 + TEXT.length);
    // Your cursor would stand at the edge of hidden text, and letters could land on either side.
    editor.commands.setTextSelection(editor.state.doc.child(0).nodeSize + 1);
    expect(shown()).toBe("Mine." + TEXT);
    run_for(700);
    expect(shown().length).toBeGreaterThan(5 + TEXT.length);
    expect(shown().length).toBeLessThan(5 + 2 * TEXT.length);
  });

  it("does not hide words added to the paragraph you are in", () => {
    presence(run({ blockId: "a" }));
    editor.commands.setTextSelection(3);
    vi.spyOn(editor.view, "hasFocus").mockReturnValue(true);
    write(() => ((root().get(0) as Y.XmlElement).get(0) as Y.XmlText).insert(4, " and yours"), "a");
    expect(shown()).toBe("Mine and yours.");
  });

  it("leaves also when you stepped into the last words of an agent that has gone", () => {
    write(() => root().insert(1, [block("b", TEXT.repeat(3))]), "b", account);
    run_for(300);
    presence(null);
    run_for(2600);
    expect(shown().length).toBeLessThan(5 + 3 * TEXT.length);
    editor.commands.setTextSelection(editor.state.doc.child(0).nodeSize + 1);
    expect(shown()).toBe("Mine." + TEXT.repeat(3));
    run_for(3000);
    expect(carets()).toHaveLength(0);
  });

  it("shows an agent account with its own name and colour, and it leaves when done", () => {
    write(() => root().insert(1, [block("b", TEXT)]), "b", account);
    run_for(500);
    expect(carets()[0].textContent).toBe("Report bot");
    expect(carets()[0].style.borderColor).toBeTruthy();
    // Its app is done long before the words are out: they still come.
    presence(null);
    run_for(500);
    expect(shown().length).toBeLessThan(5 + TEXT.length);
    run_for(9000);
    expect(shown()).toBe("Mine." + TEXT);
    expect(carets()).toHaveLength(0);
  });

  it("stands at a block it changed without writing text", () => {
    write(() => undefined, "a");
    expect(carets()).toHaveLength(1);
    expect(shown()).toBe("Mine.");
  });

  it("shows everything at once after Stop, with reduced motion, and catches up on long text", () => {
    write(() => root().insert(1, [block("b", TEXT)]), "b");
    run_for(300);
    presence(run(null, "stopped"));
    expect(shown()).toBe("Mine." + TEXT);
    const long = "word ".repeat(1500);
    write(() => root().insert(2, [block("c", long)]), "c");
    run_for(8000);
    expect(shown()).toBe("Mine." + TEXT + long);
    calm = true;
    write(() => root().insert(3, [block("d", TEXT)]), "d");
    run_for(60);
    expect(shown().endsWith(TEXT + long + TEXT)).toBe(true);
  });

  it("a list grows item by item", () => {
    write(() => {
      const l = new Y.XmlElement("bulletList");
      l.insert(0, ["First thing", "Second thing"].map((t, i) => {
        const li = new Y.XmlElement("listItem");
        li.insert(0, [block(`i${i}`, t)]);
        return li;
      }));
      root().insert(1, [l]);
    }, "i1");
    run_for(300);
    expect([...editor.view.dom.querySelectorAll("li")].filter((l) => !l.closest(".ag-hide"))).toHaveLength(1);
    run_for(4000);
    expect([...editor.view.dom.querySelectorAll("li")].filter((l) => !l.closest(".ag-hide"))).toHaveLength(2);
  });
});
