// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// The `suggestions` Y root (ADR-033, docs/24 §6.3): `{id → {id, by, name, origin, ops, status, at}}`.
// Ops: `editText` (`textEdits: [{find, replace}]`), `replace`, `delete`, `insertAfter` and `append`.
// The server stores new content as `blocks` (+ `ext` data for SDK blocks) and the text the target
// had as `was`. The editor shows each pending one inline; accepting applies it as the accepting
// person, rejecting only marks it. Accepting is all or nothing (AP-01).
// Model text is never HTML: inserted links are Markdown `[label](href)` and go through safeHref.
import * as Y from "yjs";
import type { Editor } from "@tiptap/core";
import type { Transaction } from "@tiptap/pm/state";
import { Fragment, type Node as PMNode } from "@tiptap/pm/model";
import { EXT_ROOT } from "../ext/model";
import { safeHref } from "../lib/urls";

export const SUGGESTIONS = "suggestions";
export const SUGG_ORIGIN = { source: "assistant-review" };

export interface TextEdit {
  find: string;
  replace: string;
}
export interface SuggOp {
  op: string;
  blockId?: string;
  textEdits?: TextEdit[];
  /** Text of the target when it was suggested; a different text now makes the op stale. */
  was?: string;
  /** New content as Tiptap nodes with ids. */
  blocks?: Json[];
  /** SDK block data to write with it: `{dataId: fields}`. */
  ext?: Record<string, Json>;
}
type Json = Record<string, unknown>;
const isObj = (v: unknown): v is Json => !!v && typeof v === "object" && !Array.isArray(v);
export interface Suggestion {
  id: string;
  origin: string;
  /** The app that suggested it over MCP, as the server knows it. */
  client?: string;
  status: "pending" | "accepted" | "rejected" | "stale";
  ops: SuggOp[];
  at: number;
}

function asSuggestion(v: unknown): Suggestion | null {
  if (!v || typeof v !== "object") return null;
  const o = (v instanceof Y.Map ? v.toJSON() : v) as Record<string, unknown>;
  if (typeof o.id !== "string" || !Array.isArray(o.ops)) return null;
  const ops = (o.ops as unknown[])
    .filter((x): x is Record<string, unknown> => !!x && typeof x === "object")
    .map((x) => ({
      op: String(x.op ?? ""),
      blockId: typeof x.blockId === "string" ? x.blockId : undefined,
      textEdits: Array.isArray(x.textEdits)
        ? (x.textEdits as unknown[]).filter((t): t is TextEdit => !!t && typeof (t as TextEdit).find === "string" && typeof (t as TextEdit).replace === "string")
        : undefined,
      was: typeof x.was === "string" ? x.was : undefined,
      blocks: Array.isArray(x.blocks) ? (x.blocks as unknown[]).filter(isObj) : undefined,
      ext: isObj(x.ext) ? Object.fromEntries(Object.entries(x.ext).filter((e): e is [string, Json] => isObj(e[1]))) : undefined,
    }));
  const status = (["pending", "accepted", "rejected", "stale"] as const).find((s) => s === o.status) ?? "pending";
  return { id: o.id, origin: typeof o.origin === "string" ? o.origin : "", client: typeof o.client === "string" ? o.client : undefined, status, ops, at: typeof o.at === "number" ? o.at : 0 };
}

export const suggestionsRoot = (doc: Y.Doc) => doc.getMap<unknown>(SUGGESTIONS);

/** Every suggestion, oldest first. */
export function readSuggestions(doc: Y.Doc): Suggestion[] {
  const out: Suggestion[] = [];
  suggestionsRoot(doc).forEach((v) => {
    const s = asSuggestion(v);
    if (s) out.push(s);
  });
  return out.sort((a, b) => a.at - b.at || (a.id < b.id ? -1 : 1));
}

