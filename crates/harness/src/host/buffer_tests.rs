use crate::host::buffer::{Buffer, MAX_BODIES};
use crate::wire::Entry;

const MB: usize = 1024 * 1024;

fn all(buffer: &Buffer) -> Vec<(u64, Entry, usize)> {
    let mut seen = Vec::new();
    let mut after = 0;
    while let Some(item) = buffer.after(after) {
        seen.push((item.seq, item.entry.clone(), item.body.len()));
        after = item.seq;
    }
    seen
}

#[test]
fn a_flood_of_empty_lines_is_bounded() {
    let mut buffer = Buffer::default();
    for _ in 0..1_000_000 {
        buffer.push(0, Entry::Out, Vec::new());
        buffer.evict(u64::MAX);
    }
    assert!(buffer.len() <= 262_144, "{} entries", buffer.len());
    assert_eq!(buffer.first_seq(), 1);
    assert_eq!(buffer.next_seq(), 1_000_001);
}

#[test]
fn the_oldest_lines_become_one_lost() {
    let mut buffer = Buffer::default();
    for _ in 0..40 {
        buffer.push(0, Entry::Out, vec![0; MB]);
    }
    assert!(buffer.full());
    buffer.evict(u64::MAX);
    let seen = all(&buffer);
    let (seq, ref entry, _) = seen[0];
    assert_eq!(*entry, Entry::Lost { from: 1, to: seq });
    let bodies: usize = seen.iter().map(|(_, _, len)| len).sum();
    assert!(bodies <= MAX_BODIES, "{bodies}");
    assert!(seen[1..].iter().all(|(_, entry, _)| *entry == Entry::Out));
    assert_eq!(seen.last().map(|item| item.0), Some(40));
    assert_eq!(buffer.first_seq(), 1);
}

#[test]
fn a_result_of_a_write_stays_between_two_losts() {
    let mut buffer = Buffer::default();
    for seq in 1..=80 {
        if seq == 21 {
            buffer.push(0, Entry::Wrote { id: 1 }, Vec::new());
        } else {
            buffer.push(0, Entry::Err, vec![0; MB]);
        }
        buffer.evict(u64::MAX);
    }
    let seen = all(&buffer);
    assert_eq!(seen[0].1, Entry::Lost { from: 1, to: 20 });
    assert_eq!((seen[1].0, &seen[1].1), (21, &Entry::Wrote { id: 1 }));
    assert!(matches!(seen[2].1, Entry::Lost { from: 22, .. }));
}

#[test]
fn nothing_above_the_given_number_is_dropped() {
    let mut buffer = Buffer::default();
    for _ in 0..40 {
        buffer.push(0, Entry::Out, vec![0; MB]);
    }
    buffer.evict(3);
    assert_eq!(all(&buffer)[0].1, Entry::Lost { from: 1, to: 3 });
    assert_eq!(all(&buffer)[1].0, 4);
    assert!(buffer.full());
}

#[test]
fn an_ack_moves_the_first_number() {
    let mut buffer = Buffer::default();
    for _ in 0..40 {
        buffer.push(0, Entry::Prep, vec![0; MB]);
    }
    buffer.evict(u64::MAX);
    // Inside the lost range, on a kept entry and at the very end.
    for seq in [3, 30, 40] {
        buffer.ack(seq);
        assert_eq!(buffer.first_seq(), seq + 1);
        assert_eq!(buffer.acked(), seq);
    }
    assert_eq!(buffer.len(), 0);
    assert!(!buffer.full());
    // A number never given is not remembered as given.
    buffer.ack(1000);
    assert_eq!(buffer.acked(), 40);
}
