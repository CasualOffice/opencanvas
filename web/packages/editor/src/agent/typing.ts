// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// An AI writes like a person (docs/45 §4.3): a named cursor, and its text typed out. Over MCP a
// change arrives whole, so this only plays it out on screen: the document already holds all of it,
// and hiding is done with decorations. The server marks whose change comes next
// (`cursor.typing`), so what people write is never held back. Loaded after the first paint.
import type { Editor } from "@tiptap/core";
import type { Node as PMNode } from "@tiptap/pm/model";
import { Plugin, PluginKey, type EditorState } from "@tiptap/pm/state";
import { Decoration, DecorationSet, type EditorView } from "@tiptap/pm/view";
import { ySyncPluginKey } from "@tiptap/y-tiptap";
import type { Awareness } from "y-protocols/awareness";
import { findBlock } from "../assistant/suggestions";
import { readableOn } from "../lib/color";
import { typingRuns } from "./state";
import "./typing.css";

/** One piece to type: text inside one text block, or a whole block such as a chart. */
interface Work {
  who: number;
  atom: boolean;
  /** Characters on screen. */
  shown: number;
  started: boolean;
  done: boolean;
}
export interface Unit {
  w: Work;
  from: number;
  to: number;
}
interface Leaf {
  node: PMNode;
  pos: number;
}
interface Agent {
  name: string;
  /** Null: someone's own AI, in the AI colour. An agent account has a colour like anyone. */
  color: string | null;
  runId: string | null;
  here: boolean;
  typing: boolean;
  /** Its last change added text to type. */
  got: boolean;
  /** Where it stands when its last change added none (a ticked box, a suggestion, a sheet). */
  spot: string | null;
  wait: number;
  budget: number;
  /** Characters a second, kept until nothing waits: long text must not slow down near its end. */
  cps: number;
}

/** More pieces than this at once (a restored or imported page) just appear. */
const MAX_UNITS = 400;
const BASE_CPS = 38;
/** However much waits, it is on the page within about this many seconds. */
const CATCH_UP = 5;
const LINGER = 2500;

export const typingKey = new PluginKey<Unit[]>("agent-typing");

const text = (n: PMNode) => n.textBetween(0, n.content.size, "\ufffc", "\ufffc");

function leaves(doc: PMNode, from: number, to: number): Leaf[] {
  const out: Leaf[] = [];
  const size = doc.content.size;
  const a = Math.max(0, Math.min(from, size));
  doc.nodesBetween(a, Math.min(size, Math.max(to, a + 1)), (node, pos) => {
    if (node.isTextblock || (node.isBlock && node.isAtom)) {
      out.push({ node, pos });
      return false;
    }
    return true;
  });
  return out;
}

/** Same start and same end of two texts, not overlapping. */
function ends(a: string, b: string): [number, number] {
  const max = Math.min(a.length, b.length);
  let p = 0;
  while (p < max && a[p] === b[p]) p++;
  let s = 0;
  while (s < max - p && a[a.length - 1 - s] === b[b.length - 1 - s]) s++;
  return [p, s];
}

function pair(olds: Leaf[], news: Leaf[]): Map<Leaf, Leaf> {
  const out = new Map<Leaf, Leaf>();
  const left = new Set(olds);
  const pass = (same: (o: PMNode, n: PMNode) => boolean) => {
    for (const n of news) {
      if (out.has(n)) continue;
      for (const o of left)
        if (o.node.type === n.node.type && same(o.node, n.node)) {
          out.set(n, o);
          left.delete(o);
          break;
        }
    }
  };
  pass((o, n) => o === n);
  pass((o, n) => !!n.attrs.blockId && o.attrs.blockId === n.attrs.blockId);
  pass((o, n) => o.isTextblock && o.content.size > 0 && text(o) === text(n));
  // A block that never had an id and was edited: mostly the same text.
  pass((o, n) => {
    if (!o.isTextblock || (o.attrs.blockId && n.attrs.blockId)) return false;
    const [a, b] = [text(o), text(n)];
    const [p, s] = ends(a, b);
    return p + s > 0 && (p + s) * 2 >= Math.min(a.length, b.length);
  });
  return out;
}

/**
 * Yjs replaces the whole document for every remote change, so positions cannot be mapped the usual
 * way: compares the two documents, moves `units` along and lists what was added.
 */
