// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

import { expect, it } from "vitest";
import * as Y from "yjs";
import { createSheetFrom, linkOf, sheetsRoot, syncLinked, type LinkedDb } from "@opencanvas/sheet";
import { collectEdits } from "./early";

const snap = (v: string): LinkedDb => ({ fields: [{ id: "f1", name: "Item", type: "title" }], rows: [{ id: "r1", cells: [v] }, { id: "r2", cells: [""] }] });

it("collects the cells a person types in, not the link's own writes or other people's", () => {
  const doc = new Y.Doc();
  const b = createSheetFrom(doc, "x", [], { db: "d1", snap: snap("Food") });
  expect(linkOf(doc, b)).toBe("d1");
  const block = sheetsRoot(doc).get(b) as Y.Map<unknown>;
  const got = new Set<string>();
  const stop = collectEdits(block, got);
  const cells = ([...(block.get("sheets") as Y.Map<Y.Map<unknown>>).values()][0].get("cells") as Y.Map<Y.Map<unknown>>);
  syncLinked(doc, b, snap("Lunch"), true);
  const other = new Y.Doc();
  Y.applyUpdate(other, Y.encodeStateAsUpdate(doc));
  const theirs = [...((other.getMap("sheets").get(b) as Y.Map<unknown>).get("sheets") as Y.Map<Y.Map<unknown>>).values()][0].get("cells") as Y.Map<Y.Map<unknown>>;
  got.clear();
  theirs.get("r1:f1")!.set("in", "Remote");
  Y.applyUpdate(doc, Y.encodeStateAsUpdate(other));
  expect([...got]).toEqual([]);
  cells.get("r1:f1")!.set("in", "Catering");
  cells.set("r2:f1", new Y.Map([["in", "Print"]]));
  expect([...got].sort()).toEqual(["r1:f1", "r2:f1"]);
  stop();
  cells.get("r1:f1")!.set("in", "Later");
  expect(got.size).toBe(2);
});
