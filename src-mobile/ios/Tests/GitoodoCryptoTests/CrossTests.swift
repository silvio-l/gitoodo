// CryptoKit's phone against Rust's desktop (#2211): pairs with, calls and receives pushes from
// `crates/mobile-protocol/examples/crypto_peer.rs` on the same computer, and refuses what that
// peer tampered with. Runs when `GITOODO_CRYPTO_PEER` names the peer (in the simulator through
// `TEST_RUNNER_GITOODO_CRYPTO_PEER`); scripts/ios-crypto-test.sh starts both.

import Foundation
import Testing

@testable import GitoodoCrypto

let peerAddress = ProcessInfo.processInfo.environment["GITOODO_CRYPTO_PEER"]

@Suite(.enabled(if: peerAddress != nil, "GITOODO_CRYPTO_PEER names no Rust peer"), .serialized)
struct CrossTests {
  struct Reply {
    let status: Int
    let body: [String: Any]
  }

  func request(_ path: String, _ body: [String: Any]? = nil) async throws -> Reply {
    guard let base = peerAddress, let url = URL(string: base + path) else {
      throw Failure("no peer")
    }
    var request = URLRequest(url: url)
    if let body = body {
      request.httpMethod = "POST"
      request.httpBody = try JSONSerialization.data(withJSONObject: body)
      request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    }
    let (data, response) = try await URLSession.shared.data(for: request)
    let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
    return Reply(status: (response as? HTTPURLResponse)?.statusCode ?? 0, body: object)
  }

  func json(_ data: Data) throws -> [String: Any] {
    guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
      throw Failure("no object")
    }
    return object
  }

  struct Pairing {
    let device: String
    let key: Data
  }

  /// The phone's half of `POST /api/pair` (`phone::start_pairing`, `finish_pairing`).
  func pair(name: String) async throws -> Pairing {
    let offer = try await request("/offer")
    #expect(offer.status == 200)
    let hostPublic = try field(offer.body, "k")
    let token = try field(offer.body, "t")
    let phone = C.generate()
    #expect(phone.0 == .ok)
    let shared = C.agree(phone.private, hostPublic)
    #expect(shared.0 == .ok)
    let key = Protocol.deviceKey(
      shared: shared.1, token: token, phonePublic: phone.public, hostPublic: hostPublic)
    let hello = try JSONSerialization.data(withJSONObject: ["name": name, "ts": 1_800_000_000_000])
    let reply = try await request(
      "/pair",
      [
        "p": encode(phone.public),
        "h": encode(Protocol.proof(token: token, phonePublic: phone.public)),
        "c": try Protocol.seal(key: key, aad: "gitoodo-mobile-v1 pair", plain: hello),
      ])
    #expect(reply.status == 200)
    let opened = Protocol.open(
      key: key, aad: Data("gitoodo-mobile-v1 paired".utf8),
      sealed: reply.body["c"] as? String ?? "")
    #expect(opened.0 == .ok)
    let welcome = try json(opened.1)
    #expect(welcome["host"] as? String == "crypto-peer")
    #expect((welcome["hello"] as? [String: Any])?["name"] as? String == name)
    guard let device = welcome["device"] as? String else { throw Failure("no device") }
    return Pairing(device: device, key: key)
  }

  func call(_ pairing: Pairing, path: String = "/call", id: String, op: String) async throws
    -> Reply
  {
    let call = try JSONSerialization.data(withJSONObject: [
      "id": id, "ts": 1_800_000_000_000, "op": op, "args": ["since": "v1"],
    ])
    return try await request(
      path,
      [
        "d": pairing.device,
        "c": try Protocol.seal(
          key: pairing.key, aad: "gitoodo-mobile-v1 call \(pairing.device)", plain: call),
      ])
  }

  @Test func pairsCallsAndOpensPushes() async throws {
    let pairing = try await pair(name: "iPhone · Simulator")
    let reply = try await call(pairing, id: "c1", op: "sync")
    #expect(reply.status == 200)
    let opened = Protocol.open(
      key: pairing.key, aad: Data("gitoodo-mobile-v1 reply \(pairing.device)".utf8),
      sealed: reply.body["c"] as? String ?? "")
    #expect(opened.0 == .ok)
    let data = try json(opened.1)
    #expect(data["re"] as? String == "c1")
    #expect(((data["data"] as? [String: Any])?["args"] as? [String: Any])?["since"] as? String == "v1")

    let push = try await request("/push", ["d": pairing.device, "n": 7])
    #expect(push.status == 200)
    let content = Protocol.open(
      key: pairing.key, aad: Data("gitoodo-mobile-v1 push \(pairing.device)".utf8),
      sealed: push.body["c"] as? String ?? "")
    #expect(content.0 == .ok)
    #expect(try json(content.1)["n"] as? Int == 7)
    // Not as a reply: the associated data names what a message is.
    #expect(
      Protocol.open(
        key: pairing.key, aad: Data("gitoodo-mobile-v1 reply \(pairing.device)".utf8),
        sealed: push.body["c"] as? String ?? ""
      ).0 == .rejected)
  }

  @Test func refusesWhatThePeerTamperedWith() async throws {
    let pairing = try await pair(name: "tamper")
    let replyAad = Data("gitoodo-mobile-v1 reply \(pairing.device)".utf8)
    let tampered = try await call(pairing, path: "/call/tampered", id: "c2", op: "sync")
    #expect(tampered.status == 200)
    #expect(
      Protocol.open(key: pairing.key, aad: replyAad, sealed: tampered.body["c"] as? String ?? "").0
        == .rejected)
    let wrongAad = try await call(pairing, path: "/call/wrong-aad", id: "c3", op: "sync")
    #expect(wrongAad.status == 200)
    #expect(
      Protocol.open(key: pairing.key, aad: replyAad, sealed: wrongAad.body["c"] as? String ?? "").0
        == .rejected)
  }

  @Test func thePeerRefusesWhatThePhoneGotWrong() async throws {
    let pairing = try await pair(name: "refused")
    let call = try JSONSerialization.data(withJSONObject: ["id": "c4", "ts": 1, "op": "sync"])
    // Sealed for another device's call, with a flipped tag, and under another key.
    let foreignAad = try Protocol.seal(
      key: pairing.key, aad: "gitoodo-mobile-v1 call other", plain: call)
    var flipped = decode(
      try Protocol.seal(key: pairing.key, aad: "gitoodo-mobile-v1 call \(pairing.device)", plain: call))!
    flipped[flipped.count - 1] ^= 1
    let foreignKey = try Protocol.seal(
      key: C.random(32).1, aad: "gitoodo-mobile-v1 call \(pairing.device)", plain: call)
    for sealed in [foreignAad, encode(flipped), foreignKey] {
      let reply = try await request("/call", ["d": pairing.device, "c": sealed])
      #expect(reply.status == 401)
      #expect(reply.body["error"] as? String == "unpaired")
    }

    // A proof without the pairing's token leaves the offer open; the right one pairs.
    let offer = try await request("/offer")
    let hostPublic = try field(offer.body, "k")
    let phone = C.generate()
    let wrongProof = try await request(
      "/pair",
      [
        "p": encode(phone.public),
        "h": encode(Protocol.proof(token: Data(count: 16), phonePublic: phone.public)),
        "c": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
      ])
    #expect(wrongProof.status == 403)
    #expect(wrongProof.body["error"] as? String == "pairing")
    // An offer key of low order agrees on nothing: the phone refuses it as Rust does.
    #expect(C.agree(phone.private, Data(count: 32)).0 == .malformed)
    #expect(C.agree(phone.private, hostPublic.prefix(31)).0 == .malformed)
  }
}
