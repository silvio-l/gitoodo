import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import { setLanguage } from "../../i18n";
import { HostNameField, hostNameFix, hostNameMessage, labelHostProblem } from "./HostNameField";
import { addressOffer, withAddress, withAddressName, withTypedName } from "./machineForm";
import { RemoteAssistant } from "./RemoteAssistant";

const noop = () => undefined;

function field(value: string, taken = {}): string {
  return renderToStaticMarkup(
    createElement(HostNameField, {
      testId: "n",
      label: "Name",
      hint: "quiet hint",
      value,
      taken,
      disabled: false,
      onChange: noop,
    }),
  );
}

function textOf(html: string, testId: string): string | undefined {
  return new RegExp(`data-testid="${testId}"[^>]*>([^<]*)<`).exec(html)?.[1];
}

const EMPTY = { name: "", nameEdited: false, host: "", user: "", port: "22", split: false };

describe("machine name field (#750)", () => {
  beforeEach(() => {
    setLanguage("de");
  });

  it("shows the quiet hint for a valid name", () => {
    const html = field("pc840-windows");
    expect(html).toContain('aria-invalid="false"');
    expect(textOf(html, "n-hint")).toBe("quiet hint");
    expect(html).toContain('aria-describedby="n-hint n-lowered"');
    expect(html).not.toContain('data-testid="n-fix"');
  });

  it("names the offending characters inline, translated, with a one-click fix", () => {
    const html = field("Mac Studio von Alex");
    expect(html).toContain('aria-invalid="true"');
    expect(html).toContain('data-problem="invalid_char"');
    expect(textOf(html, "n-hint")).toContain("Nicht erlaubt: Leerzeichen.");
    expect(textOf(html, "n-fix")).toBe("„mac-studio-von-alex“ verwenden");
  });

  it("offers a free variant for a taken name", () => {
    setLanguage("en");
    const html = field("build", { satellites: ["build"] });
    expect(textOf(html, "n-hint")).toBe("A worker machine is already called “build”.");
    expect(textOf(html, "n-fix")).toBe("Use “build-2”");
    expect(hostNameFix("build", { satellites: ["build", "build-2"] })).toBe("build-3");
  });

  it("explains every problem in words, never with the backend's English", () => {
    setLanguage("en");
    expect(hostNameMessage({ code: "uppercase", chars: ["M", "B"] }, "macbook")).toBe(
      "Capital letters are not allowed: “M”, “B”.",
    );
    expect(hostNameMessage({ code: "too_long", length: 40 }, "x")).toBe(
      "At most 32 characters, this has 40.",
    );
    expect(hostNameMessage({ code: "reserved" }, "local")).toContain("reserved");
    expect(hostNameMessage({ code: "this_machine" }, "mac")).toBe(
      "“mac” is already a name of this machine.",
    );
  });

  it("tells why a label can never name a machine", () => {
    expect(labelHostProblem("host:Mac", "Mac")).toBeNull();
    expect(labelHostProblem("host:mac_studio", "mac_studio")).toContain("„_“");
  });
});

describe("add worker machine: address first, name follows (#750)", () => {
  beforeEach(() => {
    setLanguage("de");
  });

  it("the real case: pc-840g8.local proposes pc-840g8, a typed PC840-Windows is stored lower-cased", () => {
    let f = withAddress(EMPTY, "pc-840g8.local", false);
    expect(f.name).toBe("pc-840g8");
    expect(f.nameEdited).toBe(false);
    // The field lower-cases while typing; the user's own name then sticks.
    f = withTypedName(f, "pc840-windows");
    expect(f.nameEdited).toBe(true);
    f = withAddress(f, "pc-840g8.lan", false);
    expect(f.name).toBe("pc840-windows");
    expect(addressOffer(f, {}, null)).toBe("pc-840g8");
    f = withAddressName(f);
    expect(f).toMatchObject({ name: "pc-840g8", nameEdited: false });
    expect(addressOffer(f, {}, null)).toBeNull();
  });

  it("splits a pasted ssh address into user, address and port", () => {
    const f = withAddress(EMPTY, "ssh://alex@pc-840g8.local:2222", true);
    expect(f).toMatchObject({
      host: "pc-840g8.local",
      user: "alex",
      port: "2222",
      split: true,
      name: "pc-840g8",
    });
    // Typing `box:2` does not move the port yet; leaving the field does.
    expect(withAddress(EMPTY, "box:2", false).host).toBe("box:2");
    expect(withAddress(EMPTY, "box:2", true)).toMatchObject({ host: "box", port: "2" });
  });

  it("an IP address proposes no name", () => {
    expect(withAddress(EMPTY, "192.168.1.10", false).name).toBe("");
  });

  it("puts the address before the name and shows a prefilled name lower-cased", () => {
    const html = renderToStaticMarkup(
      createElement(RemoteAssistant, {
        hosts: [],
        onAdded: noop,
        initialName: "PC840-Windows",
        coresPerWorker: 4,
      }),
    );
    const hostAt = html.indexOf('data-testid="settings-hosts-add-host"');
    const nameAt = html.indexOf('data-testid="settings-hosts-add-name"');
    expect(hostAt).toBeGreaterThan(-1);
    expect(nameAt).toBeGreaterThan(hostAt);
    expect(html).toContain('value="pc840-windows"');
    expect(html).toContain("Name in Gitoodo (für host:-Labels)");
    expect(html).toMatch(
      /data-testid="settings-hosts-add-scan"[^>]*disabled=""|disabled=""[^>]*data-testid="settings-hosts-add-scan"/,
    );
  });
});
