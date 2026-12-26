//! Incremental byte masking shared by process logs and API streams.
//!
//! Aho-Corasick with one output per trie node: all matches ending at the
//! same byte are nested, so the longest covers them all. Failure links also
//! identify the only tail that could still grow into a future match.
use std::{collections::VecDeque, ops::Range, sync::Arc};
use zeroize::{DefaultIsZeroes, Zeroize, Zeroizing};

pub const MASK: &str = "[REDACTED]";

// Root is node zero. Sibling scans are bounded by the byte alphabet and
// the hot root lookup is direct. No heap allocation per node or per match.
#[derive(Clone, Copy, Default)]
struct Node {
    first: u32,
    sibling: u32,
    fail: u32,
    depth: u32,
    matched: u32,
    byte: u8,
}
impl DefaultIsZeroes for Node {}

struct Trie {
    root: Zeroizing<[u32; 256]>,
    nodes: Zeroizing<Vec<Node>>,
    longest: usize,
}
impl Trie {
    fn child(&self, state: u32, byte: u8) -> u32 {
        if state == 0 {
            return self.root[byte as usize];
        }
        let mut id = self.nodes[state as usize].first;
        while id != 0 {
            let node = &self.nodes[id as usize];
            if node.byte == byte {
                break;
            }
            id = node.sibling;
        }
        id
    }

    fn advance(&self, mut state: u32, byte: u8) -> u32 {
        loop {
            let next = self.child(state, byte);
            if next != 0 || state == 0 {
                return next;
            }
            state = self.nodes[state as usize].fail;
        }
    }

    fn insert(&mut self, pattern: &[u8]) {
        let mut state = 0;
        for &byte in pattern {
            let mut next = self.child(state, byte);
            if next == 0 {
                next = self.nodes.len() as u32;
                let parent = &mut self.nodes[state as usize];
                let node = Node {
                    sibling: parent.first,
                    depth: parent.depth + 1,
                    byte,
                    ..Default::default()
                };
                parent.first = next;
                self.nodes.push(node);
                if state == 0 {
                    self.root[byte as usize] = next;
                }
            }
            state = next;
        }
        self.nodes[state as usize].matched = pattern.len() as u32;
        self.longest = self.longest.max(pattern.len());
    }

    fn link_suffixes(&mut self) {
        let mut queue = VecDeque::from([0u32]);
        while let Some(parent) = queue.pop_front() {
            let mut child = self.nodes[parent as usize].first;
            while child != 0 {
                let node = self.nodes[child as usize];
                if parent != 0 {
                    let fail = self.advance(self.nodes[parent as usize].fail, node.byte);
                    self.nodes[child as usize].fail = fail;
                    self.nodes[child as usize].matched =
                        node.matched.max(self.nodes[fail as usize].matched);
                }
                queue.push_back(child);
                child = node.sibling;
            }
        }
    }
}

#[derive(Clone)]
pub struct Matcher(Arc<Trie>);

impl Matcher {
    /// The callers bound total bytes before collecting the patterns. Reserve
    /// once so a growing Vec cannot leave old copies of secret bytes behind.
    pub fn compile(patterns: &[impl AsRef<[u8]>]) -> Option<Self> {
        let count = patterns
            .iter()
            .try_fold(1usize, |n, p| n.checked_add(p.as_ref().len()))?;
        u32::try_from(count).ok()?;
        let mut nodes = Zeroizing::new(Vec::new());
        nodes.try_reserve_exact(count).ok()?;
        nodes.push(Node::default());
        let mut trie = Trie {
            root: Zeroizing::new([0; 256]),
            nodes,
            longest: 0,
        };
        for pattern in patterns {
            trie.insert(pattern.as_ref());
        }
        trie.link_suffixes();
        Some(Self(Arc::new(trie)))
    }

    pub fn contains(&self, bytes: &[u8]) -> bool {
        let mut state = 0;
        bytes.iter().any(|&byte| {
            state = self.0.advance(state, byte);
            self.0.nodes[state as usize].matched != 0
        })
    }

    /// For each byte a pattern ends at, the longest one that does. In order of their ends; a find
    /// may overlap the ones before it.
    pub fn find(&self, bytes: &[u8]) -> Vec<Range<usize>> {
        let mut state = 0;
        let ends = bytes.iter().enumerate().filter_map(|(at, &byte)| {
            state = self.0.advance(state, byte);
            let len = self.0.nodes[state as usize].matched as usize;
            (len != 0).then(|| at + 1 - len..at + 1)
        });
        ends.collect()
    }

    /// The longest end of `bytes` that a pattern begins with.
    pub fn begun(&self, bytes: &[u8]) -> Range<usize> {
        let state = bytes
            .iter()
            .fold(0, |state, &byte| self.0.advance(state, byte));
        bytes.len() - self.0.nodes[state as usize].depth as usize..bytes.len()
    }

    pub fn stream(&self) -> Stream {
        Stream {
            matcher: self.clone(),
            state: 0,
            pending: VecDeque::with_capacity(self.0.longest),
            held: 0,
        }
    }
}

// Each pending piece is one raw byte or one contiguous masked interval.
// A mask already emitted may still overlap a later match across chunks.
#[derive(Clone, Copy, Default)]
struct Piece {
    len: u32,
    byte: u8,
    masked: bool,
    emitted: bool,
}
impl DefaultIsZeroes for Piece {}