/** Inline Markdown links in model text: `[label](href)`. Everything else stays plain text. */
const MD_LINK = /\[([^\]\n]{1,200})\]\(([^)\s]{1,2000})\)/g;
export type Piece = { text: string; href?: string };
export function pieces(s: string): Piece[] {
  const out: Piece[] = [];
  let at = 0;
  for (const m of s.matchAll(MD_LINK)) {
    if (m.index! > at) out.push({ text: s.slice(at, m.index) });
    // An unsafe target (javascript:, data:, ...) keeps its label and loses the link.
    out.push({ text: m[1], href: safeHref(m[2]) });
    at = m.index! + m[0].length;
  }
  if (at < s.length) out.push({ text: s.slice(at) });
  return out;
}

/** What a text edit changes: the removed and inserted middle, after the common prefix and suffix. */
export function diffEdit(e: TextEdit): { removed: string; inserted: string } {
  const a = e.find, b = e.replace;
  let p = 0;
  while (p < a.length && p < b.length && a[p] === b[p]) p++;
  let q = 0;
  while (q < a.length - p && q < b.length - p && a[a.length - 1 - q] === b[b.length - 1 - q]) q++;
  return { removed: a.slice(p, a.length - q), inserted: b.slice(p, b.length - q) };
}

const jsonText = (n: Json): string =>
  typeof n.text === "string" ? n.text : Array.isArray(n.content) ? n.content.filter(isObj).map(jsonText).filter(Boolean).join(" ") : "";
const clip = (t: string) => (t.length > 120 ? t.slice(0, 119).trimEnd() + "…" : t);

/** A suggestion with several changes: accepting applies all of them, so all of them are named. */
function describeAll(s: Suggestion): { removed: string; inserted: Piece[]; label: string } {
  const gone: string[] = [], added: string[] = [];
  let unnamed = 0;
  for (const o of s.ops) {
    for (const e of o.textEdits ?? []) {
      const d = diffEdit(e);
      gone.push(d.removed.trim());
      added.push(pieces(d.inserted.trim()).map((p) => p.text).join(""));
    }
    if (o.op === "replace" || o.op === "delete") {
      if (o.was?.trim()) gone.push(o.was.trim());
      else if (o.op === "delete") unnamed++;
    }
    added.push(...(o.blocks ?? []).map(jsonText));
  }
  const removed = clip(gone.filter(Boolean).join(" ")), text = clip(added.filter(Boolean).join(" "));
  const more = unnamed ? `remove ${unnamed} ${unnamed === 1 ? "block" : "blocks"}` : "";
  const label = [removed && `remove “${removed}”`, text && `add “${text}”`, more].filter(Boolean).join(", ") || `${s.ops.length} changes`;
  return { removed, inserted: text ? [{ text }] : removed ? [] : [{ text: label }], label };
}

/** One line for the inline chip and screen readers, e.g. "link to Tasks · row 1". Plain text. */
export function describe(s: Suggestion): { removed: string; inserted: Piece[]; label: string } {
  if (s.ops.length > 1 || (s.ops[0]?.textEdits?.length ?? 0) > 1) return describeAll(s);
  const e = s.ops[0]?.textEdits?.[0];
  if (!e) {
    const op = s.ops[0];
    if (!op) return { removed: "", inserted: [], label: "change" };
    const removed = op.op === "replace" || op.op === "delete" ? clip(op.was ?? "") : "";
    const text = clip((op.blocks ?? []).map(jsonText).filter(Boolean).join(" "));
    const kind = op.op === "delete" ? "remove this block" : "add content";
    const label = [removed && `remove “${removed}”`, text && `add “${text}”`].filter(Boolean).join(", ") || kind;
    return { removed, inserted: text ? [{ text }] : removed ? [] : [{ text: kind }], label };
  }
  const { removed, inserted } = diffEdit(e);
  const ins = pieces(inserted.trim());
  const link = ins.length === 1 && ins[0].href !== undefined ? ins[0] : null;
  const label = link ? `link to ${link.text}` : [removed ? `remove “${removed.trim()}”` : "", inserted.trim() ? `add “${ins.map((p) => p.text).join("")}”` : ""].filter(Boolean).join(", ");
  return { removed, inserted: link ? [{ text: `link to ${link.text}`, href: link.href }] : ins, label: label || "change" };
}