export function follow(old: PMNode, doc: PMNode, units: Unit[]): { units: Unit[]; added: { from: number; to: number; atom: boolean }[] } {
  const start = old.content.findDiffStart(doc.content);
  if (start == null) return { units, added: [] };
  let { a, b } = old.content.findDiffEnd(doc.content)!;
  const over = start - Math.min(a, b);
  if (over > 0) (a += over), (b += over);
  const olds = leaves(old, start, a);
  const news = leaves(doc, start, b);
  if (news.length > MAX_UNITS || olds.length > MAX_UNITS * 4) return { units: [], added: [] };
  const pairs = pair(olds, news);
  const back = new Map([...pairs].map(([n, o]) => [o, n]));
  const moved = units.flatMap((u): Unit[] => {
    const at = olds.find((o) => u.from >= o.pos && u.to <= o.pos + o.node.nodeSize);
    if (!at) {
      if (u.to <= start) return [u];
      return u.from >= a ? [{ ...u, from: u.from + b - a, to: u.to + b - a }] : [];
    }
    const n = back.get(at);
    if (!n) return [];
    if (u.w.atom) return [{ ...u, from: n.pos, to: n.pos + n.node.nodeSize }];
    const [p] = ends(text(at.node), text(n.node));
    const grow = n.node.content.size - at.node.content.size;
    const go = (x: number) => {
      const off = x - at.pos - 1;
      return n.pos + 1 + Math.max(0, Math.min(n.node.content.size, off <= p ? off : off + grow));
    };
    const from = go(u.from);
    return [{ ...u, from, to: Math.max(from, go(u.to)) }];
  });
  const added = news.flatMap((n) => {
    const o = pairs.get(n);
    if (n.node.isAtom && !n.node.isTextblock) return o ? [] : [{ from: n.pos, to: n.pos + n.node.nodeSize, atom: true }];
    const [p, s] = o ? ends(text(o.node), text(n.node)) : [0, 0];
    const at = { from: n.pos + 1 + p, to: n.pos + 1 + n.node.content.size - s, atom: false };
    return o && at.to <= at.from ? [] : [at];
  });
  return { units: moved, added };
}

/**
 * Text still to come in the paragraph you stand in is shown at once: a cursor at the edge of hidden
 * text belongs to neither side, so the browser would put your letters now before it, now after it.
 */
function stepInto(state: EditorState, units: Unit[]): Unit[] {
  const { from, to } = state.selection;
  return units.map((u) => {
    if (u.w.done) return u;
    const at = state.doc.resolve(u.from);
    const mine = u.w.atom ? from < u.to && to > u.from : from <= at.end() && to >= at.start();
    return mine ? { ...u, w: { ...u.w, started: true, done: true, shown: u.to - u.from } } : u;
  });
}

const weight = (u: Unit) => (u.w.atom ? 14 : Math.max(1, u.to - u.from - u.w.shown));

/** The end of the last text in a block, or the block itself when it has none of its own. */
function standAt(state: EditorState, id: string): { pos: number } | { from: number; to: number } | null {
  const b = findBlock(state, id);
  if (!b) return null;
  if (b.node.isTextblock) return { pos: b.pos + b.node.nodeSize - 1 };
  let end: number | null = null;
  b.node.descendants((n, p) => {
    if (n.isTextblock) end = b.pos + 1 + p + n.nodeSize - 1;
    return !n.isTextblock;
  });
  return end == null ? { from: b.pos, to: b.pos + b.node.nodeSize } : { pos: end };
}

function caret(a: Agent, busy: boolean): HTMLElement {
  const el = document.createElement("span");
  el.className = "collaboration-carets__caret ag-caret" + (busy ? "" : " idle");
  el.contentEditable = "false";
  const l = document.createElement("span");
  l.className = "collaboration-carets__label";
  l.textContent = a.name;
  if (a.color) {
    el.style.borderColor = l.style.background = a.color;
    l.style.color = readableOn(a.color);
  }
  el.append(l);
  return el;
}

