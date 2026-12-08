// swift-tools-version:5.5
// The app's own iOS plugin (src-mobile/src/notify.rs, `init_plugin_gitoodo`): push registration,
// the push half's key copy, notification taps and background time; and the protocol's
// cryptography on iOS (`GitoodoCrypto`, CryptoKit, crates/mobile-cryptokit/src/lib.rs, #2211).
// src-mobile/build.rs links both. `Tests/GitoodoCryptoTests` checks the cryptography against the
// shared vectors and a Rust peer (scripts/ios-crypto-test.sh, docs/mobile.md, "Checking changes").

import PackageDescription

let package = Package(
  name: "gitoodo-mobile-ios",
  platforms: [
    .iOS(.v15)
  ],
  products: [
    .library(
      name: "gitoodo-mobile-ios",
      type: .static,
      targets: ["GitoodoPlugin", "GitoodoCrypto"])
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(
      name: "GitoodoPlugin",
      dependencies: [
        .byName(name: "Tauri")
      ],
      path: "Sources/GitoodoPlugin"),
    // No dependency: the C functions Rust calls, CryptoKit and the system random generator.
    .target(
      name: "GitoodoCrypto",
      path: "Sources/GitoodoCrypto"),
    .testTarget(
      name: "GitoodoCryptoTests",
      dependencies: ["GitoodoCrypto"],
      path: "Tests/GitoodoCryptoTests"),
  ]
)
