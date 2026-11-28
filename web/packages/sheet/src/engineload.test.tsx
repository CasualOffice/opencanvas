// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// @vitest-environment jsdom
// RLB-04 (sheet-block :86 on CI): Sam's grid never showed B3 = "=A3*2" that Priya filled down.
// The engine loads asynchronously; an edit that arrived after the engine had read the sheet and
// before React re-subscribed the observer with the engine went to the old observer (engine still
// null): it re-rendered but never reached the engine, so the formula had no value, for good.
import { createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import * as Y from "yjs";
import { loadSheetEngine, setEngineSource } from "./engine/engine";
import { createSheetBlock, readSheets, setInput } from "./model";
import { useBlock } from "./SheetBlock";

interface Fs { readFileSync(p: string): Uint8Array<ArrayBuffer> }
const { readFileSync } = (await import(/* @vite-ignore */ ["node", "fs"].join(":"))) as Fs;
// Under jsdom `import.meta.url` is an http URL; the file's own path is in `import.meta.filename`.
const here = (import.meta as { filename?: string }).filename ?? "";
const wasm = readFileSync(here.replace(/engineload\.test\.tsx$/, "engine/oc_sheet.wasm"));

const tick = () => new Promise<void>((r) => setTimeout(r, 0));
let root: Root | null = null;
afterEach(() => {
  root?.unmount();
  root = null;
});

it("an edit that lands while the engine is being handed to the grid still gets its value", async () => {
  let release = () => undefined as void;
  const gate = new Promise<void>((r) => (release = r));
  setEngineSource(async () => {
    await gate;
    return wasm.buffer.slice(wasm.byteOffset, wasm.byteOffset + wasm.byteLength) as ArrayBuffer;
  });
  const doc = new Y.Doc();
  const [block, sheet] = createSheetBlock(doc);
  const s0 = readSheets(doc, block)[0];
  setInput(doc, block, sheet, s0.rows[0], s0.cols[0], "3");

  let shown: Map<string, string> | null = null;
  function Probe() {
    shown = useBlock(doc, block, () => undefined).shown.current;
    return null;
  }
  const el = document.createElement("div");
  root = createRoot(el);
  root.render(createElement(Probe));
  for (let i = 0; i < 3; i++) await tick();

  // Runs right after the grid's own handler (same promise, registered later): the engine has
  // read the sheet, React has not re-rendered yet. A remote B1 = A1*2 arrives now.
  const landed = loadSheetEngine().then((e) => {
    const sheets = readSheets(doc, block);
    setInput(doc, block, sheet, s0.rows[0], s0.cols[1], e.toIds("=A1*2", sheet, sheets));
  });
  release();
  await landed;
  for (let i = 0; i < 5; i++) await tick();
  const s = readSheets(doc, block)[0];
  expect(shown!.get(`${sheet}:${s.rows[0]}:${s.cols[1]}`)).toBe("6");
});
