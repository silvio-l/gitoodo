// The iOS half of the app's notifications and pushes (src-mobile/src/notify.rs, push.rs;
// docs/mobile.md, "Push"):
//
// - `pushToken` registers for remote notifications and answers the APNs token (hex), or none
//   when the system gives none within half a minute.
// - `pushKey` keeps the push half's copy of the device key (`{"device","key"}`) in the keychain,
//   readable after the first unlock, so the notification extension (src-mobile/gen/apple/
//   gitoodo-push) opens pushes on a locked phone; `null` deletes it.
// - `takeOpen` answers the item a tapped notification asked to open, once.
// - `arrived` plays the chime as a system sound (silent with the ring switch on silent, at the
//   ringer's volume) and a light impact for a new question while the app is in the front (#2113).
//
// It is the notification center's delegate: the notification plugin's own delegate ignores taps
// on pushes and reads local notifications from a table that a restart empties. A notification
// that arrives while the app is in the front stays quiet; the list shows it and chimes.
// Leaving the front asks iOS for background time, so the watch's check right then still runs.

import AudioToolbox
import Foundation
import Security
import Tauri
import UIKit
import UserNotifications
import WebKit

/// The keychain entry the notification extension reads (same service as the pairing).
let pushKeyService = "gitoodo-mobile"
let pushKeyAccount = "push-key"

struct PushKeyArgs: Decodable {
  let secret: String?
}

class GitoodoPlugin: Plugin, UNUserNotificationCenterDelegate {
  static weak var shared: GitoodoPlugin?

  private var token: String?
  private var waiting: [Invoke] = []
  private var opened: [String: Any]?
  private var background: UIBackgroundTaskIdentifier = .invalid
  private var chime: SystemSoundID = 0

  override init() {
    super.init()
    GitoodoPlugin.shared = self
    UNUserNotificationCenter.current().delegate = self
    DispatchQueue.main.async {
      self.answerRegistration()
      let center = NotificationCenter.default
      center.addObserver(
        self, selector: #selector(self.leftFront),
        name: UIApplication.didEnterBackgroundNotification, object: nil)
      center.addObserver(
        self, selector: #selector(self.backInFront),
        name: UIApplication.willEnterForegroundNotification, object: nil)
    }
  }

  // MARK: Push token

  /// The app delegate (tao's) has no remote-notification methods: they are added here.
  private func answerRegistration() {
    guard let delegate = UIApplication.shared.delegate else { return }
    let type: AnyClass = object_getClass(delegate) ?? Swift.type(of: delegate)
    let registered: @convention(block) (AnyObject, UIApplication, Data) -> Void = { _, _, data in
      GitoodoPlugin.shared?.received(token: data.map { String(format: "%02x", $0) }.joined())
    }
    let failed: @convention(block) (AnyObject, UIApplication, NSError) -> Void = { _, _, _ in
      GitoodoPlugin.shared?.received(token: nil)
    }
    class_addMethod(
      type,
      #selector(UIApplicationDelegate.application(_:didRegisterForRemoteNotificationsWithDeviceToken:)),
      imp_implementationWithBlock(registered), "v@:@@")
    class_addMethod(
      type,
      #selector(UIApplicationDelegate.application(_:didFailToRegisterForRemoteNotificationsWithError:)),
      imp_implementationWithBlock(failed), "v@:@@")
  }

  private func received(token: String?) {
    DispatchQueue.main.async {
      if let token = token { self.token = token }
      let answer: JsonObject = ["token": self.token]
      for invoke in self.waiting { invoke.resolve(answer) }
      self.waiting.removeAll()
    }
  }

  @objc public func pushToken(_ invoke: Invoke) {
    DispatchQueue.main.async {
      if let token = self.token {
        let answer: JsonObject = ["token": token]
        invoke.resolve(answer)
        return
      }
      self.waiting.append(invoke)
      UIApplication.shared.registerForRemoteNotifications()
      DispatchQueue.main.asyncAfter(deadline: .now() + 30) {
        if self.waiting.contains(where: { $0 === invoke }) {
          self.waiting.removeAll { $0 === invoke }
          let answer: JsonObject = ["token": nil]
          invoke.resolve(answer)
        }
      }
    }
  }

  // MARK: Key copy

  @objc public func pushKey(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(PushKeyArgs.self)
    let query: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: pushKeyService,
      kSecAttrAccount as String: pushKeyAccount,
      kSecUseDataProtectionKeychain as String: true,
    ]
    SecItemDelete(query as CFDictionary)
    if let secret = args.secret, let data = secret.data(using: .utf8) {
      var add = query
      add[kSecValueData as String] = data
      add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
      let status = SecItemAdd(add as CFDictionary, nil)
      if status != errSecSuccess {
        invoke.reject("keychain \(status)")
        return
      }
    }
    invoke.resolve()
  }

  // MARK: New question in the front

  @objc public func arrived(_ invoke: Invoke) {
    DispatchQueue.main.async {
      if self.chime == 0,
        let url = Bundle.main.url(forResource: "gitoodo_chime", withExtension: "caf")
      {
        AudioServicesCreateSystemSoundID(url as CFURL, &self.chime)
      }
      if self.chime != 0 { AudioServicesPlaySystemSound(self.chime) }
      UIImpactFeedbackGenerator(style: .light).impactOccurred()
      invoke.resolve()
    }
  }

  // MARK: Taps

  @objc public func takeOpen(_ invoke: Invoke) {
    DispatchQueue.main.async {
      let target = self.opened
      self.opened = nil
      let answer: JsonObject = ["target": target]
      invoke.resolve(answer)
    }
  }

  /// The item of a notification: a local one carries it in the plugin's `__EXTRA__`, a push in
  /// `gitoodo-open`, which the notification extension writes once it opened the content.
  static func target(of info: [AnyHashable: Any]) -> [String: Any]? {
    guard
      let item = (info["__EXTRA__"] as? [String: Any]) ?? (info["gitoodo-open"] as? [String: Any]),
      let account = item["account"] as? String,
      let repo = item["repo"] as? String
    else { return nil }
    let number: String
    if let text = item["number"] as? String {
      number = text
    } else if let value = item["number"] as? NSNumber {
      number = value.stringValue
    } else {
      return nil
    }
    return ["account": account, "repo": repo, "number": number]
  }

  func userNotificationCenter(
    _ center: UNUserNotificationCenter,
    willPresent notification: UNNotification,
    withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
  ) {
    completionHandler([])
  }

  func userNotificationCenter(
    _ center: UNUserNotificationCenter,
    didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping () -> Void
  ) {
    if response.actionIdentifier == UNNotificationDefaultActionIdentifier,
      let target = GitoodoPlugin.target(of: response.notification.request.content.userInfo)
    {
      DispatchQueue.main.async { self.opened = target }
    }
    completionHandler()
  }

  // MARK: Background time

  @objc private func leftFront() {
    guard background == .invalid else { return }
    background = UIApplication.shared.beginBackgroundTask(withName: "gitoodo-watch") {
      self.backInFront()
    }
  }

  @objc private func backInFront() {
    guard background != .invalid else { return }
    UIApplication.shared.endBackgroundTask(background)
    background = .invalid
  }
}

@_cdecl("init_plugin_gitoodo")
public func initPlugin() -> Plugin {
  return GitoodoPlugin()
}
