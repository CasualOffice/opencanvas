// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// What an agent's run looks like to this browser (docs/45 §4.3): the server's awareness entry,
// checked, and which one bar shows. Names and notes come from other systems: rendered as text only.
import type { Suggestion } from "../assistant/suggestions";

export interface RunSection {
  id: string;
  heading: string;
  intent: string;
  done: boolean;
}
export interface AgentRun {
  id: string;
  client: string;
  forId: string;
  status: "writing" | "done" | "stopped" | "lost";
  summary: string;
  /** Top-level blocks it wrote. */
  blocks: number;
  sections: RunSection[];
  blockId: string | null;
}

const str = (v: unknown) => (typeof v === "string" ? v : "");

export function readRuns(states: Map<number, Record<string, unknown>>): AgentRun[] {
  const out: AgentRun[] = [];
  states.forEach((st) => {
    const r = st.run as Record<string, unknown> | undefined;
    if (st.agent !== true || !r || typeof r !== "object" || !str(r.id)) return;
    const status = (["writing", "done", "stopped", "lost"] as const).find((s) => s === r.status);
    if (!status) return;
    out.push({
      id: str(r.id),
      client: str(r.client) || "An AI app",
      forId: str(r.forId),
      status,
      summary: str(r.summary),
      blocks: typeof r.blocks === "number" ? r.blocks : 0,
      sections: (Array.isArray(r.sections) ? r.sections : []).map((s) => ({ id: str(s?.id), heading: str(s?.heading), intent: str(s?.intent), done: s?.done === true })),
      blockId: str((st.cursor as { blockId?: unknown } | null | undefined)?.blockId) || null,
    });
  });
  return out.sort((a, b) => (a.id < b.id ? -1 : 1));
}

export interface ReviewGroup {
  client: string;
  ids: string[];
}

/** Pending suggestions of one app over MCP: the one that has waited longest. */
export function reviewGroup(suggs: Suggestion[]): ReviewGroup | null {
  const all = suggs.filter((s) => s.status === "pending" && s.origin.startsWith("mcp:"));
  if (!all.length) return null;
  const app = (s: Suggestion) => s.origin.split("#")[0];
  const mine = all.filter((s) => app(s) === app(all[0]));
  return { client: all[0].client || "Your AI app", ids: mine.map((s) => s.id) };
}

export type Bar = { kind: "writing" | "ended"; run: AgentRun; text: string } | { kind: "review"; group: ReviewGroup; text: string } | null;

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** One bar at a time: who is writing, then how your own run ended, then what waits for review. */
export function pickBar(runs: AgentRun[], suggs: Suggestion[], meId: string): Bar {
  const at = (r: AgentRun) => `${r.sections.filter((s) => s.done).length} of ${r.sections.length}`;
  const now = runs.find((r) => r.status === "writing");
  if (now) return { kind: "writing", run: now, text: `${now.client} is writing${now.sections.length ? `, ${at(now)}` : ""}` };
  // Keep and Undo all are for the person the agent worked for; others just see the page.
  const mine = runs.find((r) => r.forId === meId && (r.blocks > 0 || r.status !== "done"));
  if (mine) {
    const some = mine.sections.length ? ` ${at(mine)} sections written.` : "";
    const wrote = mine.sections.length ? plural(mine.sections.length, "section") : plural(mine.blocks, "block");
    const text =
      mine.status === "stopped" ? `${mine.client} was stopped.${some}` : mine.status === "lost" ? `${mine.client} stopped responding.${some}` : `${mine.client} wrote ${wrote}`;
    return { kind: "ended", run: mine, text };
  }
  const group = reviewGroup(suggs);
  return group && { kind: "review", group, text: `${group.client}: ${group.ids.length} to review` };
}
