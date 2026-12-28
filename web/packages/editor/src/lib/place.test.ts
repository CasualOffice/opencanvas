// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

import { describe, expect, it } from "vitest";
import { headingTo } from "./place";

const right = { left: 200, right: 400, top: 0, bottom: 300 };
const left = { left: -300, right: -100, top: 0, bottom: 300 };

describe("headingTo (INS-02): is the pointer on its way to the flyout?", () => {
  it("is, on the diagonal to its lowest item", () => {
    expect(headingTo({ x: 100, y: 20 }, { x: 130, y: 80 }, right)).toBe(true);
  });
  it("is, towards a flyout on the left", () => {
    expect(headingTo({ x: 0, y: 20 }, { x: -30, y: 80 }, left)).toBe(true);
  });
  it("is not, straight down, away from it, or below its corner", () => {
    expect(headingTo({ x: 100, y: 20 }, { x: 100, y: 80 }, right)).toBe(false);
    expect(headingTo({ x: 100, y: 20 }, { x: 80, y: 40 }, right)).toBe(false);
    expect(headingTo({ x: 100, y: 20 }, { x: 105, y: 80 }, right)).toBe(false);
  });
});
