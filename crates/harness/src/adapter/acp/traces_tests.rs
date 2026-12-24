//! Every recorded trace from its first line to its last.

use super::replay::{ANTIGRAVITY, OPENCODE, replay, replay_to};
use crate::adapter::{Event, TurnBy};
use crate::model::{ChatItemBody, NoticeCode};

const OPENCODE_STARTS_ITSELF: [&str; 11] = [
    "11-background",
    "11-selfrun-cancel",
    "11-selfrun-permission",
    "11-selfrun-prompt",
    "11-selfrun-steering",
    "14-selfrun-reopened",
    "14-selfrun-stopped",
    "14-subagent",
    "14-subagent-closed",
    "14-subagent-refused",
    "14-subagent-then-prompt",
];
const ANTIGRAVITY_STARTS_ITSELF: [&str; 5] = [
    "11-cron",
    "11-daemon-selfrun-cancel",
    "11-daemon-selfrun-nothing",
    "11-daemon-selfrun-prompt",
    "11-selfrun-permission",
];

/// Each step is loaded again and checked against the contract as the trace runs.
#[test]
fn every_recorded_trace_keeps_the_promises() {
    let mut traces = 0;
    for (traced, starts) in [
        (OPENCODE, &OPENCODE_STARTS_ITSELF[..]),
        (ANTIGRAVITY, &ANTIGRAVITY_STARTS_ITSELF[..]),
    ] {
        for name in traced.names() {
            traces += 1;
            // One process for several conversations: the second is followed. What follows
            // line 87 is a `session/load`, which is never written.
            let replayed = if name == "10-mcp-pps" {
                replay_to(&traced, &name, 5, 87)
            } else {
                replay(&traced, &name)
            };
            let events = || replayed.events.values().flatten();
            let own = events()
                .filter(|event| {
                    matches!(
                        event,
                        Event::TurnStarted {
                            by: TurnBy::Tool,
                            ..
                        }
                    )
                })
                .count();
            let expected = usize::from(starts.contains(&name.as_str()));
            assert_eq!(own, expected, "{name}");
            let unknown = events()
                .filter(|event| {
                    matches!(event, Event::Item(item) if matches!(
                        item.body,
                        ChatItemBody::Notice { code: NoticeCode::UnknownRequest, .. }
                    ))
                })
                .count();
            assert_eq!(unknown, usize::from(name == "10-mcp-pps"), "{name}");
        }
    }
    assert_eq!(traces, 77);
}
