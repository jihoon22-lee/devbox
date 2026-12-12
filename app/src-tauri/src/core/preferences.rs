use super::settings::Settings;
use std::io;

const SAVE_FAILED: &str =
    "자동 시작 설정을 저장하지 못했습니다. 설정 폴더의 쓰기 권한과 여유 공간을 확인하세요.";
#[cfg(windows)]
pub const READ_FAILED: &str = "자동 시작 상태를 확인하지 못했습니다. Windows 설정 → 앱 → 시작 앱에서 Devbox의 상태를 확인하세요.";
const CHANGE_FAILED: &str =
    "자동 시작을 변경하지 못했습니다. Windows 설정 → 앱 → 시작 앱에서 Devbox의 상태를 확인하세요.";
const RESTORE_FAILED: &str = "자동 시작을 원래 상태로 복원하지 못했습니다. Windows 설정 → 앱 → 시작 앱에서 Devbox의 상태를 확인하세요.";

pub fn change_autostart(
    settings: &mut Settings,
    current: bool,
    enabled: bool,
    first_run: bool,
    mut change_os: impl FnMut(bool) -> io::Result<()>,
    persist: impl FnOnce(&Settings) -> io::Result<()>,
) -> io::Result<()> {
    if current != enabled && change_os(enabled).is_err() {
        return Err(io::Error::other(if change_os(current).is_err() {
            RESTORE_FAILED
        } else {
            CHANGE_FAILED
        }));
    }
    let old = settings.clone();
    settings.autostart = enabled;
    settings.autostart_asked |= first_run;
    if persist(settings).is_err() {
        *settings = old;
        if current != enabled && change_os(current).is_err() {
            return Err(io::Error::other(format!("{SAVE_FAILED} {RESTORE_FAILED}")));
        }
        return Err(io::Error::other(SAVE_FAILED));
    }
    Ok(())
}
/// [나중에] on the first-run dialog: the question was asked, and that is all that is saved. It
/// takes no OS closure on purpose, so the autostart registration cannot be read, set or turned on
/// from here, and the recorded choice (`autostart`) stays as it was. If the save fails, the
/// settings are left as they were.
pub fn mark_asked(
    settings: &mut Settings,
    persist: impl FnOnce(&Settings) -> io::Result<()>,
) -> io::Result<()> {
    if settings.autostart_asked {
        return Ok(());
    }
    settings.autostart_asked = true;
    if persist(settings).is_err() {
        settings.autostart_asked = false;
        return Err(io::Error::other(SAVE_FAILED));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::settings;

    #[test]
    fn autostart_errors_give_recovery_steps_without_echoing_private_values() {
        let dir = tempfile::tempdir().expect("owned settings directory");
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"autostart":"private-setting"}"#)
            .expect("write malformed settings");
        let failure = settings::with_settings::<()>(&path, |_| panic!("unexpected mutation"))
            .expect_err("invalid autostart setting must be rejected")
            .to_string();
        assert!(!failure.contains("private-setting"));
        assert!(failure.contains("settings.json") && failure.contains("1행"));
        for (os_fails, rollback_fails, expected) in [
            (true, false, "시작 앱"),
            (false, false, "쓰기 권한"),
            (false, true, "복원"),
        ] {
            let mut settings = Settings::default();
            let error = change_autostart(
                &mut settings,
                false,
                true,
                true,
                |enable| {
                    if (enable && os_fails) || (!enable && rollback_fails) {
                        Err(io::Error::other("private-registry"))
                    } else {
                        Ok(())
                    }
                },
                |_| Err(io::Error::other("private-save")),
            )
            .expect_err("failed autostart operation must be reported")
            .to_string();
            assert!(
                error.contains(expected) && !error.contains("private-"),
                "{error}"
            );
            assert!(!settings.autostart_asked && !settings.autostart);
        }
        let failure = mark_asked(&mut Settings::default(), |_| {
            Err(io::Error::other("private-save"))
        })
        .expect_err("failed first-run save must be reported")
        .to_string();
        assert!(failure.contains("쓰기 권한") && !failure.contains("private-"));
    }

    #[test]
    fn asking_later_saves_the_question_and_nothing_else() {
        for autostart in [true, false] {
            let mut settings = Settings {
                autostart,
                distro: Some("Ubuntu".into()),
                ..Settings::default()
            };
            let mut saved = None;
            mark_asked(&mut settings, |value| {
                saved = Some((value.autostart_asked, value.autostart, value.distro.clone()));
                Ok(())
            })
            .unwrap();
            assert!(settings.autostart_asked);
            assert_eq!(settings.autostart, autostart);
            assert_eq!(saved, Some((true, autostart, Some("Ubuntu".into()))));
        }
    }

    #[test]
    fn a_question_already_asked_is_not_saved_again() {
        let mut settings = Settings {
            autostart_asked: true,
            ..Settings::default()
        };
        mark_asked(&mut settings, |_| {
            panic!("nothing changed, nothing to save")
        })
        .unwrap();
        assert!(settings.autostart_asked);
    }

    #[test]
    fn a_failed_save_leaves_the_question_unasked() {
        let mut settings = Settings::default();
        assert!(mark_asked(&mut settings, |_| Err(io::Error::other("disk full"))).is_err());
        assert!(!settings.autostart_asked);
    }

    #[test]
    fn the_saved_file_keeps_every_other_setting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        settings::update(&path, |settings| {
            settings.distro = Some("Ubuntu".into());
            settings.autostart = false;
            settings.tray_notice_shown = true;
        })
        .unwrap();
        settings::with_settings(&path, |settings| {
            mark_asked(settings, |settings| settings::save(&path, settings))
        })
        .unwrap();
        let saved = settings::load(&path).unwrap();
        assert!(saved.autostart_asked && saved.tray_notice_shown);
        assert!(!saved.autostart);
        assert_eq!(saved.distro.as_deref(), Some("Ubuntu"));
    }

    #[test]
    fn first_run_is_only_completed_after_os_and_settings_succeed() {
        let mut settings = Settings::default();
        assert!(!settings.autostart_asked && !settings.autostart);
        assert!(
            change_autostart(
                &mut settings,
                false,
                true,
                true,
                |_| Err(io::Error::other("registry failed")),
                |_| Ok(())
            )
            .is_err()
        );
        assert!(!settings.autostart_asked);
        let mut calls = vec![];
        assert!(
            change_autostart(
                &mut settings,
                false,
                true,
                true,
                |value| {
                    calls.push(value);
                    Ok(())
                },
                |_| Err(io::Error::other("disk full"))
            )
            .is_err()
        );
        assert_eq!(calls, [true, false]);
        assert!(!settings.autostart_asked);
        change_autostart(
            &mut settings,
            false,
            false,
            true,
            |_| panic!("already disabled"),
            |_| Ok(()),
        )
        .unwrap();
        assert!(settings.autostart_asked && !settings.autostart);
    }
}
