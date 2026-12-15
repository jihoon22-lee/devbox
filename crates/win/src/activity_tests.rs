use super::*;

fn caption(text: &str) -> Option<String> {
    read_caption(|buffer| {
        let mut count = 0;
        for unit in text.encode_utf16().take(buffer.len() - 1) {
            buffer[count] = unit;
            count += 1;
        }
        buffer[count] = 0;
        count as i32
    })
}

#[test]
fn a_truncated_window_title_never_creates_an_apparent_project_word() {
    let prefix = "x".repeat(4093);
    assert!(caption(&format!("{prefix} google")).is_none());
    assert!(caption(&format!("{prefix} go ")).is_none());
    assert!(caption(&format!("{}😀", "x".repeat(4095))).is_none());
    assert!(read_caption(|_| 0).is_none());
    assert!(
        read_caption(|buf| {
            buf[0] = 0xd800;
            1
        })
        .is_none()
    );
    assert!(read_caption(|_| -1).is_none());
    assert!(read_caption(|_| i32::MAX).is_none());
    assert!(caption("   ").is_none());
    assert_eq!(caption("  메모  ").as_deref(), Some("메모"));
    let exact = format!("{prefix} go");
    assert_eq!(caption(&exact).as_deref(), Some(exact.as_str()));
}

fn win(app: &str, title: &str) -> Window {
    (app.into(), Some(title.into()))
}
fn kind(o: &Option<Observation>) -> Option<ObservationKind> {
    o.as_ref().map(|o| o.kind)
}

#[test]
fn tracker_emits_idle_once_heartbeats_every_30s_and_skips_duplicate_foregrounds() {
    let mut t = Tracker::default();
    let first = t
        .foreground(win("code.exe", "a"), 1_000, 1_000)
        .expect("first window");
    assert_eq!(
        (first.kind, first.app.as_deref(), first.title.as_deref()),
        (ObservationKind::Foreground, Some("code.exe"), Some("a"))
    );
    assert!(
        t.foreground(win("code.exe", "a"), 2_000, 2_000).is_none(),
        "same app and title"
    );
    assert!(
        t.foreground(win("code.exe", "b"), 3_000, 3_000).is_some(),
        "title change"
    );
    let current = || Some(win("code.exe", "b"));

    // Input advanced 29 s since the last report: nothing; 30 s: a heartbeat.
    assert!(
        t.tick(40_000, 40_000, Some(8_000), 300_000, current)
            .is_none()
    );
    let beat = t.tick(45_000, 45_000, Some(12_000), 300_000, current);
    assert_eq!(kind(&beat), Some(ObservationKind::Input));
    let beat = beat.expect("heartbeat");
    assert_eq!(
        (beat.last_input_ms, beat.title.as_deref()),
        (33_000, Some("b"))
    );
    assert!(
        t.tick(50_000, 50_000, Some(17_000), 300_000, current)
            .is_none(),
        "no new input"
    );

    // Idle once, carrying the last input time.
    let idle = t
        .tick(400_000, 400_000, Some(367_000), 300_000, current)
        .expect("idle");
    assert_eq!(
        (idle.kind, idle.last_input_ms),
        (ObservationKind::Idle, 33_000)
    );
    assert!(
        t.tick(405_000, 405_000, Some(372_000), 300_000, current)
            .is_none(),
        "idle once"
    );
    assert!(
        t.foreground(win("other.exe", "c"), 406_000, 33_000)
            .is_none(),
        "remembered while idle"
    );

    // Input resumes: the current window again even if unchanged.
    let back = t
        .tick(410_000, 410_000, Some(1_000), 300_000, current)
        .expect("resume");
    assert_eq!(
        (back.kind, back.title.as_deref(), back.last_input_ms),
        (ObservationKind::Foreground, Some("b"), 409_000)
    );
    assert!(
        t.foreground(win("code.exe", "b"), 411_000, 409_000)
            .is_none()
    );
    assert!(
        t.tick(415_000, 415_000, Some(6_000), 300_000, current)
            .is_none(),
        "resume counts as the last report"
    );
}

#[test]
fn a_suspend_gap_goes_idle_at_the_last_input_before_it() {
    let mut t = Tracker::default();
    let current = || Some(win("code.exe", "a"));
    t.foreground(win("code.exe", "a"), 1_000, 1_000);
    assert!(
        t.tick(5_000, 5_000, Some(1_000), 300_000, current)
            .is_none()
    );
    assert!(
        t.tick(10_000, 10_000, Some(2_000), 300_000, current)
            .is_none(),
        "10 s is not a gap"
    );
    // Asleep for an hour; the waking key press is 1 s old.
    let idle = t
        .tick(3_610_000, 3_610_000, Some(1_000), 300_000, current)
        .expect("gap");
    assert_eq!(
        (idle.kind, idle.last_input_ms),
        (ObservationKind::Idle, 8_000)
    );
    let back = t
        .tick(3_615_000, 3_615_000, Some(2_000), 300_000, current)
        .expect("resume");
    assert_eq!(
        (back.kind, back.last_input_ms),
        (ObservationKind::Foreground, 3_613_000)
    );
    // A gap while already idle adds no second idle; input resumes as usual.
    assert!(
        t.tick(3_620_000, 3_620_000, Some(400_000), 300_000, current)
            .is_some_and(|o| o.kind == ObservationKind::Idle)
    );
    assert!(
        t.tick(9_000_000, 9_000_000, Some(1_000), 300_000, current)
            .is_some_and(|o| o.kind == ObservationKind::Foreground)
    );
    // A wall-clock jump is not a gap; only the monotonic clock decides.
    assert!(
        t.tick(20_000_000, 9_005_000, Some(1_000), 300_000, current)
            .is_none_or(|o| o.kind != ObservationKind::Idle)
    );
}

#[test]
fn missing_input_reading_on_secure_desktop_never_fabricates_activity_or_wakes_idle() {
    let mut t = Tracker::default();
    let current = || Some(win("code.exe", "a"));
    t.foreground(win("code.exe", "a"), 1_000, 1_000);
    // Last observed input at 1_000; GetLastInputInfo now fails (lock screen / UAC).
    assert!(t.tick(40_000, 40_000, None, 300_000, current).is_none());
    // Still no fabricated heartbeat even 60 s later.
    assert!(t.tick(45_000, 45_000, None, 300_000, current).is_none());
    // Crossing idle threshold while locked closes at last observed input (1_000).
    let idle = t
        .tick(305_000, 50_000, None, 300_000, current)
        .expect("idle on lock screen");
    assert_eq!(
        (idle.kind, idle.last_input_ms),
        (ObservationKind::Idle, 1_000)
    );
    // Another missing reading must not wake from idle.
    assert!(t.tick(310_000, 55_000, None, 300_000, current).is_none());
}