export function findBlock(state: { doc: PMNode }, blockId: string): { node: PMNode; pos: number } | null {
  let hit: { node: PMNode; pos: number } | null = null;
  state.doc.descendants((node, pos) => {
    if (hit) return false;
    if (node.attrs?.blockId === blockId) {
      hit = { node, pos };
      return false;
    }
    return true;
  });
  return hit;
}

function setStatus(doc: Y.Doc, id: string, status: Suggestion["status"]) {
  const root = suggestionsRoot(doc);
  const cur = root.get(id);
  if (cur instanceof Y.Map) cur.set("status", status);
  else if (cur && typeof cur === "object") root.set(id, { ...(cur as object), status });
}

/** A block's text nodes joined without separators, like `text_nodes` on the server. */
function blockText(node: PMNode): string {
  let t = "";
  node.descendants((n) => {
    if (n.isText) t += n.text;
    return true;
  });
  return t;
}

/** `accepted`: every op applied. `stale`: the text it was based on changed; marked stale, page
 *  untouched. `failed`: this editor cannot apply it; still pending, page untouched. */
export type AcceptResult = "accepted" | "stale" | "failed";
class Refused extends Error {
  constructor(readonly result: "stale" | "failed") {
    super(result);
  }
}

function applyTextEdit(tr: Transaction, blockId: string, e: TextEdit) {
  const schema = tr.doc.type.schema;
  const link = schema.marks.link;
  const at = editRange(tr, blockId, e);
  if (!at) throw new Refused("stale");
  const { inserted } = diffEdit(e);
  const nodes = pieces(inserted).filter((pc) => pc.text).map((pc) => schema.text(pc.text, pc.href && link ? [link.create({ href: pc.href })] : []));
  tr.replaceWith(at.from, at.to, nodes);
}

/** What a text edit takes away, as positions in the document; null when its text has changed. */
export function editRange(state: { doc: PMNode }, blockId: string, e: TextEdit): { from: number; to: number } | null {
  const b = findBlock(state, blockId);
  if (!b) return null;
  // Text positions inside the block.
  let text = "";
  const at: number[] = [];
  b.node.descendants((n, p) => {
    if (n.isText) for (let i = 0; i < n.text!.length; i++) (text += n.text![i]), at.push(b.pos + 1 + p + i);
    return true;
  });
  const i = text.indexOf(e.find);
  if (i < 0) return null;
  const { removed } = diffEdit(e);
  let p = 0;
  while (p < e.find.length && p < e.replace.length && e.find[p] === e.replace[p]) p++;
  const from = i + p < at.length ? at[i + p] : at.length ? at[at.length - 1] + 1 : b.pos + 1;
  return { from, to: from + removed.length };
}

/** Puts `nodes` in place of `size` positions at `pos`, only where the schema allows it. A list
 *  suggested for a place inside a list adds its items there. */
function place(tr: Transaction, pos: number, size: number, nodes: PMNode[]) {
  const $p = tr.doc.resolve(pos);
  const from = $p.index();
  const to = from + (size ? 1 : 0);
  let content = Fragment.from(nodes);
  if (!$p.parent.canReplace(from, to, content) && nodes.length === 1) content = nodes[0].content;
  if (!$p.parent.canReplace(from, to, content)) throw new Refused("failed");
  tr.replaceWith(pos, pos + size, content);
}

function removeBlock(tr: Transaction, pos: number) {
  let $p = tr.doc.resolve(pos);
  // The last item takes its list with it.
  while ($p.depth > 0 && $p.parent.childCount === 1) $p = tr.doc.resolve($p.before());
  const size = $p.nodeAfter!.nodeSize;
  const empty = tr.doc.type.schema.nodes.paragraph;
  place(tr, $p.pos, size, $p.depth === 0 && $p.parent.childCount === 1 ? [empty.create()] : []);
}