function draw(state: EditorState, agents: Map<number, Agent>): DecorationSet {
  const units = typingKey.getState(state) ?? [];
  const out: Decoration[] = [];
  const hide = (from: number, to: number) => out.push(Decoration.node(from, to, { class: "ag-hide" }));
  const outline = (from: number, to: number, a: Agent) =>
    out.push(Decoration.node(from, to, { class: "ag-at", "data-ai-agent": a.name, ...(a.color ? { style: `--ag:${a.color};--ag-on:${readableOn(a.color)}` } : {}) }));
  // Positions of blocks that nothing shows of yet.
  const wait = new Set<number>();
  let lo = Infinity;
  let hi = 0;
  for (const u of units) {
    if (u.w.done) continue;
    if (u.w.started) {
      if (!u.w.atom && u.from + u.w.shown < u.to) out.push(Decoration.inline(u.from + u.w.shown, u.to, { class: "ag-hide" }));
      continue;
    }
    const whole = u.w.atom || (state.doc.resolve(u.from).parentOffset === 0 && state.doc.resolve(u.from).parent.content.size === u.to - u.from);
    if (!whole) {
      if (u.to > u.from) out.push(Decoration.inline(u.from, u.to, { class: "ag-hide" }));
      continue;
    }
    wait.add(u.w.atom ? u.from : u.from - 1);
    lo = Math.min(lo, u.from);
    hi = Math.max(hi, u.to);
  }
  if (wait.size) {
    // A list, row or table comes with its first text; a table cell keeps its place.
    const idle = (node: PMNode, pos: number): boolean => {
      if (node.isTextblock || node.isAtom) return wait.has(pos);
      let all = node.childCount > 0;
      node.forEach((c, off) => (all = all && idle(c, pos + 1 + off)));
      return all;
    };
    state.doc.nodesBetween(Math.max(0, lo - 1), Math.min(state.doc.content.size, hi + 1), (node, pos) => {
      if (!node.isBlock) return false;
      if (/cell/.test(String(node.type.spec.tableRole ?? ""))) return true;
      if (!idle(node, pos)) return !node.isTextblock;
      hide(pos, pos + node.nodeSize);
      return false;
    });
  }
  agents.forEach((a, who) => {
    const mine = units.filter((u) => u.w.who === who);
    const now = mine.find((u) => u.w.started && !u.w.done);
    const u = now ?? (a.spot ? undefined : mine.filter((x) => x.w.done).pop());
    const at = u ? (u.w.atom ? u : { pos: u.from + Math.min(u.w.shown, u.to - u.from) }) : a.spot ? standAt(state, a.spot) : null;
    if (!at) return;
    if ("pos" in at) out.push(Decoration.widget(at.pos, () => caret(a, !!now), { key: `ag:${who}:${now ? 1 : 0}`, side: 9, ignoreSelection: true }));
    else outline(at.from, at.to, a);
  });
  return DecorationSet.create(state.doc, out);
}

