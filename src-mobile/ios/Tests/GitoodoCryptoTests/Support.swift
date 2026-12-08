// What the tests share: the vectors file, base64url, and the C functions as Rust calls them.

import Foundation

@testable import GitoodoCrypto

enum Fixture {
  /// `crates/mobile-protocol/vectors/crypto.json`: next to this file in the repository, or where
  /// `GITOODO_CRYPTO_VECTORS` says (the simulator reads the computer's files).
  static func vectors() throws -> [String: Any] {
    let environment = ProcessInfo.processInfo.environment
    let path =
      environment["GITOODO_CRYPTO_VECTORS"]
      ?? URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .appendingPathComponent("../../../../crates/mobile-protocol/vectors/crypto.json")
      .standardizedFileURL.path
    let data = try Data(contentsOf: URL(fileURLWithPath: path))
    guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
      throw Failure("vectors are no object")
    }
    return object
  }
}

struct Failure: Error, CustomStringConvertible {
  let description: String
  init(_ description: String) { self.description = description }
}

func decode(_ text: String) -> Data? {
  guard !text.contains("=") else { return nil }
  var base = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
  while base.count % 4 != 0 { base += "=" }
  return Data(base64Encoded: base)
}

func encode(_ data: Data) -> String {
  data.base64EncodedString().replacingOccurrences(of: "+", with: "-")
    .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
}

func field(_ object: Any?, _ key: String) throws -> Data {
  guard let text = (object as? [String: Any])?[key] as? String, let data = decode(text) else {
    throw Failure("no base64url \(key)")
  }
  return data
}

func text(_ object: Any?, _ key: String) throws -> Data {
  guard let text = (object as? [String: Any])?[key] as? String else {
    throw Failure("no text \(key)")
  }
  return Data(text.utf8)
}

/// The C functions with Swift buffers, exactly as `crates/mobile-cryptokit/src/lib.rs` calls them.
enum C {
  typealias Status = GitoodoCryptoStatus

  static func status(_ raw: Int32) -> Status { Status(rawValue: raw) ?? .malformed }

  static func random(_ count: Int) -> (Status, Data) {
    var out = Data(count: count)
    let raw = out.withUnsafeMutableBytes {
      gitoodoCryptoRandom($0.bindMemory(to: UInt8.self).baseAddress, UInt(count))
    }
    return (status(raw), out)
  }

  static func generate() -> (Status, private: Data, public: Data) {
    var privateKey = Data(count: 32)
    var publicKey = Data(count: 32)
    let raw = privateKey.withUnsafeMutableBytes { p in
      publicKey.withUnsafeMutableBytes { q in
        gitoodoCryptoX25519Generate(
          p.bindMemory(to: UInt8.self).baseAddress!, q.bindMemory(to: UInt8.self).baseAddress!)
      }
    }
    return (status(raw), privateKey, publicKey)
  }

  static func publicKey(_ privateKey: Data) -> (Status, Data) {
    var out = Data(count: 32)
    let raw = privateKey.withUnsafeBytes { p in
      out.withUnsafeMutableBytes { o in
        gitoodoCryptoX25519Public(
          p.bindMemory(to: UInt8.self).baseAddress!, o.bindMemory(to: UInt8.self).baseAddress!)
      }
    }
    return (status(raw), out)
  }

  static func agree(_ privateKey: Data, _ peer: Data) -> (Status, Data) {
    var out = Data(count: 32)
    let raw = privateKey.withUnsafeBytes { p in
      peer.withUnsafeBytes { q in
        out.withUnsafeMutableBytes { o in
          gitoodoCryptoX25519Agree(
            p.bindMemory(to: UInt8.self).baseAddress!, q.bindMemory(to: UInt8.self).baseAddress,
            UInt(peer.count), o.bindMemory(to: UInt8.self).baseAddress!)
        }
      }
    }
    return (status(raw), out)
  }

  static func sha256(_ data: Data) -> (Status, Data) {
    var out = Data(count: 32)
    let raw = data.withUnsafeBytes { d in
      out.withUnsafeMutableBytes { o in
        gitoodoCryptoSha256(
          d.bindMemory(to: UInt8.self).baseAddress, UInt(data.count),
          o.bindMemory(to: UInt8.self).baseAddress!)
      }
    }
    return (status(raw), out)
  }

