// CryptoKit's backend against the shared vectors (`crates/mobile-protocol/vectors/crypto.json`),
// which Rust's backend passes too (`crates/mobile-protocol/src/crypto/tests.rs`): the same keys,
// proof, device key and messages in both directions, and the same failures.

import Foundation
import Testing

@testable import GitoodoCrypto

@Suite struct VectorTests {
  let vectors: [String: Any]

  init() throws { vectors = try Fixture.vectors() }

  func list(_ path: String...) -> [[String: Any]] {
    var value: Any? = vectors
    for key in path { value = (value as? [String: Any])?[key] }
    return value as? [[String: Any]] ?? []
  }

  @Test func x25519KeysAndAgreements() throws {
    let x25519 = vectors["x25519"] as? [String: Any]
    #expect(!list("x25519", "keys").isEmpty)
    for key in list("x25519", "keys") {
      let (status, publicKey) = C.publicKey(try field(key, "private"))
      #expect(status == .ok)
      #expect(publicKey == (try field(key, "public")))
    }
    for agreement in list("x25519", "agreements") {
      let (status, shared) = C.agree(try field(agreement, "private"), try field(agreement, "peer"))
      #expect(status == .ok)
      #expect(shared == (try field(agreement, "shared")))
    }
    let anyPrivate = try field(list("x25519", "keys").first, "private")
    for refused in list("x25519", "refused") {
      let (status, _) = C.agree(anyPrivate, try field(refused, "peer"))
      #expect(status == .malformed, "\(refused["name"] ?? "")")
    }
    #expect(x25519 != nil)
  }

  @Test func freshKeysAgree() {
    let phone = C.generate()
    let host = C.generate()
    #expect(phone.0 == .ok && host.0 == .ok)
    #expect(phone.private != host.private)
    #expect(C.publicKey(phone.private).1 == phone.public)
    let one = C.agree(phone.private, host.public)
    let other = C.agree(host.private, phone.public)
    #expect(one.0 == .ok && other.0 == .ok)
    #expect(one.1 == other.1)
  }

  @Test func pairingVector() throws {
    let pairing = vectors["pairing"] as? [String: Any]
    let phonePrivate = try field(pairing, "phone_private")
    let phonePublic = try field(pairing, "phone_public")
    let hostPublic = try field(pairing, "host_public")
    let token = try field(pairing, "code")
    let shared = C.agree(phonePrivate, hostPublic)
    #expect(shared.0 == .ok)
    #expect(shared.1 == (try field(pairing, "shared")))
    #expect(C.agree(try field(pairing, "host_private"), phonePublic).1 == shared.1)
    #expect(Protocol.proof(token: token, phonePublic: phonePublic) == (try field(pairing, "proof")))
    let key = Protocol.deviceKey(
      shared: shared.1, token: token, phonePublic: phonePublic, hostPublic: hostPublic)
    #expect(key == (try field(pairing, "derived")))
  }

  @Test func deviceKeyVector() throws {
    let vector = vectors["device_key"] as? [String: Any]
    let token = try field(vector, "code")
    let phonePublic = try field(vector, "phone_public")
    #expect(Protocol.proof(token: token, phonePublic: phonePublic) == (try field(vector, "proof")))
    let key = Protocol.deviceKey(
      shared: try field(vector, "shared"), token: token, phonePublic: phonePublic,
      hostPublic: try field(vector, "host_public"))
    #expect(key == (try field(vector, "derived")))
  }

  @Test func hashVectors() throws {
    for vector in list("hkdf") {
      let okm = try field(vector, "okm")
      let (status, out) = C.hkdf(
        try field(vector, "ikm"), salt: try field(vector, "salt"), info: try field(vector, "info"),
        count: okm.count)
      #expect(status == .ok)
      #expect(out == okm)
    }
    #expect(C.hkdf(Data("ikm".utf8), salt: Data(), info: Data(), count: 255 * 32 + 1).0 == .malformed)
    for vector in list("sha256") {
      #expect(C.sha256(try field(vector, "data")).1 == (try field(vector, "digest")))
    }
    for vector in list("hmac") {
      let (status, mac) = C.hmac(try field(vector, "material"), try field(vector, "message"))
      #expect(status == .ok)
      #expect(mac == (try field(vector, "mac")))
    }
  }

  @Test func messagesInBothDirections() throws {
    let messages = vectors["messages"] as? [String: Any]
    let key = try field(messages, "derived")
    #expect(!list("messages", "sealed").isEmpty)
    for vector in list("messages", "sealed") {
      let aad = String(decoding: try text(vector, "aad"), as: UTF8.self)
      let plain = try text(vector, "plain")
      let sealed = try Protocol.seal(
        key: key, aad: aad, plain: plain, nonce: try field(vector, "nonce"))
      #expect(sealed == vector["sealed"] as? String, "\(vector["name"] ?? "")")
      let opened = Protocol.open(key: key, aad: Data(aad.utf8), sealed: sealed)
      #expect(opened.0 == .ok)
      #expect(opened.1 == plain)
    }
  }

  @Test func tamperedMessages() throws {
    let messages = vectors["messages"] as? [String: Any]
    let deviceKey = try field(messages, "derived")
    #expect(!list("messages", "tampered").isEmpty)
    for vector in list("messages", "tampered") {
      let key = vector["derived"] == nil ? deviceKey : try field(vector, "derived")
      let expected: GitoodoCryptoStatus =
        vector["error"] as? String == "rejected" ? .rejected : .malformed
      let opened = Protocol.open(
        key: key, aad: try text(vector, "aad"), sealed: vector["sealed"] as? String ?? "")
      #expect(opened.0 == expected, "\(vector["name"] ?? "")")
    }
  }

  @Test func randomBytesDiffer() {
    let one = C.random(32)
    let other = C.random(32)
    #expect(one.0 == .ok && other.0 == .ok)
    #expect(one.1 != other.1)
    #expect(C.random(0).0 == .ok)
  }
}
