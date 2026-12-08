// The notification extension of the iOS app (docs/mobile.md, "Push"): APNs hands it every push
// with `mutable-content`, the relay's alert ("New question") already localized. It opens the
// sealed content `gitoodo.c` with the push half's copy of the device key, which the app's plugin
// (src-mobile/ios, `pushKey`) keeps in the shared keychain group, and shows what the local watch
// shows: the item's title, "New question · owner/repo#7", the chime, and the item to open on a
// tap (`gitoodo-open`, read by the app's plugin). Without the key, or when the content does not
// open, the relay's words stay.

import CryptoKit
import Foundation
import Security
import UserNotifications

class NotificationService: UNNotificationServiceExtension {
  private var handler: ((UNNotificationContent) -> Void)?
  private var content: UNMutableNotificationContent?

  override func didReceive(
    _ request: UNNotificationRequest,
    withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
  ) {
    handler = contentHandler
    guard let content = request.content.mutableCopy() as? UNMutableNotificationContent else {
      contentHandler(request.content)
      return
    }
    self.content = content
    content.sound = UNNotificationSound(named: UNNotificationSoundName("gitoodo_chime.caf"))
    if let gitoodo = content.userInfo["gitoodo"] as? [String: Any],
      let sealed = gitoodo["c"] as? String,
      let item = PushContent.open(sealed)
    {
      PushContent.apply(item, kind: gitoodo["k"] as? String, to: content)
    }
    contentHandler(content)
  }

  override func serviceExtensionTimeWillExpire() {
    if let handler = handler, let content = content {
      handler(content)
    }
  }
}

/// The opened content: `{"v":1,"kind","account","repo","number","title","count","waiting","ts"}`.
enum PushContent {
  /// The push half's key copy: `{"device","key"}` (`Paired::push_secret`).
  static func secret() -> (device: String, key: SymmetricKey)? {
    let query: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: "gitoodo-mobile",
      kSecAttrAccount as String: "push-key",
      kSecUseDataProtectionKeychain as String: true,
      kSecReturnData as String: true,
      kSecMatchLimit as String: kSecMatchLimitOne,
    ]
    var found: CFTypeRef?
    guard SecItemCopyMatching(query as CFDictionary, &found) == errSecSuccess,
      let data = found as? Data,
      let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
      let device = json["device"] as? String,
      let text = json["key"] as? String,
      let raw = base64url(text), raw.count == 32
    else { return nil }
    return (device, SymmetricKey(data: raw))
  }

  static func base64url(_ text: String) -> Data? {
    var base = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
    while base.count % 4 != 0 { base += "=" }
    return Data(base64Encoded: base)
  }

  /// `nonce (12) || ciphertext || tag (16)`, ChaCha20-Poly1305 with
  /// `"gitoodo-mobile-v1 push <device id>"` as associated data.
  static func open(_ sealed: String) -> [String: Any]? {
    guard let (device, key) = secret(), let bytes = base64url(sealed), bytes.count >= 28,
      let box = try? ChaChaPoly.SealedBox(combined: bytes),
      let plain = try? ChaChaPoly.open(
        box, using: key, authenticating: Data("gitoodo-mobile-v1 push \(device)".utf8)),
      let json = try? JSONSerialization.jsonObject(with: plain) as? [String: Any]
    else { return nil }
    return json
  }

  static func apply(_ item: [String: Any], kind: String?, to content: UNMutableNotificationContent) {
    let approval = (item["kind"] as? String ?? kind) == "approval"
    // Everything waiting, as the list counts it: the app icon's badge while the app is closed.
    if let waiting = item["waiting"] as? Int {
      content.badge = NSNumber(value: waiting)
    }
    let label = NSLocalizedString(
      approval ? "GITOODO_PUSH_APPROVAL" : "GITOODO_PUSH_QUESTION", comment: "")
    if let account = item["account"] as? String, let repo = item["repo"] as? String,
      let number = item["number"] as? NSNumber, let title = item["title"] as? String
    {
      content.title = title
      content.body = "\(label) · \(repo)#\(number.stringValue)"
      content.threadIdentifier = "\(account) \(repo)"
      var info = content.userInfo
      info["gitoodo-open"] = ["account": account, "repo": repo, "number": number.stringValue]
      info.removeValue(forKey: "gitoodo")
      content.userInfo = info
    } else if let count = item["count"] as? Int, count > 1 {
      content.title = NSLocalizedString("GITOODO_PUSH_TITLE", comment: "")
      content.body = String(format: NSLocalizedString("GITOODO_PUSH_MANY", comment: ""), count)
    }
  }
}