const calm = () => document.hidden || matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Plays out what agents write in `editor`. Returns the function that stops it. */
export function installTyping(editor: Editor, awareness: Awareness): () => void {
  const agents = new Map<number, Agent>();
  let view: EditorView | null = null;
  let raf = 0;
  let last = 0;
  const timers = new Set<number>();
  const units = () => (view ? typingKey.getState(view.state) ?? [] : []);
  const redraw = () => {
    if (view && !view.isDestroyed) view.updateState(view.state);
  };
  const tell = () => {
    const busy = new Set(units().filter((u) => !u.w.done).map((u) => u.w.who));
    const ids = [...busy].map((w) => agents.get(w)?.runId).filter((x): x is string => !!x).sort();
    if (ids.join() !== typingRuns.get().join()) typingRuns.set(ids);
  };
  const flush = (who?: number) => {
    for (const u of units()) if (who == null || u.w.who === who) (u.w.done = true), (u.w.shown = u.to - u.from);
  };
  /** The cursor stays a moment after the last word, then leaves with its agent. */
  const leave = (who: number) => {
    const t = window.setTimeout(() => {
      timers.delete(t);
      const a = agents.get(who);
      if (!a || a.here || units().some((u) => u.w.who === who && !u.w.done)) return;
      agents.delete(who);
      redraw();
    }, LINGER);
    timers.add(t);
  };

  const step = (dt: number) => {
    const all = units();
    agents.forEach((a, who) => {
      const todo = all.filter((u) => u.w.who === who && !u.w.done);
      if (!todo.length) return;
      const cps = Math.max(a.cps, BASE_CPS, todo.reduce((n, u) => n + weight(u), 0) / CATCH_UP);
      a.cps = cps;
      const slow = BASE_CPS / cps;
      const paused = Math.min(a.wait, dt);
      a.wait -= paused;
      a.budget += (dt - paused) * cps * (0.6 + Math.random() * 0.8);
      for (const u of todo) {
        if (a.wait > 0) break;
        if (!u.w.started) {
          // Moving to the next place takes a moment, as it does for a person.
          u.w.started = true;
          a.wait = (u.w.atom ? 0.35 : 0.2) * slow;
          if (a.wait > 0.02) {
            a.budget = 0;
            break;
          }
        }
        if (u.w.atom) {
          u.w.done = true;
          continue;
        }
        const len = u.to - u.from;
        const n = Math.min(len - u.w.shown, Math.floor(a.budget));
        if (n <= 0 && len > u.w.shown) break;
        a.budget -= n;
        u.w.shown += n;
        const s = view!.state.doc.textBetween(u.from, u.to, "\ufffc", "\ufffc");
        // Never half of an emoji.
        if (/[\ud800-\udbff]/.test(s[u.w.shown - 1] ?? "") && u.w.shown < len) u.w.shown++;
        if (u.w.shown < len) {
          if (/[.!?:]/.test(s[u.w.shown - 1] ?? "")) a.wait = 0.12 * slow;
          break;
        }
        u.w.done = true;
      }
      if (!todo.every((u) => u.w.done)) return;
      a.cps = 0;
      if (!a.here) leave(who);
    });
  };
  const loop = (t: number) => {
    raf = 0;
    if (!view || view.isDestroyed) return;
    if (!units().some((u) => !u.w.done)) {
      // Someone may have stepped into the last of it.
      agents.forEach((a, who) => {
        a.cps = 0;
        if (!a.here) leave(who);
      });
      return tell();
    }
    // Redrawing would break an input method's composition.
    if (!view.composing && t - last >= 30) {
      if (calm()) flush();
      else step(Math.min(0.1, (t - last) / 1000));
      last = t;
      redraw();
      tell();
    }
    raf = requestAnimationFrame(loop);
  };
  const kick = () => {
    if (raf) return;
    last = performance.now();
    raf = requestAnimationFrame(loop);
  };

  const read = () => {
    const seen = new Set<number>();
    let changed = false;
    awareness.getStates().forEach((st, who) => {
      const c = st.cursor as { blockId?: unknown; typing?: unknown; anchor?: unknown } | null | undefined;
      const run = st.run as { id?: unknown; status?: unknown } | undefined;
      const u = st.user as { name?: unknown; color?: unknown } | undefined;
      // Entries with a real selection are people; the built-in assistant has neither mark.
      if (who === awareness.clientID || !u || c?.anchor != null) return;
      const own = st.agent === true;
      if (own ? !run : !c) return;
      if (own && run!.status !== "writing") {
        if (run!.status === "stopped" && agents.has(who)) flush(who), (changed = true);
        return;
      }
      seen.add(who);
      const old = agents.get(who);
      const a: Agent = old ?? { name: "", color: null, runId: null, here: true, typing: false, got: false, spot: null, wait: 0, budget: 0, cps: 0 };
      a.name = typeof u.name === "string" ? u.name : "AI";
      a.color = !own && typeof u.color === "string" && /^#[0-9a-f]{3,8}$/i.test(u.color) ? u.color : null;
      a.runId = own && typeof run!.id === "string" ? run!.id : null;
      a.here = true;
      const typing = c?.typing === true;
      if (typing && !a.typing) a.got = false;
      a.typing = typing;
      const spot = !typing && !a.got && typeof c?.blockId === "string" ? c.blockId : null;
      if (!typing && spot !== a.spot) (a.spot = spot), (changed = true);
      if (!old) agents.set(who, a), (changed = true);
    });
    agents.forEach((a, who) => {
      if (seen.has(who) || !a.here) return;
      a.here = a.typing = false;
      leave(who);
    });
    if (changed) redraw(), tell();
  };

  editor.registerPlugin(
    new Plugin<Unit[]>({
      key: typingKey,
      state: {
        init: () => [],
        apply(tr, old, before, after) {
          if (!tr.docChanged) return tr.selectionSet && old.length ? stepInto(after, old) : old;
          const yjs = (tr.getMeta(ySyncPluginKey) as { isChangeOrigin?: boolean } | undefined)?.isChangeOrigin;
          if (!yjs)
            return old.length
              ? stepInto(after, old.map((u) => ({ ...u, from: tr.mapping.map(u.from, u.w.atom ? 1 : -1), to: tr.mapping.map(u.to, u.w.atom ? -1 : 1) })).filter((u) => u.to >= u.from))
              : old;
          const who = [...agents].find(([, a]) => a.typing)?.[0];
          if (who == null && !old.length) return old;
          const f = follow(before.doc, after.doc, old);
          if (who == null || !f.added.length) return f.units;
          const a = agents.get(who)!;
          a.got = true;
          a.spot = null;
          // Only the last finished piece is still needed: the cursor stands there.
          const keep = f.units.filter((u) => !u.w.done);
          const next = [...keep, ...f.added.map(({ from, to, atom }) => ({ from, to, w: { who, atom, shown: 0, started: false, done: false } }))];
          // Without focus the selection is only where it was left, not where someone writes.
          return view?.hasFocus() ? stepInto(after, next) : next;
        },
      },
      props: { decorations: (st) => (agents.size ? draw(st, agents) : null) },
      view: (v) => {
        view = v;
        return {
          update: () => {
            if (units().some((u) => !u.w.done)) kick();
          },
        };
      },
    }),
  );
  awareness.on("change", read);
  read();
  return () => {
    awareness.off("change", read);
    cancelAnimationFrame(raf);
    timers.forEach((t) => window.clearTimeout(t));
    typingRuns.set([]);
    if (!editor.isDestroyed) editor.unregisterPlugin(typingKey);
  };
}
