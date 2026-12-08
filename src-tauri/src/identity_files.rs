//! The app identifier in the files that cannot derive it from
//! [`gitoodo_core::paths::IDENTIFIER`] (#595): Tauri configs, Info.plists, entitlements. Together
//! with `scripts/check-identifier.py` (scripts, docs, installers) this keeps one identifier
//! everywhere.

#[cfg(test)]
mod tests {
    use gitoodo_core::identity_migration::LEGACY_KEYCHAIN_GROUP;
    use gitoodo_core::paths::{
        APPLE_TEAM_ID, IDENTIFIER, KEYCHAIN_GROUP, SERVICE_HELPER_IDENTIFIER,
        TEST_ACCESS_IDENTIFIER,
    };

    fn read(name: &str) -> String {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn json_identifier(name: &str) -> String {
        let value: serde_json::Value = serde_json::from_str(&read(name)).unwrap();
        value["identifier"].as_str().unwrap().to_owned()
    }

    /// The `<string>`s after `<key>{key}</key>`: the value, or the entries of an `<array>`.
    fn plist_strings(text: &str, key: &str) -> Vec<String> {
        let Some(after) = text.split(&format!("<key>{key}</key>")).nth(1) else {
            return Vec::new();
        };
        let after = after.trim_start();
        let scope = if after.starts_with("<array>") {
            &after[..after.find("</array>").unwrap()]
        } else {
            &after[..after.find("</string>").map_or(0, |i| i + "</string>".len())]
        };
        scope
            .split("<string>")
            .skip(1)
            .map(|s| s[..s.find("</string>").unwrap()].to_owned())
            .collect()
    }

    #[test]
    fn tauri_configs_use_the_identifier() {
        assert_eq!(json_identifier("tauri.conf.json"), IDENTIFIER);
        assert_eq!(
            json_identifier("tauri.test-access.conf.json"),
            TEST_ACCESS_IDENTIFIER
        );
    }

    #[test]
    fn helper_info_plist_uses_the_helper_identifier() {
        let info = read("macos/GitoodoService.Info.plist");
        assert_eq!(
            plist_strings(&info, "CFBundleIdentifier"),
            vec![SERVICE_HELPER_IDENTIFIER]
        );
    }

    #[test]
    fn entitlements_claim_the_identifier_and_the_shared_group() {
        let app_id = format!("{APPLE_TEAM_ID}.{IDENTIFIER}");
        for (file, claimed, groups) in [
            (
                "Entitlements.direct.keychain.plist",
                app_id.clone(),
                // The former group second, for the one-time move of the tokens only.
                vec![KEYCHAIN_GROUP, LEGACY_KEYCHAIN_GROUP],
            ),
            (
                "Entitlements.appstore.keychain.plist",
                app_id.clone(),
                vec![KEYCHAIN_GROUP],
            ),
            (
                "Entitlements.service.plist",
                format!("{APPLE_TEAM_ID}.{SERVICE_HELPER_IDENTIFIER}"),
                vec![KEYCHAIN_GROUP],
            ),
        ] {
            let text = read(file);
            assert_eq!(
                plist_strings(&text, "com.apple.application-identifier"),
                vec![claimed],
                "{file}"
            );
            assert_eq!(
                plist_strings(&text, "com.apple.developer.team-identifier"),
                vec![APPLE_TEAM_ID],
                "{file}"
            );
            assert_eq!(
                plist_strings(&text, "keychain-access-groups"),
                groups,
                "{file}"
            );
        }
    }
}
