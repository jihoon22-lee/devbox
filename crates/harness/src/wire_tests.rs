use crate::wire::{
    AskerRefusal, AskerState, Entry, FromHost, MAX_BODY, MAX_HEADER, PROTOCOL, RefuseReason,
    Stream, ToHost, WireError, read_frame, write_frame,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fmt::Debug;
use tokio::io::{AsyncWriteExt, duplex};

fn prefix(header: usize, body: usize) -> Vec<u8> {
    let mut bytes = (header as u32).to_le_bytes().to_vec();
    bytes.extend((body as u32).to_le_bytes());
    bytes
}

async fn read(mut bytes: &[u8]) -> Result<Option<(ToHost, Vec<u8>)>, WireError> {
    read_frame(&mut bytes).await
}

#[tokio::test]
async fn frames_survive_any_split() {
    let frames = [
        (ToHost::Write { id: 1 }, b"{\"a\":1}\n".to_vec()),
        (ToHost::Ack { seq: 9 }, Vec::new()),
        (ToHost::CloseInput, vec![0, 255, 10]),
    ];
    let mut bytes = Vec::new();
    for (header, body) in &frames {
        write_frame(&mut bytes, header, body).await.expect("write");
    }
    let (mut near, mut far) = duplex(1);
    let feed = tokio::spawn(async move {
        for byte in bytes {
            near.write_all(&[byte]).await.expect("feed");
        }
    });
    for expected in &frames {
        let got = read_frame::<ToHost>(&mut far).await.expect("read");
        assert_eq!(got.as_ref(), Some(expected));
    }
    assert!(matches!(read_frame::<ToHost>(&mut far).await, Ok(None)));
    feed.await.expect("feed task");

    let mut one = Vec::new();
    write_frame(&mut one, &ToHost::Write { id: 1 }, b"abc")
        .await
        .expect("write");
    // Inside the lengths, inside the header and inside the body.
    for cut in [1, 7, 8, 12, one.len() - 1] {
        let got = read(&one[..cut]).await;
        assert!(matches!(got, Err(WireError::Truncated)), "cut at {cut}");
    }
    // Only the lengths are there: an answer of TooLarge means nothing more was read.
    for lengths in [prefix(MAX_HEADER + 1, 0), prefix(2, MAX_BODY + 1)] {
        assert!(matches!(read(&lengths).await, Err(WireError::TooLarge)));
    }
    let mut not_json = prefix(2, 0);
    not_json.extend(b"no");
    assert!(matches!(read(&not_json).await, Err(WireError::Header)));

    let mut out = Vec::new();
    let body = vec![0; MAX_BODY + 1];
    let got = write_frame(&mut out, &ToHost::Terminate, &body).await;
    assert!(matches!(got, Err(WireError::TooLarge)));
    let got = write_frame(&mut out, &"x".repeat(MAX_HEADER), &[]).await;
    assert!(matches!(got, Err(WireError::TooLarge)));
    assert!(out.is_empty());
}

fn round_trips<T: Serialize + DeserializeOwned + PartialEq + Debug>(table: &[(T, &str)]) {
    for (value, text) in table {
        let written = serde_json::to_string(value).expect("serialize");
        assert_eq!(
            written, *text,
            "the text between the host and the daemon changed: raise PROTOCOL with this table"
        );
        assert_eq!(&serde_json::from_str::<T>(text).expect("parse"), value);
    }
}

#[test]
fn every_message_round_trips() {
    assert_eq!(PROTOCOL, 2, "a new PROTOCOL needs a new table here");
    round_trips(&[
        (
            ToHost::Hello {
                protocol: 2,
                task: "a1".into(),
                generation: 2,
                after: 3,
            },
            r#"{"type":"hello","protocol":2,"task":"a1","generation":2,"after":3}"#,
        ),
        (ToHost::Write { id: 3 }, r#"{"type":"write","id":3}"#),
        (ToHost::Ack { seq: 7 }, r#"{"type":"ack","seq":7}"#),
        (
            ToHost::Answer {
                call: "1".into(),
                error: false,
            },
            r#"{"type":"answer","call":"1","error":false}"#,
        ),
        (ToHost::CloseInput, r#"{"type":"close_input"}"#),
        (ToHost::Terminate, r#"{"type":"terminate"}"#),
    ]);
    let entry = |entry| FromHost::Entry {
        seq: 7,
        at_ms: 1,
        entry,
    };
    round_trips(&[
        (
            FromHost::Hello {
                protocol: 2,
                task: "a1".into(),
                generation: 2,
                host_pid: 40,
                first_seq: 1,
                next_seq: 5,
                last_write: 3,
            },
            r#"{"type":"hello","protocol":2,"task":"a1","generation":2,"host_pid":40,"first_seq":1,"next_seq":5,"last_write":3}"#,
        ),
        (
            FromHost::Refused {
                protocol: 2,
                reason: RefuseReason::Protocol,
            },
            r#"{"type":"refused","protocol":2,"reason":"protocol"}"#,
        ),
        (
            FromHost::Refused {
                protocol: 2,
                reason: RefuseReason::Target,
            },
            r#"{"type":"refused","protocol":2,"reason":"target"}"#,
        ),
        (
            entry(Entry::Out),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"out"}}"#,
        ),
        (
            entry(Entry::Err),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"err"}}"#,
        ),
        (
            entry(Entry::Prep),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"prep"}}"#,
        ),
        (
            entry(Entry::PrepEnd {
                code: Some(3),
                signal: None,
            }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"prep_end","code":3,"signal":null}}"#,
        ),
        (
            entry(Entry::Started { pid: 41 }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"started","pid":41}}"#,
        ),
        (
            entry(Entry::Wrote { id: 3 }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"wrote","id":3}}"#,
        ),
        (
            entry(Entry::WriteFailed { id: 3 }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"write_failed","id":3}}"#,
        ),
        (
            entry(Entry::Lost { from: 2, to: 7 }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"lost","from":2,"to":7}}"#,
        ),
        (
            entry(Entry::TooLong {
                stream: Stream::Out,
                bytes: 9,
            }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"too_long","stream":"out","bytes":9}}"#,
        ),
        (
            entry(Entry::TooLong {
                stream: Stream::Err,
                bytes: 9,
            }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"too_long","stream":"err","bytes":9}}"#,
        ),
        (
            entry(Entry::Asker {
                state: AskerState::Came,
            }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"asker","state":{"kind":"came"}}}"#,
        ),
        (
            entry(Entry::Asker {
                state: AskerState::Left,
            }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"asker","state":{"kind":"left"}}}"#,
        ),
        (
            entry(Entry::Asker {
                state: AskerState::Refused {
                    why: AskerRefusal::Parent,
                },
            }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"asker","state":{"kind":"refused","why":"parent"}}}"#,
        ),
        (
            entry(Entry::Asked {
                call: "1".into(),
                name: "list_targets".into(),
            }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"asked","call":"1","name":"list_targets"}}"#,
        ),
        (
            entry(Entry::AskOver { call: "1".into() }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"ask_over","call":"1"}}"#,
        ),
        (
            entry(Entry::Told { call: "1".into() }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"told","call":"1"}}"#,
        ),
        (
            entry(Entry::End {
                code: None,
                signal: Some(15),
            }),
            r#"{"type":"entry","seq":7,"at_ms":1,"entry":{"kind":"end","code":null,"signal":15}}"#,
        ),
    ]);
}
