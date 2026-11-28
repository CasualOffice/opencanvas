// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

import { describe, expect, it } from "vitest";
import { categoryCounts, filterItems, flat, NO_FILTERS, permDiff, permWords, whereToFind, type Item } from "./model";

const item = (id: string, over: Partial<Item> = {}): Item => ({
  id,
  version: "1.0.0",
  title: id,
  summary: "",
  publisher: { id: id.split(".")[0], name: "Pub" },
  kinds: ["view"],
  permissions: {},
  registry: "marketplace",
  registryTitle: "OpenCanvas Marketplace",
  verified: true,
  standing: { state: "ok", needs: [] },
  action: "install",
  installed: null,
  ...over,
});

describe("marketplace model", () => {
  it("names every permission as the server does", () => {
    expect(flat({ canvas: "write", "view.rows": true, network: ["https://b.example", "https://a.example"], server: true })).toEqual([
      "canvas.read",
      "canvas.write",
      "network:https://a.example",
      "network:https://b.example",
      "server",
      "view.rows",
    ]);
    expect(flat({ canvas: "none" })).toEqual([]);
  });

  it("diffs an update's permissions", () => {
    const d = permDiff({ "view.rows": true, canvas: "write" }, { "view.rows": true, canvas: "write", network: ["https://uploads.northbeam.example"] });
    expect(d.added).toEqual(["network:https://uploads.northbeam.example"]);
    expect(d.kept).toEqual(["canvas.read", "canvas.write", "view.rows"]);
  });

  it("says whether an origin is already allowed", () => {
    expect(permWords("network:https://api.github.com", "Acme", ["https://api.github.com"]).detail).toMatch(/Already on/);
    expect(permWords("network:https://x.example", "Acme").detail).toMatch(/Not on your allowed list/);
    expect(permWords("network:https://x.example", "Acme").title).toBe("Connect to x.example");
  });

  it("filters and counts by category under the other filters", () => {
    const items = [
      item("a.lanes"),
      item("b.pandoc", { kinds: ["exporter"], permissions: { server: true } }),
      item("c.okr", { kinds: ["block"], verified: false }),
    ];
    expect(filterItems(items, { ...NO_FILTERS, category: "import-export" }).map((i) => i.id)).toEqual(["b.pandoc"]);
    const counts = categoryCounts(items, { ...NO_FILTERS, browserOnly: true, verifiedOnly: true });
    expect(counts.all).toBe(1);
    expect(counts["import-export"]).toBe(0);
    expect(filterItems(items, { ...NO_FILTERS, q: "OKR" }).map((i) => i.id)).toEqual(["c.okr"]);
  });

  it("names where an installed plugin shows up", () => {
    expect(whereToFind(["view"])).toBe("Add view on any database");
    expect(whereToFind(["importer", "exporter"])).toBe("Import, Export");
  });
});
