// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// Whether someone's own AI is at work on this page, or left suggestions to review (docs/45 §4.6).
// Tiny and in the initial bundle; what it shows is the lazy chunk src/agent.
import { useEffect, useState } from "react";
import type * as Y from "yjs";
import type { Awareness } from "y-protocols/awareness";

function hasWork(root: Y.Map<unknown>, aw: Awareness): boolean {
  for (const st of aw.getStates().values()) if (st.agent === true && st.run) return true;
  for (const v of root.values()) {
    const get = (k: string) => (v as { get?(k: string): unknown }).get?.(k) ?? (v as Record<string, unknown>)[k];
    if (get("status") === "pending" && String(get("origin")).startsWith("mcp:")) return true;
  }
  return false;
}

export function useAgentWork(doc: Y.Doc, aw: Awareness): boolean {
  const [on, setOn] = useState(false);
  useEffect(() => {
    const root = doc.getMap<unknown>("suggestions");
    // Stays mounted once it was needed: the last answer must not vanish mid-click.
    const f = () => setOn((v) => v || hasWork(root, aw));
    setOn(hasWork(root, aw));
    aw.on("change", f);
    root.observeDeep(f);
    return () => {
      aw.off("change", f);
      root.unobserveDeep(f);
    };
  }, [doc, aw]);
  return on;
}
