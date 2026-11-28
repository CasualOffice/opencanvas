// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice
// @vitest-environment jsdom
// An Undo toast stays until it times out; a passive message cannot replace it (o-columns on CI).

import { afterEach, describe, expect, it, vi } from "vitest";
import { toast, toastStore } from "./store";

afterEach(() => { vi.useRealTimers(); toastStore.set(null); });

describe("toast", () => {
  it("a passive message does not replace an Undo toast", () => {
    vi.useFakeTimers();
    toast("Column removed", { action: { label: "Undo", run: () => {} } });
    toast("Saved");
    expect(toastStore.get()?.text).toBe("Column removed");
    vi.advanceTimersByTime(5001);
    expect(toastStore.get()).toBeNull();
  });
  it("a new action toast still replaces an older one", () => {
    toast("One", { action: { label: "Undo", run: () => {} } });
    toast("Two", { action: { label: "Undo", run: () => {} } });
    expect(toastStore.get()?.text).toBe("Two");
  });
});
