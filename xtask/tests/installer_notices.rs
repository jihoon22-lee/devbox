//! Keep the Windows build and install settings covered by the printed notices.
use std::{fs, path::Path};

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
        if !name.starts_with("tauri.") || !name.ends_with(".conf.json") {
            continue;
        }
        base |= name == "tauri.conf.json";
        let config: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("read configuration"))
                .expect("valid Tauri JSON");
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
            "/bundle/windows/nsis/compression",
            "/bundle/windows/nsis/installerHooks",
            "/bundle/windows/nsis/installer-hooks",
        ] {
            assert!(
                config.pointer(key).is_none(),
                "review the NSIS notices for {name} {key}"
            );
        }
    }
    assert!(base, "base Tauri configuration must be checked");
}
