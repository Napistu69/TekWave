import { describe, expect, it } from "vitest";
import { nextGrShown } from "./grMeter";

describe("gain-reduction meter", () => {
  it("follows the engine while playing and holds the deepest reading, easing back", () => {
    let shown = 0;
    shown = nextGrShown(shown, 6, true);
    expect(shown).toBe(6);
    shown = nextGrShown(shown, 2, true);
    expect(shown).toBeCloseTo(5.1, 5);
    shown = nextGrShown(shown, 9, true);
    expect(shown).toBe(9);
  });

  it("goes straight to 0 the moment playback stops, whatever it showed", () => {
    expect(nextGrShown(8.7, 8.7, false)).toBe(0);
    expect(nextGrShown(0.3, 0, false)).toBe(0);
    expect(nextGrShown(24, 24, false)).toBe(0);
  });

  it("stays at 0 while stopped and picks up again when playback restarts", () => {
    expect(nextGrShown(0, 5, false)).toBe(0);
    expect(nextGrShown(0, 5, true)).toBe(5);
  });

  it("ignores readings that are not numbers", () => {
    expect(nextGrShown(0, Number.NaN, true)).toBe(0);
    expect(nextGrShown(3, Number.NaN, true)).toBeCloseTo(2.55, 5);
  });
});
