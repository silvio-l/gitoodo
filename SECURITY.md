# Security Policy

## Supported versions

Security fixes go into the latest release only.

## Reporting a vulnerability

Please do not open a public issue. Report it privately through
[GitHub Security Advisories](https://github.com/silvio-l/gitoodo/security/advisories/new).

Include a description and the impact, steps to reproduce or a proof of concept if you have one,
and the affected version (Settings → About Gitoodo).

You get an acknowledgment within a few days and a status update with an initial assessment
within two weeks. Credit in the release notes is given unless you prefer to stay anonymous.

## Scope

In scope:

- The Gitoodo app, the `gitoodo` command line and its services (classifier, dispatcher, satellites)
- Token handling (system secret store, service environment) and the forge adapters
- The install and uninstall scripts (`scripts/install.*`, `scripts/uninstall.*`) and the
  release manifest checks

Out of scope:

- The forges themselves (GitHub, GitLab, Gitea, Forgejo) and the coding agents Gitoodo starts
- Third-party dependencies (please report those upstream)
- Social engineering

## Security practices

- All network access happens in the Rust core; tokens are kept only in the system secret store
  (macOS keychain, Windows Credential Manager, Secret Service) or the service environment and
  never written to files, logs or error texts.
- Workers hold no forge credential; pushing and opening pull requests goes through Gitoodo.
- Every host the app contacts on its own is listed in
  [docs/privacy-network-inventory.md](docs/privacy-network-inventory.md).
- Whose forge text may steer a worker, the worker permission modes and how the token stays out of
  the worker's reach: [docs/security.md](docs/security.md).
