# Homebrew cask template for Gitoodo (docs/release.md, "Homebrew and winget"). Not published yet: it belongs
# in a tap of its own (github.com/silvio-l/homebrew-gitoodo, then
#   brew install --cask silvio-l/gitoodo/gitoodo
# ), because the name `gitoodo` is not reserved in homebrew/cask. Per release,
# scripts/package-managers.py writes the tap's Casks/gitoodo.rb from this template with `version`
# and `sha256` of releases.json (`downloads.mac`); `brew audit --cask --online` checks the result.
cask "gitoodo" do
  version "0.1.0"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/silvio-l/gitoodo/releases/download/v#{version}/Gitoodo-#{version}-macos-arm64.dmg",
      verified: "github.com/silvio-l/gitoodo/"
  name "Gitoodo"
  desc "Orchestrator for AI coding agents, driven by issues and pull requests"
  homepage "https://gitoodo.com/"

  livecheck do
    url :url
    strategy :github_latest
  end

  # Apple silicon only (docs/release.md). The app needs macOS 11 (LSMinimumSystemVersion), which is
  # already the oldest macOS Homebrew supports on Apple silicon, so no version is named.
  depends_on arch: :arm64
  depends_on :macos

  app "Gitoodo.app"
  # The command line the app ships; the services run their own stable copy (#355).
  binary "#{appdir}/Gitoodo.app/Contents/MacOS/gitoodo"

  # The background services and the start at sign-in are LaunchAgents the app registers (labels as
  # in uninstall.sh); `brew uninstall` stops and removes them. Settings, tokens and clones stay.
  # The online.lindstedt.gitoodo entries are those of Gitoodo 0.1.x, which used another identifier
  # (#595); the app moves them on its first start, so they only remain if it never ran.
  uninstall launchctl: [
              "de.gitoodo.app.daemon",
              "de.gitoodo.app.dispatcher",
              "Gitoodo",
              "online.lindstedt.gitoodo.daemon",
              "online.lindstedt.gitoodo.dispatcher",
            ],
            quit:      [
              "de.gitoodo.app",
              "online.lindstedt.gitoodo",
            ]

  # Settings, logs, caches and the stable CLI copy the services ran; not the keychain entries, the
  # skills and Gitoodo's clones, which uninstall.sh handles:
  # for those, run `curl -fsSL https://gitoodo.com/uninstall.sh | bash`.
  zap trash: [
    "~/Library/Application Support/de.gitoodo.app",
    "~/Library/Application Support/online.lindstedt.gitoodo",
    "~/Library/Caches/de.gitoodo.app",
    "~/Library/Caches/gitoodo-app",
    "~/Library/Caches/online.lindstedt.gitoodo",
    "~/Library/HTTPStorages/de.gitoodo.app",
    "~/Library/HTTPStorages/de.gitoodo.app.binarycookies",
    "~/Library/HTTPStorages/online.lindstedt.gitoodo",
    "~/Library/HTTPStorages/online.lindstedt.gitoodo.binarycookies",
    "~/Library/Logs/de.gitoodo.app",
    "~/Library/Logs/online.lindstedt.gitoodo",
    "~/Library/Preferences/de.gitoodo.app.plist",
    "~/Library/Preferences/online.lindstedt.gitoodo.plist",
    "~/Library/Saved Application State/de.gitoodo.app.savedState",
    "~/Library/Saved Application State/online.lindstedt.gitoodo.savedState",
    "~/Library/WebKit/de.gitoodo.app",
    "~/Library/WebKit/gitoodo-app",
    "~/Library/WebKit/online.lindstedt.gitoodo",
  ]
end
