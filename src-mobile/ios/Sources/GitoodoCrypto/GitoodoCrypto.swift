// The phone access protocol's cryptography on iOS (docs/mobile.md, "Protocol"; #2211): CryptoKit
// and the system random generator behind the C functions `crates/mobile-cryptokit/src/lib.rs` installs
// as the protocol's backend (`gitoodo_mobile_protocol::crypto::Backend`). Rust keeps the wire
// format, the labels and the lengths; these functions only compute, and give the same bytes and
// the same failures as Rust's backend (`crates/mobile-protocol/vectors/crypto.json`, checked by
// `Tests/GitoodoCryptoTests`).
//
// Every function answers a `GitoodoCryptoStatus` and writes its result into the buffer it is
// handed, whose length Rust sets: 32 bytes for keys, secrets and digests, the plain text plus
// 16 for a sealed message, the sealed message minus 16 for an opened one. Nothing is logged or
// kept; keys pass as raw buffers straight into CryptoKit, which wipes its own copies.

import CryptoKit
import Foundation
import Security

/// The answers of the C functions; `crates/mobile-cryptokit/src/lib.rs` maps them to `CryptoError`.
public enum GitoodoCryptoStatus: Int32 {
  case ok = 0
  /// The system random generator failed (`CryptoError::Random`).
  case random = 1
  /// A key or message of the wrong form (`CryptoError::Malformed`).
  case malformed = 2
  /// A message whose tag does not fit (`CryptoError::Rejected`).
  case rejected = 3
}

let keyLength = 32
let nonceLength = 12
let tagLength = 16
/// HKDF-SHA256 gives at most 255 blocks of 32 bytes (RFC 5869).
let hkdfMaxLength = 255 * 32

/// Where an empty input points: CryptoKit traps on an empty buffer without an address.
let emptyInput = UnsafeMutableRawPointer.allocate(byteCount: 1, alignment: 1)

/// The bytes Rust hands over; an empty slice may come as a dangling or null pointer and is read
/// as `emptyInput`.
func bytes(_ pointer: UnsafePointer<UInt8>?, _ count: UInt) -> UnsafeRawBufferPointer {
  guard let pointer = pointer, count > 0 else {
    return UnsafeRawBufferPointer(start: emptyInput, count: 0)
  }
  return UnsafeRawBufferPointer(start: pointer, count: Int(count))
}

func write<D: DataProtocol>(_ data: D, to out: UnsafeMutablePointer<UInt8>, count: Int) -> Bool {
  guard data.count == count else { return false }
  _ = UnsafeMutableBufferPointer(start: out, count: count).initialize(from: data)
  return true
}

func status(_ value: GitoodoCryptoStatus) -> Int32 { value.rawValue }

/// Fills `out` (`count` bytes) from the system random generator.
@_cdecl("gitoodo_crypto_random")
public func gitoodoCryptoRandom(_ out: UnsafeMutablePointer<UInt8>?, _ count: UInt) -> Int32 {
  guard count > 0 else { return status(.ok) }
  guard let out = out else { return status(.malformed) }
  let result = SecRandomCopyBytes(kSecRandomDefault, Int(count), out)
  return status(result == errSecSuccess ? .ok : .random)
}

/// A fresh X25519 key: its raw private key and its public key, 32 bytes each.
@_cdecl("gitoodo_crypto_x25519_generate")
public func gitoodoCryptoX25519Generate(
  _ privateOut: UnsafeMutablePointer<UInt8>, _ publicOut: UnsafeMutablePointer<UInt8>
) -> Int32 {
  let key = Curve25519.KeyAgreement.PrivateKey()
  guard write(key.rawRepresentation, to: privateOut, count: keyLength),
    write(key.publicKey.rawRepresentation, to: publicOut, count: keyLength)
  else { return status(.random) }
  return status(.ok)
}

/// The public key of the raw private key `privateKey` (32 bytes).
@_cdecl("gitoodo_crypto_x25519_public")
public func gitoodoCryptoX25519Public(
  _ privateKey: UnsafePointer<UInt8>, _ publicOut: UnsafeMutablePointer<UInt8>
) -> Int32 {
  guard
    let key = try? Curve25519.KeyAgreement.PrivateKey(
      rawRepresentation: bytes(privateKey, UInt(keyLength))),
    write(key.publicKey.rawRepresentation, to: publicOut, count: keyLength)
  else { return status(.malformed) }
  return status(.ok)
}

/// The shared secret of the raw private key `privateKey` and `peer`'s public key. A peer key
/// that is not 32 bytes, or whose agreement is all zeros (a point of low order), is malformed,
/// as in Rust's backend.
@_cdecl("gitoodo_crypto_x25519_agree")
public func gitoodoCryptoX25519Agree(
  _ privateKey: UnsafePointer<UInt8>, _ peer: UnsafePointer<UInt8>?, _ peerCount: UInt,
  _ sharedOut: UnsafeMutablePointer<UInt8>
) -> Int32 {
  guard peerCount == UInt(keyLength),
    let key = try? Curve25519.KeyAgreement.PrivateKey(
      rawRepresentation: bytes(privateKey, UInt(keyLength))),
    let peerKey = try? Curve25519.KeyAgreement.PublicKey(rawRepresentation: bytes(peer, peerCount)),
    let shared = try? key.sharedSecretFromKeyAgreement(with: peerKey)
  else { return status(.malformed) }
  let written = shared.withUnsafeBytes { raw -> Bool in
    guard raw.count == keyLength, raw.contains(where: { $0 != 0 }) else { return false }
    return write(raw, to: sharedOut, count: keyLength)
  }
  return status(written ? .ok : .malformed)
}

