// The phone's half of the phone access protocol (docs/mobile.md, "Protocol"); the desktop's half
// is crates/core/src/mobile/crypto.rs with the same labels. A page on a local address is no
// secure context, so Web Crypto is missing: the audited noble libraries do X25519, HKDF-SHA256,
// HMAC-SHA256 and ChaCha20-Poly1305 in plain JavaScript; `crypto.getRandomValues` is available.

import { chacha20poly1305 } from "@noble/ciphers/chacha.js";
import { x25519 } from "@noble/curves/ed25519.js";
import { hkdf } from "@noble/hashes/hkdf.js";
import { hmac } from "@noble/hashes/hmac.js";
import { sha256 } from "@noble/hashes/sha2.js";
import { MIN_PEER, VERSION } from "./protocol";

export { VERSION };
const NONCE_LEN = 12;
const TAG_LEN = 16;
const DEVICE_KEY_INFO = "gitoodo-mobile-v1 device key";
const PROOF_LABEL = "gitoodo-mobile-v1 pair proof";
export const AAD_PAIR = "gitoodo-mobile-v1 pair";
export const AAD_PAIRED = "gitoodo-mobile-v1 paired";
export const aadCall = (device: string): string => `gitoodo-mobile-v1 call ${device}`;
export const aadReply = (device: string): string => `gitoodo-mobile-v1 reply ${device}`;

const text = new TextEncoder();

function concat(...parts: readonly Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((sum, p) => sum + p.length, 0));
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}

/** base64url without padding, as the desktop writes it. */
export function encode(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
}

/** Reads base64url (with or without padding); throws on anything else. */
export function decode(value: string): Uint8Array {
  if (!/^[A-Za-z0-9_-]*$/.test(value)) throw new Error("not base64url");
  const padded = value.replaceAll("-", "+").replaceAll("_", "/");
  const binary = atob(padded + "=".repeat((4 - (padded.length % 4)) % 4));
  return Uint8Array.from(binary, (c) => c.charCodeAt(0));
}

export function randomBytes(length: number): Uint8Array {
  return crypto.getRandomValues(new Uint8Array(length));
}

/** The QR code's payload, `Offer` in crates/core/src/mobile/mod.rs (`PairingOffer`). */
export interface Offer {
  readonly v: number;
  /** The oldest phone version the desktop serves; missing from a desktop before the window. */
  readonly m?: number;
  readonly k: string;
  readonly t: string;
  readonly x: number;
}

/**
 * Reads `#pair=<base64url(json)>`; `null` for anything else. An offer of any version reads;
 * pairing decides whether the two ends have a version in common (./protocol).
 */
export function readOffer(hash: string): Offer | null {
  const match = /^#?pair=([A-Za-z0-9_-]+)$/.exec(hash);
  if (match?.[1] === undefined) return null;
  try {
    const value: unknown = JSON.parse(new TextDecoder().decode(decode(match[1])));
    if (typeof value !== "object" || value === null) return null;
    const { v, m, k, t, x } = value as Record<string, unknown>;
    if (
      typeof v !== "number" ||
      typeof k !== "string" ||
      typeof t !== "string" ||
      typeof x !== "number"
    ) {
      return null;
    }
    return typeof m === "number" ? { v, m, k, t, x } : { v, k, t, x };
  } catch {
    return null;
  }
}

export function pairingProof(token: Uint8Array, phonePublic: Uint8Array): Uint8Array {
  return hmac(sha256, token, concat(text.encode(PROOF_LABEL), phonePublic));
}

export function deviceKey(
  shared: Uint8Array,
  token: Uint8Array,
  phonePublic: Uint8Array,
  hostPublic: Uint8Array,
): Uint8Array {
  return hkdf(
    sha256,
    shared,
    token,
    concat(text.encode(DEVICE_KEY_INFO), phonePublic, hostPublic),
    32,
  );
}

/** Seals `plain` with `nonce` (fresh random bytes unless a test passes its own). */
export function seal(
  key: Uint8Array,
  aad: string,
  plain: string,
  nonce: Uint8Array = randomBytes(NONCE_LEN),
): string {
  const sealed = chacha20poly1305(key, nonce, text.encode(aad)).encrypt(text.encode(plain));
  return encode(concat(nonce, sealed));
}

/** Opens what the desktop sealed; `null` when it does not open with this key and label. */
export function open(key: Uint8Array, aad: string, sealed: string): string | null {
  try {
    const bytes = decode(sealed);
    if (bytes.length < NONCE_LEN + TAG_LEN) return null;
    const plain = chacha20poly1305(key, bytes.subarray(0, NONCE_LEN), text.encode(aad)).decrypt(
      bytes.subarray(NONCE_LEN),
    );
    return new TextDecoder().decode(plain);
  } catch {
    return null;
  }
}

/** What the phone sends to `/api/pair` and the key it keeps when the desktop accepts. */
export interface PairStart {
  readonly key: Uint8Array;
  readonly body: {
    readonly v: number;
    readonly m: number;
    readonly p: string;
    readonly h: string;
    readonly c: string;
  };
}

/**
 * Builds the pairing request for a scanned offer at `now` (unix ms), in the version `spoken`
 * both ends agreed on (`negotiate` in ./protocol).
 */
export function startPairing(
  offer: Offer,
  name: string,
  now: number,
  spoken: number = VERSION,
): PairStart {
  const secret = x25519.utils.randomSecretKey();
  const phonePublic = x25519.getPublicKey(secret);
  const hostPublic = decode(offer.k);
  const token = decode(offer.t);
  const key = deviceKey(x25519.getSharedSecret(secret, hostPublic), token, phonePublic, hostPublic);
  secret.fill(0);
  return {
    key,
    body: {
      v: spoken,
      m: MIN_PEER,
      p: encode(phonePublic),
      h: encode(pairingProof(token, phonePublic)),
      c: seal(key, AAD_PAIR, JSON.stringify({ name, ts: now })),
    },
  };
}
