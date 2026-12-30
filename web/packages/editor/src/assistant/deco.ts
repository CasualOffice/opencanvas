// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// What the assistant draws inside the document: the selection it works on, the slot the inline
// command bar and plan render into, the agent's label on the block it touches, the outline on
// blocks it created, and pending suggestions with ✓ / ✕. DOM is built with textContent only:
// model text never becomes HTML.
import { Plugin, PluginKey, type EditorState } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";
import type { Node as PMNode } from "@tiptap/pm/model";
import { describe, editRange, findBlock, type Suggestion } from "./suggestions";

export interface DecoModel {
  sel: { from: number; to: number } | null;
  /** Position (between top-level blocks) where the inline card renders. */
  slotAt: number | null;
  agent: { blockId: string; label: string } | null;
  created: string[];
  newTag: string | null;
  suggestions: Suggestion[];
  focus: string | null;
  canAccept: boolean;
  onAccept(id: string): void;
  onReject(id: string): void;
}

export const decoKey = new PluginKey<DecorationSet>("assistant");

function lastTextblock(node: PMNode, pos: number): number | null {
  if (node.isTextblock) return pos + node.nodeSize - 1;
  let end: number | null = null;
  node.forEach((c, off) => {
    const e = lastTextblock(c, pos + 1 + off);
    if (e != null && c.type.name !== "bulletList" && c.type.name !== "orderedList") end = e;
  });
  return end;
}

type SuggModel = Pick<DecoModel, "suggestions" | "focus" | "canAccept" | "onAccept" | "onReject">;

/** The words a suggestion takes away, where they stand; null when they cannot all be found. */
function struck(state: EditorState, s: Suggestion): { from: number; to: number }[] | null {
  const out: { from: number; to: number }[] = [];
  for (const o of s.ops) {
    if (!o.blockId) continue;
    for (const e of o.textEdits ?? []) {
      const r = editRange(state, o.blockId, e);
      if (!r) return null;
      if (r.to > r.from) out.push(r);
    }
    if (o.op !== "replace" && o.op !== "delete") continue;
    const b = findBlock(state, o.blockId);
    if (!b) return null;
    if (b.node.isTextblock) out.push({ from: b.pos + 1, to: b.pos + 1 + b.node.content.size });
    else
      b.node.descendants((n, p) => {
        if (n.isTextblock && n.content.size) out.push({ from: b.pos + 2 + p, to: b.pos + 2 + p + n.content.size });
        return !n.isTextblock;
      });
  }
  return out;
}

/** A suggestion that has just come is typed out, like the rest of what an AI writes. */
function typeOut(el: HTMLElement, text: string, at: number) {
  if (Math.abs(Date.now() - at) > 5000 || typeof matchMedia !== "function" || matchMedia("(prefers-reduced-motion: reduce)").matches || document.hidden) return;
  const t0 = performance.now();
  const cps = Math.max(38, text.length / 3);
  const all = Array.from(text);
  el.textContent = "+ ";
  const step = () => {
    const n = Math.floor(((performance.now() - t0) / 1000) * cps);
    el.textContent = "+ " + all.slice(0, n).join("");
    if (n < all.length) window.setTimeout(step, 30);
  };
  window.setTimeout(step, 30);
}

