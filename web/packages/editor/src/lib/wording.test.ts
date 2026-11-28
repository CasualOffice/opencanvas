// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// ADR-048 (skip the start screen) and ADR-049 (temporary-canvas wording), from the approved
// Mattermost S2f and Matrix S5-S7b prototypes. The meeting wording is what Jitsi shows today.
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

// vitest runs from the package directory.
const src = (f: string) => readFileSync(resolve(process.cwd(), "src", f), "utf8");
import { appMode, demoLaunch, showsGallery, temporaryWording, wordingOf } from "./wording";

describe("temporary wording", () => {
  it("defaults to the meeting wording Jitsi shows, unchanged", () => {
    expect(wordingOf(undefined)).toBe("meeting");
    expect(wordingOf("chat")).toBe("meeting");
    const m = temporaryWording(wordingOf(undefined));
    expect(m.note).toBe("This canvas is not saved anywhere. It is deleted when the meeting ends; download a copy to keep it.");
    expect(m.pill).toBe("Not saved anywhere. Deleted when the meeting ends.");
    expect(m.endedTitle).toBe("This canvas ended with the meeting");
    expect(m.endedSub).toBe("It has been deleted and cannot be reopened. Copies you downloaded are yours to keep.");
    expect(m.startNew).toBeNull();
    expect(m.revokedTitle).toBeNull();
    expect(m.viewOnly).toBeNull();
  });

  it("uses the approved room wording (MX S5, S5 tooltip, S6a, S7a, S7b)", () => {
    const r = temporaryWording(wordingOf("room"));
    expect(r.note).toBe("This canvas isn't saved anywhere. It's deleted after everyone has closed it; download a copy to keep it.");
    expect(r.pill).toBe("Not saved anywhere. Deleted after everyone closes it.");
    expect(r.endedTitle).toBe("This canvas ended when everyone left");
    expect(r.endedSub).toBe("It was deleted and can't be reopened. Copies you downloaded are yours to keep.");
    expect(r.startNew).toBe("Start a new canvas");
    expect(r.revokedTitle).toBe("You're no longer in this room, so this canvas is closed");
    expect(r.revokedSub).toBe("Only room members can open it. Join the room again to come back. Copies you downloaded are yours to keep.");
    expect(r.viewOnly).toBe("You can view this canvas. Room moderators can edit.");
  });

  it("words the version history panel of a temporary canvas per host (VH-01d frame 8c)", () => {
    const m = temporaryWording("meeting");
    expect(m.historyTitle).toBe("This canvas is temporary");
    expect(m.historySub).toBe("It isn't saved anywhere and is deleted when the meeting ends, so it has no versions. Download a copy to keep one.");
    const r = temporaryWording("room");
    expect(r.historyTitle).toBe("This canvas is temporary");
    expect(r.historySub).toBe("It isn't saved anywhere and is deleted after everyone has closed it, so it has no versions. Download a copy to keep one.");
  });

  it("is what the editor renders: no meeting sentence is hard-coded in the components", () => {
    for (const f of ["App.tsx", "components/TopBar.tsx"]) {
      expect(src(f), f).not.toContain("when the meeting ends");
      expect(src(f), f).not.toContain("ended with the meeting");
    }
    expect(src("App.tsx")).toContain("showsGallery(");
  });
});

describe("start screen", () => {
  const base = { isNew: true, storage: "host", role: "edit", empty: true, hash: "#t=01ABC" };
  it("shows the template picker for a new, empty canvas by default", () => {
    expect(showsGallery(base)).toBe(true);
  });
  it("skips it for a typed file, which opens in app mode (FTY-02)", () => {
    expect(showsGallery({ ...base, hash: "#t=01ABC&app=spreadsheet" })).toBe(false);
    expect(appMode("#t=01ABC&app=whiteboard")).toBe("whiteboard");
    expect(appMode("#t=01ABC&app=database&block=b_1")).toBe("database");
    expect(appMode("#t=01ABC&app=slides")).toBe(null);
    expect(appMode("#t=01ABC")).toBe(null);
  });

  it("skips it when the host launched with start=page (ADR-048)", () => {
    expect(showsGallery({ ...base, hash: "#t=01ABC&start=page" })).toBe(false);
    expect(showsGallery({ ...base, hash: "#t=01ABC&start=page&block=b_1" })).toBe(false);
    expect(showsGallery({ ...base, hash: "#t=01ABC&start=other" })).toBe(true);
  });
  it("never shows it for temporary, viewers, or canvases with content", () => {
    expect(showsGallery({ ...base, storage: "ephemeral" })).toBe(false);
    expect(showsGallery({ ...base, role: "view" })).toBe(false);
    expect(showsGallery({ ...base, empty: false })).toBe(false);
    expect(showsGallery({ ...base, isNew: false })).toBe(false);
  });
});

describe("demoLaunch (WS-DEMO: the Workspace demo opens files in `#demo`)", () => {
  it("reads the typed file, a new file, the host chrome and the name", () => {
    expect(demoLaunch("#demo")).toEqual({ app: null, blank: false, hostChrome: false, name: null });
    expect(demoLaunch("#demo&app=spreadsheet&new=1&chrome=host&name=Q4%20budget")).toEqual({ app: "spreadsheet", blank: true, hostChrome: true, name: "Q4 budget" });
    expect(demoLaunch("#demo&app=whiteboard")).toEqual({ app: "whiteboard", blank: false, hostChrome: false, name: null });
  });
  it("ignores anything else", () => {
    expect(demoLaunch("#demo&app=slides&chrome=editor&new=0").app).toBeNull();
    expect(demoLaunch("#demo&chrome=editor&new=0")).toMatchObject({ blank: false, hostChrome: false });
    expect(demoLaunch("#demo&name=" + "x".repeat(300)).name).toHaveLength(120);
  });
});