  static func hmac(_ key: Data, _ message: Data) -> (Status, Data) {
    var out = Data(count: 32)
    let raw = key.withUnsafeBytes { k in
      message.withUnsafeBytes { m in
        out.withUnsafeMutableBytes { o in
          gitoodoCryptoHmacSha256(
            k.bindMemory(to: UInt8.self).baseAddress, UInt(key.count),
            m.bindMemory(to: UInt8.self).baseAddress, UInt(message.count),
            o.bindMemory(to: UInt8.self).baseAddress!)
        }
      }
    }
    return (status(raw), out)
  }

  static func hkdf(_ ikm: Data, salt: Data, info: Data, count: Int) -> (Status, Data) {
    var out = Data(count: count)
    let raw = ikm.withUnsafeBytes { i in
      salt.withUnsafeBytes { s in
        info.withUnsafeBytes { f in
          out.withUnsafeMutableBytes { o in
            gitoodoCryptoHkdfSha256(
              i.bindMemory(to: UInt8.self).baseAddress, UInt(ikm.count),
              s.bindMemory(to: UInt8.self).baseAddress, UInt(salt.count),
              f.bindMemory(to: UInt8.self).baseAddress, UInt(info.count),
              o.bindMemory(to: UInt8.self).baseAddress, UInt(count))
          }
        }
      }
    }
    return (status(raw), out)
  }

  /// `ciphertext || tag`.
  static func seal(key: Data, nonce: Data, aad: Data, plain: Data) -> (Status, Data) {
    var out = Data(count: plain.count + 16)
    let raw = key.withUnsafeBytes { k in
      nonce.withUnsafeBytes { n in
        aad.withUnsafeBytes { a in
          plain.withUnsafeBytes { p in
            out.withUnsafeMutableBytes { o in
              gitoodoCryptoSeal(
                k.bindMemory(to: UInt8.self).baseAddress!,
                n.bindMemory(to: UInt8.self).baseAddress!,
                a.bindMemory(to: UInt8.self).baseAddress, UInt(aad.count),
                p.bindMemory(to: UInt8.self).baseAddress, UInt(plain.count),
                o.bindMemory(to: UInt8.self).baseAddress!)
            }
          }
        }
      }
    }
    return (status(raw), out)
  }

  static func open(key: Data, nonce: Data, aad: Data, sealed: Data) -> (Status, Data) {
    guard sealed.count >= 16 else { return (.malformed, Data()) }
    var out = Data(count: sealed.count - 16)
    let raw = key.withUnsafeBytes { k in
      nonce.withUnsafeBytes { n in
        aad.withUnsafeBytes { a in
          sealed.withUnsafeBytes { s in
            out.withUnsafeMutableBytes { o in
              gitoodoCryptoOpen(
                k.bindMemory(to: UInt8.self).baseAddress!,
                n.bindMemory(to: UInt8.self).baseAddress!,
                a.bindMemory(to: UInt8.self).baseAddress, UInt(aad.count),
                s.bindMemory(to: UInt8.self).baseAddress, UInt(sealed.count),
                o.bindMemory(to: UInt8.self).baseAddress)
            }
          }
        }
      }
    }
    return (status(raw), out)
  }
}

/// The protocol's steps on top of the C functions, as `crates/mobile-protocol/src/crypto.rs`
/// takes them: `base64url(nonce || ciphertext || tag)`, a 32-byte device key from HKDF.
enum Protocol {
  static let deviceKeyInfo = Data("gitoodo-mobile-v1 device key".utf8)
  static let proofLabel = Data("gitoodo-mobile-v1 pair proof".utf8)

  static func proof(token: Data, phonePublic: Data) -> Data {
    C.hmac(token, proofLabel + phonePublic).1
  }

  static func deviceKey(shared: Data, token: Data, phonePublic: Data, hostPublic: Data) -> Data {
    C.hkdf(shared, salt: token, info: deviceKeyInfo + phonePublic + hostPublic, count: 32).1
  }

  static func seal(key: Data, aad: String, plain: Data, nonce: Data? = nil) throws -> String {
    let nonce = nonce ?? C.random(12).1
    let (status, sealed) = C.seal(key: key, nonce: nonce, aad: Data(aad.utf8), plain: plain)
    guard status == .ok else { throw Failure("seal: \(status)") }
    return encode(nonce + sealed)
  }

  /// `.malformed` for text that is no message, as `crypto::open`.
  static func open(key: Data, aad: Data, sealed: String) -> (GitoodoCryptoStatus, Data) {
    guard let bytes = decode(sealed), bytes.count >= 28 else { return (.malformed, Data()) }
    return C.open(
      key: key, nonce: bytes.prefix(12), aad: aad, sealed: Data(bytes.dropFirst(12)))
  }
}
