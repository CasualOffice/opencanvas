// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// UX-01: typing while a whole block is selected (a database, a whiteboard, an image) must never
// replace that block. ProseMirror's default swaps the selected node for the typed letters.
import { NodeSelection, TextSelection } from "@tiptap/pm/state";
import type { EditorView } from "@tiptap/pm/view";

/** Puts `text` in the empty paragraph after the selected block (made if there is none). Returns
 *  false when a text selection or an inline node is selected: the default typing applies. */
export function typeAfterBlock(view: EditorView, text: string): boolean {
  const { state } = view;
  const sel = state.selection;
  if (!(sel instanceof NodeSelection)) return false;
  // Space previews a selected link. Until that code has loaded it does nothing, rather than
  // replace the link with a space (LINK-Q1).
  if (text === " " && sel.node.type.name === "canvasLink") return true;
  if (!sel.node.isBlock) return false;
  const para = state.schema.nodes.paragraph;
  const next = state.doc.resolve(sel.to).nodeAfter;
  const tr = state.tr;
  if (!(next?.type === para && next.content.size === 0)) tr.insert(sel.to, para.create());
  tr.setSelection(TextSelection.create(tr.doc, sel.to + 1)).insertText(text);
  view.dispatch(tr.scrollIntoView());
  return true;
}
