// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// SHEET-06: a live view of a database draws its grid before the code that links it (SheetLink)
// has loaded. These are the cells typed in until then; the link writes them to the database
// first, instead of putting the database's old values over them.
import * as Y from "yjs";

/** Collects the cells (`row:column`) edited here into `into`, until the returned stop. */
export function collectEdits(sheet: Y.Map<unknown>, into: Set<string>): () => void {
  const on = (events: Y.YEvent<Y.AbstractType<unknown>>[], tr: Y.Transaction) => {
    // The link's own writes come from an object origin (LINK_ORIGIN).
    if (!tr.local || (tr.origin as { source?: string } | null)?.source === "@opencanvas/sheet/link") return;
    for (const e of events) {
      // sheets > <sheet> > cells [> <row:column>]
      if (e.path[2] !== "cells") continue;
      if (e.path.length > 3) into.add(String(e.path[3]));
      else e.changes.keys.forEach((_, k) => into.add(k));
    }
  };
  sheet.observeDeep(on);
  return () => sheet.unobserveDeep(on);
}
