import { describe, expect, it } from "vitest";
import { revealCount } from "./reveal";

describe("revealCount", () => {
  it("starts at one character and caps at total", () => {
    expect(revealCount(0, 10)).toBe(1);
    expect(revealCount(21, 10)).toBe(1);
    expect(revealCount(22, 10)).toBe(2);
    expect(revealCount(10_000, 10)).toBe(10);
    expect(revealCount(50, 0)).toBe(0);
  });
});
