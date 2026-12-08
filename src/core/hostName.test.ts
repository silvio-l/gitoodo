import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  addressProblem,
  bareHost,
  checkHostName,
  HOST_LABEL_PREFIX,
  HOST_NAME_MAX,
  hostNameProblem,
  normalizeHostName,
  RESERVED_HOST_NAME,
  splitAddress,
  suggestHostName,
  userProblem,
} from "./hostName";

// Same table as crates/core/src/orchestration/config.rs (`host_names_follow_the_shared_contract`).
interface Contract {
  maxLength: number;
  reserved: string;
  labelPrefix: string;
  labelMaxLength: number;
  valid: string[];
  invalid: { name: string; problem: string; chars: string[] }[];
  normalize: [string, string][];
  suggest: [string, string][];
}
const CONTRACT = JSON.parse(
  readFileSync(new URL("../../tests/host-names.contract.json", import.meta.url), "utf8"),
) as Contract;

describe("host name rule (twin of the Rust validator)", () => {
  it("shares limits with the backend and fits every forge's label length", () => {
    expect(HOST_NAME_MAX).toBe(CONTRACT.maxLength);
    expect(RESERVED_HOST_NAME).toBe(CONTRACT.reserved);
    expect(HOST_LABEL_PREFIX).toBe(CONTRACT.labelPrefix);
    expect(HOST_LABEL_PREFIX.length + HOST_NAME_MAX).toBeLessThanOrEqual(CONTRACT.labelMaxLength);
  });

  it.each(CONTRACT.valid)("accepts %j", (name) => {
    expect(hostNameProblem(name)).toBeNull();
  });

  it.each(CONTRACT.invalid)("refuses $name as $problem", ({ name, problem, chars }) => {
    const found = hostNameProblem(name);
    expect(found?.code).toBe(problem);
    expect(found !== null && "chars" in found ? found.chars : []).toEqual(chars);
  });

  it.each(CONTRACT.normalize)("stores %j as %j", (raw, stored) => {
    expect(normalizeHostName(raw)).toBe(stored);
  });

  it.each(CONTRACT.suggest)("suggests a name for %j: %j", (raw, want) => {
    const got = suggestHostName(raw);
    expect(got).toBe(want);
    if (got !== "") expect(hostNameProblem(got)).toBeNull();
  });

  it("checks typed names as stored and against the known machines", () => {
    expect(checkHostName("PC840-Windows")).toBeNull();
    expect(checkHostName("  pc840 ")).toBeNull();
    expect(checkHostName("Mac Studio")?.code).toBe("invalid_char");
    expect(checkHostName("Build", { satellites: ["build"] })?.code).toBe("duplicate");
    expect(checkHostName("studio", { thisMachine: ["mac", "Studio"] })?.code).toBe("this_machine");
    expect(checkHostName("LOCAL")?.code).toBe("reserved");
    expect(checkHostName("")?.code).toBe("empty");
  });
});

describe("addresses and users before ssh sees them", () => {
  it("splits what users paste", () => {
    expect(splitAddress("ssh://alex@pc-840g8.local:2222")).toEqual({
      host: "pc-840g8.local",
      user: "alex",
      port: "2222",
    });
    expect(splitAddress("alex@pc-840g8.local")).toEqual({
      host: "pc-840g8.local",
      user: "alex",
      port: null,
    });
    expect(splitAddress("[fe80::1]:22")).toEqual({ host: "fe80::1", user: null, port: "22" });
    expect(splitAddress("fe80::1")).toEqual({ host: "fe80::1", user: null, port: null });
    expect(bareHost("ssh://me@box.lan:22/path")).toBe("box.lan");
  });

  it("names what ssh would refuse", () => {
    expect(addressProblem("pc-840g8.local")).toBeNull();
    expect(addressProblem("192.168.1.10")).toBeNull();
    expect(addressProblem("fe80::1")).toBeNull();
    expect(addressProblem("")?.code).toBe("empty");
    expect(addressProblem("mac studio")?.code).toBe("spaces");
    expect(addressProblem("-oProxyCommand=x")?.code).toBe("leading_dash");
    expect(addressProblem("box/x")).toEqual({ code: "invalid_char", chars: ["/"] });
    expect(addressProblem("a".repeat(254))?.code).toBe("too_long");
    expect(userProblem("alex")).toBeNull();
    expect(userProblem("first.last_2")).toBeNull();
    expect(userProblem("a b")?.code).toBe("spaces");
    expect(userProblem("me:pw")).toEqual({ code: "invalid_char", chars: [":"] });
  });
});