/// SHA-256 of `data` into `out` (32 bytes).
@_cdecl("gitoodo_crypto_sha256")
public func gitoodoCryptoSha256(
  _ data: UnsafePointer<UInt8>?, _ count: UInt, _ out: UnsafeMutablePointer<UInt8>
) -> Int32 {
  let digest = SHA256.hash(data: bytes(data, count))
  return status(write(Data(digest), to: out, count: keyLength) ? .ok : .malformed)
}

/// `HMAC-SHA256(key, message)` into `out` (32 bytes).
@_cdecl("gitoodo_crypto_hmac_sha256")
public func gitoodoCryptoHmacSha256(
  _ key: UnsafePointer<UInt8>?, _ keyCount: UInt, _ message: UnsafePointer<UInt8>?,
  _ messageCount: UInt, _ out: UnsafeMutablePointer<UInt8>
) -> Int32 {
  let mac = HMAC<SHA256>.authenticationCode(
    for: bytes(message, messageCount), using: SymmetricKey(data: bytes(key, keyCount)))
  return status(write(Data(mac), to: out, count: keyLength) ? .ok : .malformed)
}

/// `HKDF-SHA256(ikm, salt, info)` (RFC 5869), `outCount` bytes into `out`; more than 255 blocks
/// are malformed, as in Rust's backend.
@_cdecl("gitoodo_crypto_hkdf_sha256")
public func gitoodoCryptoHkdfSha256(
  _ ikm: UnsafePointer<UInt8>?, _ ikmCount: UInt, _ salt: UnsafePointer<UInt8>?,
  _ saltCount: UInt, _ info: UnsafePointer<UInt8>?, _ infoCount: UInt,
  _ out: UnsafeMutablePointer<UInt8>?, _ outCount: UInt
) -> Int32 {
  guard outCount <= UInt(hkdfMaxLength) else { return status(.malformed) }
  guard outCount > 0 else { return status(.ok) }
  guard let out = out else { return status(.malformed) }
  let key = HKDF<SHA256>.deriveKey(
    inputKeyMaterial: SymmetricKey(data: bytes(ikm, ikmCount)),
    salt: bytes(salt, saltCount),
    info: bytes(info, infoCount),
    outputByteCount: Int(outCount))
  let written = key.withUnsafeBytes { write($0, to: out, count: Int(outCount)) }
  return status(written ? .ok : .malformed)
}

/// ChaCha20-Poly1305 (RFC 8439) of `plain` under `key` (32 bytes) and `nonce` (12 bytes):
/// `ciphertext || tag` into `out` (`plainCount + 16` bytes).
@_cdecl("gitoodo_crypto_chacha20poly1305_seal")
public func gitoodoCryptoSeal(
  _ key: UnsafePointer<UInt8>, _ nonce: UnsafePointer<UInt8>, _ aad: UnsafePointer<UInt8>?,
  _ aadCount: UInt, _ plain: UnsafePointer<UInt8>?, _ plainCount: UInt,
  _ out: UnsafeMutablePointer<UInt8>
) -> Int32 {
  guard
    let nonce = try? ChaChaPoly.Nonce(data: bytes(nonce, UInt(nonceLength))),
    let box = try? ChaChaPoly.seal(
      bytes(plain, plainCount), using: SymmetricKey(data: bytes(key, UInt(keyLength))),
      nonce: nonce, authenticating: bytes(aad, aadCount))
  else { return status(.malformed) }
  let count = Int(plainCount)
  guard write(box.ciphertext, to: out, count: count),
    write(box.tag, to: out + count, count: tagLength)
  else { return status(.malformed) }
  return status(.ok)
}

/// Opens `ciphertext || tag` (`sealedCount`, at least 16 bytes) under `key` and `nonce` into
/// `out` (`sealedCount - 16` bytes); a tag that does not fit is rejected.
@_cdecl("gitoodo_crypto_chacha20poly1305_open")
public func gitoodoCryptoOpen(
  _ key: UnsafePointer<UInt8>, _ nonce: UnsafePointer<UInt8>, _ aad: UnsafePointer<UInt8>?,
  _ aadCount: UInt, _ sealed: UnsafePointer<UInt8>?, _ sealedCount: UInt,
  _ out: UnsafeMutablePointer<UInt8>?
) -> Int32 {
  guard sealedCount >= UInt(tagLength) else { return status(.malformed) }
  let all = bytes(sealed, sealedCount)
  let split = Int(sealedCount) - tagLength
  guard
    let nonce = try? ChaChaPoly.Nonce(data: bytes(nonce, UInt(nonceLength))),
    let box = try? ChaChaPoly.SealedBox(
      nonce: nonce, ciphertext: all[0..<split], tag: all[split...])
  else { return status(.malformed) }
  guard
    var plain = try? ChaChaPoly.open(
      box, using: SymmetricKey(data: bytes(key, UInt(keyLength))),
      authenticating: bytes(aad, aadCount))
  else { return status(.rejected) }
  defer { plain.resetBytes(in: 0..<plain.count) }
  if split == 0 { return status(.ok) }
  guard let out = out, write(plain, to: out, count: split) else { return status(.malformed) }
  return status(.ok)
}
