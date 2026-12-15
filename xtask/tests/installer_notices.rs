//! Keep the Windows build and install settings covered by the printed notices.
use std::{fs, path::Path};

fn reviewed_bundle(config: &serde_json::Value, base: bool) -> bool {
    // Overlays inherit the base NSIS target unless they set their own.
    let nsis = config.pointer("/bundle/targets").map_or(!base, |targets| {
        targets == "nsis"
            || targets
                .as_array()
                .is_some_and(|list| list.len() == 1 && list[0] == "nsis")
    });
    // The runtime bootstrapper is downloaded at install time. Embedding or supplying a runtime
    // would change the software being redistributed, and needs its own notice review.
    nsis && ["webviewInstallMode", "webview-install-mode"]
        .iter()
        .all(|key| {
            config
                .pointer(&format!("/bundle/windows/{key}"))
                .is_none_or(|mode| {
                    mode.get("type").and_then(serde_json::Value::as_str)
                        == Some("downloadBootstrapper")
                })
        })
}

#[test]
fn an_extra_installer_target_or_bundled_webview_requires_notice_review() {
    use serde_json::json;
    assert!(reviewed_bundle(&json!({}), false));
    assert!(!reviewed_bundle(&json!({}), true));
    assert!(reviewed_bundle(
        &json!({"bundle":{"targets":["nsis"],"windows":{"webviewInstallMode":{"type":"downloadBootstrapper"}}}}),
        true
    ));
    assert!(!reviewed_bundle(
        &json!({"bundle":{"targets":["nsis","msi"]}}),
        false
    ));
    assert!(!reviewed_bundle(
        &json!({"bundle":{"windows":{"webview-install-mode":{"type":"embedBootstrapper"}}}}),
        false
    ));
}

#[test]
fn tauri_configs_still_match_the_installer_described_in_the_notices() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/src-tauri");
    let files = fs::read_dir(dir).expect("app configuration");
    let mut base = false;
    for file in files {
        let path = file.expect("entry").path();
        let name = path
            .file_name()
            .expect("config directory entry")
            .to_string_lossy();
        if !name.starts_with("tauri") || !name.ends_with(".conf.json") {
            continue;
        }
        base |= name == "tauri.conf.json";
        let config: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("read configuration"))
                .expect("valid Tauri JSON");
        assert!(
            reviewed_bundle(&config, name == "tauri.conf.json"),
            "review NSIS and WebView2 notices for {name}"
        );
        for field in ["staticVCRuntime", "staticVcRuntime", "static-vc-runtime"] {
            if let Some(value) = config.pointer(&format!("/build/windows/{field}")) {
                assert_eq!(
                    value.as_bool(),
                    Some(true),
                    "review the C runtime notice for {name}"
                );
            }
        }
        for key in [
            "/bundle/fileAssociations",
            "/bundle/file-associations",
            "/bundle/windows/nsis/template",
            "/bundle/windows/nsis/installer-hooks",
        ] {
            assert!(
                config.pointer(key).is_none(),
                "review the NSIS notices for {name} {key}"
            );
        }
        let hooks = config.pointer("/bundle/windows/nsis/installerHooks");
        let compression = config.pointer("/bundle/windows/nsis/compression");
        assert_eq!(
            compression,
            (name == "tauri.conf.json").then_some(&serde_json::json!("zlib")),
            "review the NSIS decoder notices for {name}"
        );
        if name == "tauri.conf.json" {
            assert_eq!(
                hooks.and_then(serde_json::Value::as_str),
                Some("./nsis/hooks.nsh"),
                "review the NSIS notices for {name} installerHooks"
            );
        } else {
            assert!(
                hooks.is_none(),
                "review the NSIS notices for {name} installerHooks"
            );
        }
    }
    assert!(base, "base Tauri configuration must be checked");
    let hooks_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/src-tauri/nsis/hooks.nsh");
    let hooks = fs::read_to_string(&hooks_path).expect("read NSIS installer hooks");
    assert!(
        hooks.contains("!macro NSIS_HOOK_POSTUNINSTALL"),
        "NSIS hooks must define NSIS_HOOK_POSTUNINSTALL"
    );
    assert!(
        hooks.contains("$UpdateMode <> 1")
            && hooks.contains(r#"DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${BUNDLEID}""#),
        "NSIS_HOOK_POSTUNINSTALL must guard Run key removal with UpdateMode <> 1"
    );
    let lower = hooks.to_ascii_lowercase();
    assert_eq!(
        lower.matches("!macro ").count(),
        1,
        "extra NSIS hook macros require notice review"
    );
    assert!(
        !lower.contains("!include") && !lower.contains("!addplugindir"),
        "third-party NSIS includes or plugins require notice review"
    );
}

#[test]
fn notices_link_the_actual_decoder_and_the_build_tool_terms() {
    let notices = include_str!("../../THIRD_PARTY_NOTICES.md");
    for expected in [
        "https://github.com/nsis-dev/nsis/blob/v311/Source/zlib/INFBLOCK.C",
        "The zlib compression module for NSIS is licensed under the zlib/libpng license.",
        "https://visualstudio.microsoft.com/license-terms/vs2026-ga-pro-enterprise/",
        "https://learn.microsoft.com/en-us/visualstudio/releases/2026/redistribution",
    ] {
        assert!(
            notices.contains(expected),
            "missing installer reference {expected}"
        );
    }
}
