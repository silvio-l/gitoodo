import { x25519 } from "@noble/curves/ed25519.js";
import { describe, expect, it } from "vitest";

import {
  AAD_PAIR,
  aadReply,
  decode,
  deviceKey,
  encode,
  open,
  pairingProof,
  readOffer,
  seal,
  startPairing,
  VERSION,
} from "./crypto";
import { MIN_PEER } from "./protocol";

const fill = (length: number, value: number): Uint8Array => new Uint8Array(length).fill(value);

describe("phone crypto", () => {
  // The same vector as `vector_matches_the_phone_side` in crates/mobile-protocol/src/crypto.rs.
  it("matches the desktop's vector", () => {
    expect(encode(pairingProof(fill(16, 9), fill(32, 1)))).toBe(
      "lGzdXQ5BTsPR46wt6kWhIoRXtcVEjCcCwzGuki0tBTQ",
    );
    const key = deviceKey(fill(32, 7), fill(16, 9), fill(32, 1), fill(32, 2));
    expect(encode(key)).toBe("Qv-lIkydLnpdk-H4o4Y1zzE3t62-3hWvvBMp0l48ZiI");
    const sealed = seal(key, "aad", "hello", fill(12, 3));
    expect(sealed).toBe("AwMDAwMDAwMDAwMD-2pDC0C7x-KJcrFY-fuio140-xT-");
    expect(open(key, "aad", sealed)).toBe("hello");
  });

  // The native app's client opens the same reply (`reply_vector_matches_the_phone_page` in
  // crates/mobile-protocol/src/phone/tests.rs).
  it("seals a reply as the native app's client reads it", () => {
    const key = deviceKey(fill(32, 7), fill(16, 9), fill(32, 1), fill(32, 2));
    const reply = '{"re":"r","ok":true,"data":1}';
    const sealed = seal(key, aadReply("dev"), reply, fill(12, 3));
    expect(sealed).toBe(
      "AwMDAwMDAwMDAwMD6C1dAg2HsP4CZsfqUncyXycSaS0KkyczRa8FP9G9uZHYMygIBRM5jfdRp-85",
    );
    expect(open(key, aadReply("dev"), sealed)).toBe(reply);
  });

  it("refuses foreign keys, labels and damaged messages", () => {
    const key = fill(32, 5);
    const sealed = seal(key, "a", "secret");
    expect(open(key, "b", sealed)).toBeNull();
    expect(open(fill(32, 6), "a", sealed)).toBeNull();
    expect(open(key, "a", "AAAA")).toBeNull();
    expect(open(key, "a", "not base64!")).toBeNull();
  });

  it("round-trips base64url", () => {
    const bytes = Uint8Array.from([0, 251, 255, 62, 63]);
    expect(decode(encode(bytes))).toEqual(bytes);
    expect(encode(bytes)).not.toMatch(/[+/=]/);
  });

  it("reads only well-formed pairing fragments", () => {
    const offer = { v: VERSION, k: "k", t: "t", x: 5 };
    const payload = encode(new TextEncoder().encode(JSON.stringify(offer)));
    expect(readOffer(`#pair=${payload}`)).toEqual(offer);
    expect(readOffer("")).toBeNull();
    expect(readOffer("#pair=!!")).toBeNull();
    // Any version reads; pairing decides whether the two ends meet (./protocol). A range and
    // unknown fields of a newer desktop are kept and ignored.
    const old = encode(new TextEncoder().encode(JSON.stringify({ ...offer, v: 1 })));
    expect(readOffer(`#pair=${old}`)).toEqual({ ...offer, v: 1 });
    const newer = encode(
      new TextEncoder().encode(JSON.stringify({ ...offer, v: 9, m: 2, extra: true })),
    );
    expect(readOffer(`#pair=${newer}`)).toEqual({ ...offer, v: 9, m: 2 });
    const broken = encode(new TextEncoder().encode(JSON.stringify({ ...offer, v: "3" })));
    expect(readOffer(`#pair=${broken}`)).toBeNull();
  });

  it("derives the key the desktop derives", () => {
    const hostSecret = x25519.utils.randomSecretKey();
    const hostPublic = x25519.getPublicKey(hostSecret);
    const token = fill(16, 4);
    const offer = { v: VERSION, k: encode(hostPublic), t: encode(token), x: 0 };
    const start = startPairing(offer, "Phone", 1000);
    const phonePublic = decode(start.body.p);
    const hostKey = deviceKey(
      x25519.getSharedSecret(hostSecret, phonePublic),
      token,
      phonePublic,
      hostPublic,
    );
    expect(encode(hostKey)).toBe(encode(start.key));
    expect(start.body.v).toBe(VERSION);
    expect(start.body.m).toBe(MIN_PEER);
    expect(startPairing(offer, "Phone", 1000, 2).body.v).toBe(2);
    expect(encode(pairingProof(token, phonePublic))).toBe(start.body.h);
    expect(JSON.parse(open(hostKey, AAD_PAIR, start.body.c) ?? "null")).toEqual({
      name: "Phone",
      ts: 1000,
    });
  });
});
