# Privacy

Gitoodo runs on your computer and talks to the servers you configure. This page summarises what that means in practice; the binding text is the [privacy policy](site:privacy/).

## Your tokens

Forge tokens live only in the system secret store (macOS Keychain, Windows Credential Manager, Secret Service). Headless services read them from systemd credentials or the service environment. They are never written to settings files, logs or error messages, and the app's interface never sees them: all network access runs in the app's Rust core.

## Which connections Gitoodo makes

- **Your forges.** Syncing issues, pull requests and labels with the Forgejo, Gitea, GitHub or GitLab servers you added.
- **Chat notifications** (optional). Only to the webhook you configure.
- **Feedback.** Only when you press **Send** in the feedback dialog. Your text and the category always go; technical details, logs, screenshots and a reply address only if you choose so for that message, with a preview first.
- **Anonymous usage statistics.** On by default, switchable in the last step of the introduction and any time under Settings → General. Nothing is sent before you finish the introduction, and they never contain repository or account names, contents, tokens or server addresses.

Every connection with its destination and content is listed in the [network inventory](dev:network-inventory).

## Agents and workers

Workers and the orchestrator chat run the agent CLIs on your machine (or on hosts you add over SSH) under your own subscription. What those agents send to their providers is governed by the provider's terms; Gitoodo adds no API key and no proxy.

## These pages

The documentation is static: no tracking, no cookies and no third-party requests. The search runs in your browser over an index that comes with the pages.

## More

- [Privacy policy](site:privacy/) of the website and the app
- [Privacy policy in the repository](dev:privacy-policy), with the details of the feedback relay
- [Network inventory](dev:network-inventory)