function applyOp(tr: Transaction, before: PMNode, op: SuggOp) {
  if (op.op === "editText") {
    if (!op.blockId || !op.textEdits?.length) throw new Refused("failed");
    for (const e of op.textEdits) applyTextEdit(tr, op.blockId, e);
    return;
  }
  if (!["replace", "delete", "insertAfter", "append"].includes(op.op)) throw new Refused("failed");
  let nodes: PMNode[] = [];
  if (op.op !== "delete") {
    if (!op.blocks?.length) throw new Refused("failed");
    nodes = op.blocks.map((b) => {
      const n = tr.doc.type.schema.nodeFromJSON(b);
      n.check();
      return n;
    });
  }
  if (op.op === "append") return place(tr, tr.doc.content.size, 0, nodes);
  if (!op.blockId) throw new Refused("failed");
  if (op.op !== "insertAfter") {
    // Against the page as it was, so an earlier op of the same suggestion does not count.
    if (op.was === undefined) throw new Refused("failed");
    const was = findBlock({ doc: before }, op.blockId);
    if (!was || blockText(was.node) !== op.was) throw new Refused("stale");
  }
  const b = findBlock(tr, op.blockId);
  if (!b) throw new Refused("stale");
  if (op.op === "insertAfter") place(tr, b.pos + b.node.nodeSize, 0, nodes);
  else if (op.op === "replace") place(tr, b.pos, b.node.nodeSize, nodes);
  else removeBlock(tr, b.pos);
}

function writeExt(doc: Y.Doc, ops: SuggOp[]) {
  const root = doc.getMap<unknown>(EXT_ROOT);
  for (const op of ops)
    for (const [id, fields] of Object.entries(op.ext ?? {})) {
      let m = root.get(id);
      if (!(m instanceof Y.Map)) root.set(id, (m = new Y.Map<unknown>()));
      for (const [k, v] of Object.entries(fields)) (m as Y.Map<unknown>).set(k, v);
    }
}

/** Applies a suggestion as the accepting person (their undo stack, their authorship): every op,
 *  or none of them. */
export function acceptSuggestion(editor: Editor, doc: Y.Doc, s: Suggestion): AcceptResult {
  const { tr } = editor.state;
  try {
    if (!s.ops.length) throw new Refused("failed");
    for (const op of s.ops) applyOp(tr, editor.state.doc, op);
  } catch (e) {
    // Anything but a refusal is the schema saying no (an unknown or misplaced node).
    const result = e instanceof Refused ? e.result : "failed";
    if (result === "stale") doc.transact(() => setStatus(doc, s.id, "stale"), SUGG_ORIGIN);
    return result;
  }
  if (s.ops.some((o) => o.ext)) doc.transact(() => writeExt(doc, s.ops), SUGG_ORIGIN);
  if (tr.docChanged) editor.view.dispatch(tr);
  doc.transact(() => setStatus(doc, s.id, "accepted"), SUGG_ORIGIN);
  return "accepted";
}

/** What to tell the person when some of what they accepted was not applied; null when all was. */
export function acceptNotice(results: AcceptResult[]): string | null {
  const stale = results.filter((r) => r === "stale").length;
  const failed = results.filter((r) => r === "failed").length;
  const n = (k: number) => (k === 1 ? "1 suggestion wasn’t applied" : `${k} suggestions weren’t applied`);
  return (
    [stale && `${n(stale)}: the text changed since.`, failed && `${n(failed)} and ${failed === 1 ? "is" : "are"} still open.`].filter(Boolean).join(" ") || null
  );
}

export function rejectSuggestion(doc: Y.Doc, id: string) {
  doc.transact(() => setStatus(doc, id, "rejected"), SUGG_ORIGIN);
}
