// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// What an agent's run draws in the page (docs/45 §4.3): a note under each heading it has still to
// fill, its name on the block it last wrote and, without the assistant, its suggestions. Notes are
// decorations: they are never in the document, so no saved file can hold one.
import { Plugin, PluginKey, type EditorState } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";
import { suggestionDecorations } from "../assistant/deco";
import { findBlock, type Suggestion } from "../assistant/suggestions";
import type { AgentRun } from "./model";

export interface AgentDeco {
  runs: AgentRun[];
  suggestions: Suggestion[];
  canAccept: boolean;
  onAccept(id: string): void;
  onReject(id: string): void;
}

export const agentKey = new PluginKey<DecorationSet>("agent-runs");

function note(text: string, now: boolean): HTMLElement {
  const el = document.createElement("div");
  el.className = "ag-ph" + (now ? " now" : "");
  el.contentEditable = "false";
  // Static Lucide paths (loader-circle, clock); the note itself is text.
  el.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${now ? '<path d="M21 12a9 9 0 1 1-6.219-8.56"/>' : '<circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/>'}</svg>`;
  const t = document.createElement("span");
  t.textContent = text;
  el.append(t);
  return el;
}

function tag(client: string): HTMLElement {
  const el = document.createElement("div");
  el.className = "ai-touch ag-tag";
  el.contentEditable = "false";
  el.dataset.aiAgent = client;
  return el;
}

export function agentDecorations(state: EditorState, m: AgentDeco): DecorationSet {
  const out = suggestionDecorations(state, { ...m, focus: null });
  for (const r of m.runs) {
    if (r.status !== "writing") continue;
    const next = r.sections.find((s) => !s.done);
    for (const s of r.sections) {
      const b = s.done ? null : findBlock(state, s.id);
      if (!b) continue;
      const text = s.intent || "Coming up";
      out.push(Decoration.widget(b.pos + b.node.nodeSize, () => note(text, s === next), { key: `ag:${s.id}:${s === next ? 1 : 0}:${text}`, side: -1, ignoreSelection: true }));
    }
    const at = r.blockId ? findBlock(state, r.blockId) : null;
    if (at?.node.type.name === "table") {
      // A table scrolls sideways in its own box, which would cut the name off: it goes above.
      out.push(Decoration.widget(at.pos, () => tag(r.client), { key: `ag-tag:${r.client}`, side: -1, ignoreSelection: true }));
    } else if (at) out.push(Decoration.node(at.pos, at.pos + at.node.nodeSize, { class: "ai-touch", "data-ai-agent": r.client }));
  }
  return DecorationSet.create(state.doc, out);
}

/** `tr.setMeta(agentKey, model)` redraws. */
export function agentPlugin(initial: AgentDeco): Plugin {
  let model = initial;
  return new Plugin<DecorationSet>({
    key: agentKey,
    state: {
      init: (_, st) => agentDecorations(st, model),
      apply(tr, old, _o, st) {
        const next = tr.getMeta(agentKey) as AgentDeco | undefined;
        if (next) model = next;
        return next || tr.docChanged ? agentDecorations(st, model) : old;
      },
    },
    props: { decorations: (st) => agentKey.getState(st) },
  });
}
