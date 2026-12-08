# Homebrew tap for Gitoodo

This folder is the source of the tap repository `silvio-l/homebrew-gitoodo`: its `README.md` (this
file) and, written per release by `scripts/package-managers.py`, `Casks/gitoodo.rb`. Steps in
`docs/release.md` ("Homebrew and winget").

---

Gitoodo is an open-source desktop app that runs coding agents (Claude Code, Codex, Gemini CLI)
against the issues of your repositories on Forgejo, Gitea, GitHub or GitLab. Website:
<https://gitoodo.com/>, source: <https://github.com/silvio-l/gitoodo>.

## Install

macOS 11 or later on Apple silicon:

```sh
brew install --cask silvio-l/gitoodo/gitoodo
```

This installs `Gitoodo.app` (signed and notarized) and the `gitoodo` command. Start the app from
Applications; it guides you through the first steps.

## Update

Gitoodo tells you about a new version itself. With Homebrew:

```sh
brew upgrade --cask gitoodo
```

Settings, accounts and tokens stay.

## Uninstall

```sh
brew uninstall --cask gitoodo        # app, command and background services
brew uninstall --zap --cask gitoodo  # also settings, logs and caches
```

Tokens in the keychain, the agent skill and repositories Gitoodo cloned are not touched by Homebrew;
to remove those too, run `curl -fsSL https://gitoodo.com/uninstall.sh | bash`.

## Problems

Issues with the app: <https://github.com/silvio-l/gitoodo/issues>. This tap only holds the cask; it
is updated with every release.
