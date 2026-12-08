import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import { formatSize, parseReleases, publicRelease, siteRelease } from "./release";

const base = "https://github.com/silvio-l/gitoodo/releases/";
const valid = {
  version: "0.2.0",
  page: `${base}tag/v0.2.0`,
  mac: {
    url: `${base}download/v0.2.0/Gitoodo_0.2.0_aarch64.dmg`,
    size: 14_200_000,
    sha256: "a".repeat(64),
    signed: true,
  },
  windows: {
    url: `${base}download/v0.2.0/Gitoodo_0.2.0_x64-setup.exe`,
    size: 9_800_000,
    sha256: "b".repeat(64),
    signed: true,
  },
};

describe("parseReleases", () => {
  it("reads the checked-in file", () => {
    const file = JSON.parse(
      readFileSync(new URL("../releases.json", import.meta.url), "utf8"),
    ) as unknown;
    expect(() => parseReleases(file)).not.toThrow();
  });

  it("knows 'no release yet'", () => {
    expect(parseReleases({ release: null })).toBeNull();
  });

  it("accepts a complete release", () => {
    expect(parseReleases({ release: valid })).toEqual(valid);
    const msi = { ...valid.windows, url: `${base}download/v0.2.0/Gitoodo_0.2.0_x64_en-US.msi` };
    expect(parseReleases({ release: { ...valid, windows: msi } })?.windows.url).toMatch(/\.msi$/);
    const msix = { ...valid.windows, url: `${base}download/v0.2.0/Gitoodo-0.2.0-windows-x64.msix` };
    expect(parseReleases({ release: { ...valid, windows: msix } })?.windows.url).toMatch(/\.msix$/);
  });

  it("fails the build on anything incomplete or foreign", () => {
    expect(() => parseReleases({})).toThrow();
    expect(() => parseReleases({ release: { ...valid, version: "latest" } })).toThrow();
    expect(() =>
      parseReleases({
        release: { ...valid, mac: { ...valid.mac, url: "https://evil.test/x.dmg" } },
      }),
    ).toThrow();
    expect(() =>
      parseReleases({
        release: { ...valid, mac: { ...valid.mac, url: `${base}download/v0.2.0/x.zip` } },
      }),
    ).toThrow();
    expect(() =>
      parseReleases({ release: { ...valid, windows: { ...valid.windows, sha256: "XYZ" } } }),
    ).toThrow();
    expect(() =>
      parseReleases({ release: { ...valid, mac: { ...valid.mac, size: 0 } } }),
    ).toThrow();
    expect(() => parseReleases({ release: { ...valid, windows: undefined } })).toThrow();
    expect(() =>
      parseReleases({ release: { ...valid, windows: { ...valid.windows, signed: "yes" } } }),
    ).toThrow(/signed/);
  });

  it("counts an installer without a signed flag as unsigned", () => {
    const bare = { url: valid.windows.url, size: valid.windows.size, sha256: valid.windows.sha256 };
    expect(parseReleases({ release: { ...valid, windows: bare } })?.windows.signed).toBe(false);
  });
});

describe("the release manifest of scripts/release-manifest.py", () => {
  const manifest = {
    schemaVersion: 1,
    version: "0.2.0",
    tag: "v0.2.0",
    releaseUrl: `${base}tag/v0.2.0`,
    downloads: {
      mac: {
        file: "Gitoodo-0.2.0-macos-arm64.dmg",
        url: `${base}download/v0.2.0/Gitoodo-0.2.0-macos-arm64.dmg`,
        size: 14_200_000,
        sha256: "a".repeat(64),
        kind: "dmg",
        signed: true,
      },
      windows: {
        file: "Gitoodo-0.2.0-windows-x64-setup.exe",
        url: `${base}download/v0.2.0/Gitoodo-0.2.0-windows-x64-setup.exe`,
        size: 9_800_000,
        sha256: "b".repeat(64),
        kind: "nsis",
        signed: false,
      },
    },
    assets: [],
  };

  it("is read as it lies beside the installers", () => {
    expect(parseReleases(manifest)).toEqual({
      version: "0.2.0",
      page: `${base}tag/v0.2.0`,
      mac: {
        url: manifest.downloads.mac.url,
        size: 14_200_000,
        sha256: "a".repeat(64),
        signed: true,
      },
      windows: {
        url: manifest.downloads.windows.url,
        size: 9_800_000,
        sha256: "b".repeat(64),
        signed: false,
      },
    });
  });

  it("passes the Windows signature state through", () => {
    const signed = { ...manifest.downloads.windows, signed: true };
    const r = parseReleases({ ...manifest, downloads: { ...manifest.downloads, windows: signed } });
    expect(r?.windows.signed).toBe(true);
  });

  it("offers an MSIX as the Windows installer", () => {
    const msix = {
      ...manifest.downloads.windows,
      url: `${base}download/v0.2.0/Gitoodo-0.2.0-windows-x64.msix`,
    };
    const r = parseReleases({ ...manifest, downloads: { ...manifest.downloads, windows: msix } });
    expect(r?.windows.url).toMatch(/\.msix$/);
  });

  it("fails without both installers", () => {
    expect(() =>
      parseReleases({ ...manifest, downloads: { mac: manifest.downloads.mac } }),
    ).toThrow();
  });
});

describe("publicRelease", () => {
  it("refuses a public build without a release", () => {
    expect(() => publicRelease(null)).toThrow(/--production/);
    const r = parseReleases({ release: valid });
    expect(publicRelease(r)).toBe(r);
  });
});

describe("siteRelease", () => {
  const mode = { production: false, prelaunch: false };
  const r = parseReleases({ release: valid });

  it("keeps a local preview without a release", () => {
    expect(siteRelease(null, mode)).toBeNull();
    expect(siteRelease(r, mode)).toBe(r);
  });

  it("fails the production build without a release unless pre-launch is asked for", () => {
    expect(() => siteRelease(null, { ...mode, production: true })).toThrow(/--production/);
    expect(siteRelease(r, { ...mode, production: true })).toBe(r);
    expect(siteRelease(null, { ...mode, production: true, prelaunch: true })).toBeNull();
  });

  it("refuses the pre-launch site once a release exists", () => {
    expect(() => siteRelease(r, { ...mode, production: true, prelaunch: true })).toThrow(
      /--prelaunch/,
    );
  });
});

describe("formatSize", () => {
  it("shows megabytes in the page language", () => {
    expect(formatSize(14_200_000, "en")).toBe("14 MB");
    expect(formatSize(9_800_000, "de")).toBe("9,8 MB");
  });
});
