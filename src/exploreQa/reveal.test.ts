import { describe, expect, it } from "vitest";
import { nextItemRevealDelay, revealCount } from "./reveal";

describe("revealCount", () => {
  it("starts at one character and caps at total", () => {
    expect(revealCount(0, 10)).toBe(1);
    expect(revealCount(21, 10)).toBe(1);
    expect(revealCount(22, 10)).toBe(2);
    expect(revealCount(10_000, 10)).toBe(10);
    expect(revealCount(50, 0)).toBe(0);
  });
});

describe("nextItemRevealDelay", () => {
  it("shows the first card quickly then spaces the rest", () => {
    expect(nextItemRevealDelay(0)).toBe(90);
    expect(nextItemRevealDelay(1)).toBe(320);
    expect(nextItemRevealDelay(4)).toBe(320);
  });
});
