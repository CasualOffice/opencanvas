// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice
// @vitest-environment jsdom

import { describe, expect, it, vi } from "vitest";
import { createElement } from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { ShellCtx } from "./overlay";
import { StatusPopover } from "./TopMenus";
import { TopBar, type TopBarProps } from "./TopBar";

const bar = (p: Partial<TopBarProps>) => {
  const props = { meta: { title: "Plan", icon: "file-text", tone: "gray" }, parent: "", hostName: "Acme", role: "edit", peers: [], following: null, openThreads: 0, commentsOpen: false, wide: true, canExport: true, canDownload: true, ...p } as unknown as TopBarProps;
  const el = document.createElement("div");
  el.innerHTML = renderToStaticMarkup(createElement(TopBar, props));
  return el;
};

describe("the header of a temporary canvas (UX-11)", () => {
  it('says "Temporary" once; the status says what that means for saving', () => {
    const el = bar({ temporary: true, save: { kind: "temporary" } });
    expect(el.textContent!.match(/temporary/gi)).toHaveLength(1);
    expect(el.querySelector(".temp-pill")!.textContent).toBe("Temporary");
    expect(el.querySelector(".status .lbl")!.textContent).toBe("Not saved");
  });
  it("the status says the page is not saved, never that it saves on its own", async () => {
    const host = document.body.appendChild(document.createElement("div"));
    const root = createRoot(host);
    flushSync(() => root.render(createElement(ShellCtx.Provider, { value: { root: host, compact: false } }, createElement(StatusPopover, { anchor: { left: 0, right: 0, top: 0, bottom: 0 }, save: { kind: "temporary" }, hostName: "Acme", temporaryNote: "Not saved anywhere. Deleted when the meeting ends.", onClose() {}, onRetry() {} }))));
    await vi.waitFor(() => expect(document.querySelector(".pad")).not.toBeNull());
    expect(document.body.textContent).toContain("Not saved anywhere. Deleted when the meeting ends. Download a copy to keep it.");
    expect(document.body.textContent).not.toMatch(/saves to|Saving paused/);
    root.unmount();
  });
});
