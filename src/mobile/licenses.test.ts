import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { LicenceList } from "./Licences";
import list from "./licenses.json";

// The licence list the phone app shows (scripts/mobile-licenses.mjs). A dependency update that
// changes a listed version makes the list stale: run the script again.
const licences = list as LicenceList;
const cargoLock = readFileSync("Cargo.lock", "utf8");
const npmLock = JSON.parse(readFileSync("package-lock.json", "utf8")) as {
  packages: Record<string, { version?: string }>;
};

describe("the phone app's licence list", () => {
  it("lists crate and npm versions that are still locked", () => {
    const stale = licences.packages.filter((pkg) => {
      if (pkg.kind === "crate") {
        return !cargoLock.includes(`name = "${pkg.name}"\nversion = "${pkg.version}"\n`);
      }
      if (pkg.kind === "npm") {
        return npmLock.packages[`node_modules/${pkg.name}`]?.version !== pkg.version;
      }
      return false;
    });
    expect(stale.map((pkg) => `${pkg.name}@${pkg.version}`)).toEqual([]);
  });

  it("lists the app's own direct dependencies", () => {
    const names = new Set(licences.packages.map((pkg) => pkg.name));
    for (const name of ["tauri", "tauri-plugin-notification", "react", "@tauri-apps/api"]) {
      expect(names.has(name), name).toBe(true);
    }
  });

  it("gives every package a licence and every text index a text", () => {
    for (const pkg of licences.packages) {
      expect(pkg.license, pkg.name).not.toBe("");
      for (const index of pkg.texts) expect(licences.texts[index], pkg.name).toBeTruthy();
      // A crate or npm package always carries a text; Maven libraries may only name theirs.
      if (pkg.kind !== "maven") expect(pkg.texts.length, pkg.name).toBeGreaterThan(0);
    }
  });
});