function chip(s: Suggestion, m: SuggModel, inPlace: boolean): HTMLElement {
  const d = describe(s);
  const wrap = document.createElement("span");
  wrap.className = "ai-sugg" + (m.focus === s.id ? " on" : "");
  wrap.contentEditable = "false";
  wrap.dataset.sugg = s.id;
  if (!inPlace && d.removed.trim()) {
    const del = document.createElement("del");
    del.className = "ai-del";
    del.textContent = d.removed;
    wrap.append(del);
  }
  if (d.inserted.length || !d.removed.trim()) {
    const ins = document.createElement("span");
    ins.className = "ai-ins";
    const text = d.inserted.map((p) => p.text).join("");
    ins.textContent = "+ " + text;
    if (s.origin.startsWith("mcp:")) typeOut(ins, text, s.at);
    wrap.append(ins);
  }
  if (m.canAccept) {
    const b = (cls: string, label: string, path: string, run: () => void) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "ai-sb " + cls;
      btn.setAttribute("aria-label", label);
      btn.title = label;
      btn.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${path}</svg>`; // static Lucide path, no model text
      btn.addEventListener("mousedown", (e) => e.preventDefault());
      btn.addEventListener("click", (e) => {
        e.preventDefault();
        e.stopPropagation();
        run();
      });
      return btn;
    };
    wrap.append(
      b("ok", `Accept: ${d.label}`, '<path d="M20 6 9 17l-5-5"/>', () => m.onAccept(s.id)),
      b("no", `Reject: ${d.label}`, '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>', () => m.onReject(s.id)),
    );
  }
  return wrap;
}

/** Every pending suggestion as a chip after its block (also without the assistant: src/agent). */
export function suggestionDecorations(state: EditorState, m: SuggModel): Decoration[] {
  const out: Decoration[] = [];
  const size = state.doc.content.size;
  for (const s of m.suggestions) {
    if (s.status !== "pending") continue;
    const id = s.ops.find((o) => o.blockId)?.blockId;
    // Content for the end of the page has no block of its own: it shows on the last one.
    const last = state.doc.lastChild;
    const b = id ? findBlock(state, id) : last && { node: last, pos: size - last.nodeSize };
    if (!b) continue;
    const end = lastTextblock(b.node, b.pos);
    if (end == null) continue;
    // The old words are struck where they stand; only when they cannot be found, in the chip.
    const gone = struck(state, s);
    gone?.forEach((r) => out.push(Decoration.inline(r.from, r.to, { class: "ai-del" })));
    if (m.focus === s.id) out.push(Decoration.node(b.pos, b.pos + b.node.nodeSize, { class: "ai-focus" }));
    out.push(Decoration.widget(end, () => chip(s, m, !!gone), { key: `sg:${s.id}:${gone ? 1 : 0}:${m.focus === s.id ? 1 : 0}:${m.canAccept ? 1 : 0}`, side: 1, stopEvent: () => true, ignoreSelection: true }));
  }
  return out;
}

export function buildDecorations(state: EditorState, m: DecoModel, slot: HTMLElement): DecorationSet {
  const out = suggestionDecorations(state, m);
  const size = state.doc.content.size;
  if (m.sel && m.sel.to > m.sel.from && m.sel.to <= size) out.push(Decoration.inline(m.sel.from, m.sel.to, { class: "ai-sel" }));
  if (m.slotAt != null && m.slotAt <= size) out.push(Decoration.widget(m.slotAt, () => slot, { key: "ai-slot", side: 1, stopEvent: () => true, ignoreSelection: true }));
  for (const id of m.created) {
    const b = findBlock(state, id);
    if (b) out.push(Decoration.node(b.pos, b.pos + b.node.nodeSize, { class: "ai-new", ...(m.newTag ? { "data-ai-tag": `New · by ${m.newTag}` } : {}) }));
  }
  if (m.agent) {
    const b = findBlock(state, m.agent.blockId);
    if (b) out.push(Decoration.node(b.pos, b.pos + b.node.nodeSize, { class: "ai-touch", "data-ai-agent": m.agent.label }));
  }
  return DecorationSet.create(state.doc, out);
}

/** The plugin keeps the last model; `tr.setMeta(decoKey, model)` redraws. */
export function assistantPlugin(slot: HTMLElement, initial: DecoModel): Plugin {
  let model = initial;
  return new Plugin<DecorationSet>({
    key: decoKey,
    state: {
      init: (_, st) => buildDecorations(st, model, slot),
      apply(tr, old, _o, st) {
        const next = tr.getMeta(decoKey) as DecoModel | undefined;
        if (next) model = next;
        if (next || tr.docChanged) {
          if (!next && tr.docChanged) model = { ...model, sel: model.sel && { from: tr.mapping.map(model.sel.from), to: tr.mapping.map(model.sel.to) }, slotAt: model.slotAt == null ? null : tr.mapping.map(model.slotAt) };
          return buildDecorations(st, model, slot);
        }
        return old;
      },
    },
    props: { decorations: (st) => decoKey.getState(st) },
  });
}
