// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice
// @vitest-environment jsdom

import { afterEach, describe, expect, it } from "vitest";
import { Editor } from "@tiptap/core";
import { NodeSelection } from "@tiptap/pm/state";
import { BASE_EXTENSIONS } from "./base";
import { CanvasLink } from "./canvaslink";
import { SLASH } from "./slash";
import { detect } from "./highlight";
import { typeAfterBlock } from "./typeguard";

let ed: Editor | null = null;
afterEach(() => (ed?.destroy(), (ed = null)));
const make = (content: string) => (ed = new Editor({ extensions: [...BASE_EXTENSIONS, CanvasLink], content }));
const names = () => ed!.state.doc.content.content.map((n) => n.type.name + ":" + n.textContent);

describe("typing with a whole block selected (UX-01)", () => {
  it("goes to the empty line below, and the block stays", () => {
    make("<hr><p></p>").commands.setNodeSelection(0);
    expect(ed!.state.selection).toBeInstanceOf(NodeSelection);
    expect(typeAfterBlock(ed!.view, "H")).toBe(true);
    expect(names()).toEqual(["horizontalRule:", "paragraph:H"]);
  });
  it("makes a line when the next block has text", () => {
    make("<hr><p>next</p>").commands.setNodeSelection(0);
    typeAfterBlock(ed!.view, "H");
    expect(names()).toEqual(["horizontalRule:", "paragraph:H", "paragraph:next"]);
  });
  it("Space on a selected canvas link never deletes the link (LINK-Q1)", () => {
    make("<p>x</p>");
    ed!.commands.setContent({ type: "doc", content: [{ type: "paragraph", content: [{ type: "text", text: "See " }, { type: "canvasLink", attrs: { fileId: "doc_1", label: "Plan" } }] }] });
    ed!.commands.setNodeSelection(5);
    expect(typeAfterBlock(ed!.view, " ")).toBe(true);
    expect(ed!.state.doc.firstChild!.childCount).toBe(2);
  });
  it("leaves ordinary typing alone", () => {
    make("<p>one</p>").commands.setTextSelection(2);
    expect(typeAfterBlock(ed!.view, "H")).toBe(false);
  });
});

describe("inserting columns (UX-02)", () => {
  it.each(["cols", "cols3"])("%s: the caret is in the first column", (id) => {
    make("<p></p>");
    SLASH.find((x) => x.id === id)!.run(ed!, null);
    ed!.commands.insertContent("first");
    let cols = ed!.state.doc.firstChild!;
    ed!.state.doc.forEach((n) => n.type.name === "columns" && (cols = n));
    expect(cols.firstChild!.textContent).toBe("first");
  });
});

describe("code language guess (UX-09)", () => {
  it("says nothing when it is not sure", () => expect(detect("const a = 1;\nconsole.log(a)")).toBeNull());
  it("still names clear code", () => expect(detect("function greet(name) {\n  return 'hi ' + name; // say hi\n}")).toBe("javascript"));
});
