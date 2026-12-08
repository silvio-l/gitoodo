import { describe, expect, it } from "vitest";

import { containPad, heroLayer, pixelRatio, systemMode, type MotionEnv } from "./fallback";

const capable: MotionEnv = {
  reducedMotion: false,
  webgl: true,
  saveData: false,
  deviceMemory: 8,
  cores: 8,
};

describe("system graphic: fallback rules", () => {
  it("animates on a capable device", () => {
    expect(systemMode(capable)).toBe("animated");
    expect(heroLayer(capable)).toBe(true);
  });

  it("reduced motion keeps the static frame and drops the hero layer", () => {
    const env = { ...capable, reducedMotion: true };
    expect(systemMode(env)).toBe("static");
    expect(heroLayer(env)).toBe(false);
  });

  it("without WebGL the static SVG stays", () => {
    const env = { ...capable, webgl: false };
    expect(systemMode(env)).toBe("static");
    expect(heroLayer(env)).toBe(false);
  });

  it("data saving and weak devices skip only the decorative hero layer", () => {
    for (const env of [
      { ...capable, saveData: true },
      { ...capable, deviceMemory: 4 },
      { ...capable, deviceMemory: 2 },
      { ...capable, cores: 2 },
    ]) {
      expect(heroLayer(env)).toBe(false);
      expect(systemMode(env)).toBe("animated");
    }
  });

  it("unknown memory and cores do not block the hero layer", () => {
    expect(heroLayer({ ...capable, deviceMemory: undefined, cores: undefined })).toBe(true);
  });

  it("caps the pixel ratio", () => {
    expect(pixelRatio(3, 2)).toBe(2);
    expect(pixelRatio(3, 1.5)).toBe(1.5);
    expect(pixelRatio(1, 2)).toBe(1);
    expect(pixelRatio(Number.NaN, 2)).toBe(1);
    expect(pixelRatio(0, 2)).toBe(1);
  });

  it("contains the frame in the element without cutting it", () => {
    expect(containPad(200, 100, 2)).toEqual({ padX: 0, padY: 0 });
    expect(containPad(400, 100, 2)).toEqual({ padX: 0.5, padY: 0 });
    expect(containPad(100, 100, 2)).toEqual({ padX: 0, padY: 0.5 });
    expect(containPad(0, 100, 2)).toEqual({ padX: 0, padY: 0 });
  });
});
