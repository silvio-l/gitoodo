import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { CarryHostStatus, HostEntry } from "../../core/hostsApi";
import { HostCarry } from "./HostCarry";

const host = (patch: Partial<HostEntry> = {}): HostEntry => ({
  name: "hpbox",
  ssh: "me@hpbox",
  max_workers: null,
  agents_off: [],
  checked: null,
  desktop: null,
  desktop_use: { mode: "off" },
  ...patch,
});

const held: CarryHostStatus = {
  on: true,
  same_user: true,
  in_sync: true,
  held: true,
  prefer: false,
  credentials: ["FORGE_TOKEN"],
};

function render(entry: HostEntry, status: CarryHostStatus | undefined): string {
  return renderToStaticMarkup(
    createElement(HostCarry, {
      testId: "carry",
      host: entry,
      status,
      disabled: false,
      onSet: () => undefined,
      onRetry: () => undefined,
    }),
  );
}

describe("the machine card's carried setup (#1416)", () => {
  it("says a machine switched off while away loses it at its next contact", () => {
    const html = render(host({ carry: false }), held);
    expect(html).toContain('data-testid="carry-leaving"');
    expect(html).toContain("Will be removed at the next contact.");
  });

  it("names a switched-off credential that is still there", () => {
    const html = render(host({ carry: true, carry_off: ["FORGE_TOKEN"] }), held);
    expect(html).toContain("Switched-off credentials (FORGE_TOKEN)");
  });

  it("says nothing once the machine confirmed the drop", () => {
    expect(render(host({ carry: false }), { ...held, held: false, credentials: [] })).not.toContain(
      "carry-leaving",
    );
    expect(render(host({ carry: true }), held)).not.toContain("carry-leaving");
  });
});