pub struct Stream {
    matcher: Matcher,
    state: u32,
    pending: VecDeque<Piece>,
    held: u32,
}
impl Drop for Stream {
    fn drop(&mut self) {
        let (head, tail) = self.pending.as_mut_slices();
        head.zeroize();
        tail.zeroize();
    }
}

impl Stream {
    /// Starts another independent stream with the same immutable matcher.
    pub fn fresh(&self) -> Self {
        self.matcher.stream()
    }

    pub fn push(&mut self, bytes: &[u8], eof: bool) -> Vec<u8> {
        if self.matcher.0.longest == 0 {
            return bytes.to_vec();
        }
        let mut out = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            let trie = &self.matcher.0;
            self.state = trie.advance(self.state, byte);
            if self.state == 0 && self.held == 0 {
                out.push(byte);
                continue;
            }
            let node = trie.nodes[self.state as usize];
            // A leaf cannot extend. Its longest proper suffix can, or is
            // itself entirely masked. Either way no raw byte is delayed.
            let hold = if node.first == 0 {
                trie.nodes[node.fail as usize].depth
            } else {
                node.depth
            };
            self.held += 1;
            let mut piece = Piece {
                len: 1,
                ..Default::default()
            };
            if node.matched == 0 {
                piece.byte = byte;
            } else {
                piece.masked = true;
                // Merge overlaps, never adjacent matches. Each absorbed
                // piece is popped once, even for chains of nested secrets.
                while piece.len < node.matched {
                    let last = self.pending.back_mut().expect("unresolved prefix");
                    piece.len += last.len;
                    piece.emitted |= last.emitted;
                    last.zeroize();
                    self.pending.pop_back();
                }
            }
            self.pending.push_back(piece);
            self.release(hold, &mut out);
        }
        if eof {
            self.release(0, &mut out);
            self.state = 0;
        }
        out
    }

    fn release(&mut self, hold: u32, out: &mut Vec<u8>) {
        while self.held > hold {
            let first = self.pending.front_mut().expect("pending prefix");
            if !first.masked {
                out.push(first.byte);
            } else if !first.emitted {
                out.extend_from_slice(MASK.as_bytes());
                first.emitted = true;
            }
            let n = first.len.min(self.held - hold);
            first.len -= n;
            self.held -= n;
            if first.len == 0 {
                first.zeroize();
                self.pending.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Deliberately slow, independent oracle. Merge intersecting intervals,
    // keeping two masks when secrets touch but do not overlap.
    fn reference(patterns: &[&[u8]], bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut pos = 0;
        for start in 0..bytes.len() {
            let longest = patterns
                .iter()
                .filter(|p| bytes[start..].starts_with(p))
                .map(|p| p.len())
                .max();
            if let Some(len) = longest {
                if start >= pos {
                    out.extend_from_slice(&bytes[pos..start]);
                    out.extend_from_slice(MASK.as_bytes());
                }
                pos = pos.max(start + len);
            }
        }
        out.extend_from_slice(&bytes[pos..]);
        out
    }

    #[test]
    fn matches_an_independent_oracle_for_nested_adjacent_and_bridged_intervals() {
        let candidates: &[&[u8]] = &[b"a", b"ba", b"aa", b"aba", b"abb", b"bbba"];
        for mask in 0..1 << candidates.len() {
            let patterns: Vec<_> = candidates
                .iter()
                .enumerate()
                .filter_map(|(i, &p)| (mask & (1 << i) != 0).then_some(p))
                .collect();
            let matcher = Matcher::compile(&patterns).expect("bounded");
            let mut stream = matcher.stream();
            for n in 0..256 {
                let input: Vec<_> = (0..8)
                    .map(|i| if (n & (1 << i)) == 0 { b'a' } else { b'b' })
                    .collect();
                let expected = reference(&patterns, &input);
                assert_eq!(matcher.contains(&input), expected != input);
                let longest = |end: usize| {
                    let ending = patterns.iter().filter(|p| input[..end].ends_with(p));
                    let len = ending.map(|p| p.len()).max()?;
                    Some(end - len..end)
                };
                let ends: Vec<_> = (1..=input.len()).filter_map(longest).collect();
                assert_eq!(matcher.find(&input), ends);
                let mut out = Vec::new();
                for byte in &input {
                    out.extend(stream.push(std::slice::from_ref(byte), false));
                }
                out.extend(stream.push(&[], true));
                assert_eq!(out, expected, "patterns={patterns:?} input={input:?}");
                assert_eq!(stream.push(&input, true), expected);
            }
        }
    }

    #[test]
    fn repeated_prefixes_hold_only_the_unresolved_suffix_and_emit_one_mask() {
        let repeated = vec![b'x'; 32_768];
        let mut patterns: Vec<_> = (1..=512).map(|len| &repeated[..len]).collect();
        patterns.push(&repeated);
        let matcher = Matcher::compile(&patterns).expect("bounded");
        assert_eq!(matcher.0.nodes.len(), repeated.len() + 1);
        let mut stream = matcher.stream();
        let mut out = Vec::new();
        for _ in 0..8 {
            out.extend(stream.push(&repeated, false));
            assert!(stream.held < repeated.len() as u32);
            assert_eq!(stream.pending.len(), 1);
        }
        out.extend(stream.push(b"!\n", false));
        assert_eq!(out, b"[REDACTED]!\n");
        assert!(stream.pending.is_empty());
    }
}
