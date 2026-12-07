import { describe, expect, it } from "vitest";
import generated from "../../public/third-party-notices.json";
import { filterPackages, type ThirdPartyNotices, type ThirdPartyPackage } from "./AboutTab";

const pkg = (name: string, license: string): ThirdPartyPackage => ({
  ecosystem: "rust",
  name,
  version: "1.0.0",
  license,
  platforms: ["windows"],
  url: `https://crates.io/crates/${name}/1.0.0`,
  texts: [],
});

describe("filterPackages", () => {
  const list = [pkg("serde", "MIT OR Apache-2.0"), pkg("selectors", "MPL-2.0"), pkg("ring", "ISC")];

  it("keeps everything for an empty query", () => {
    expect(filterPackages(list, "  ")).toHaveLength(3);
  });

  it("matches name and license, every word, ignoring case", () => {
    expect(filterPackages(list, "mpl").map((p) => p.name)).toEqual(["selectors"]);
    expect(filterPackages(list, "SER apache").map((p) => p.name)).toEqual(["serde"]);
    expect(filterPackages(list, "ser mpl")).toHaveLength(0);
  });
});

describe("public/third-party-notices.json", () => {
  const notices = generated as unknown as ThirdPartyNotices;

  it("gives every package at least one text, and every text it names exists", () => {
    expect(notices.format).toBe(1);
    expect(notices.packages.length).toBeGreaterThan(0);
    for (const p of notices.packages) {
      expect(p.texts.length, `${p.name} ${p.version}`).toBeGreaterThan(0);
      for (const id of p.texts) expect(notices.texts[id], `${p.name}: ${id}`).toBeTruthy();
    }
  });

  it("covers the three parts of the app", () => {
    const ecosystems = new Set(notices.packages.map((p) => p.ecosystem));
    expect([...ecosystems].sort()).toEqual(["android", "npm", "rust"]);
  });
});
