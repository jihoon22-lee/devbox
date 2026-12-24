//! What a note's HTML asks of the sanitizer, counted by the HTML parser itself: html5ever
//! reads the written HTML, the one `ammonia` reads next, into a sink that builds nothing
//! and stops at the first limit. Plain Markdown nests shallow and is counted only when its
//! text is full of what the serializer reads over again.

use crate::render::{MAX_NESTING, OverBudget};
use html5ever::interface::tree_builder::{
    ElementFlags, NodeOrText, QuirksMode, TreeSink, create_element,
};
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
    BufferQueue, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use html5ever::tree_builder::TreeBuilder;
use html5ever::{Attribute, ExpandedName, QualName, local_name, ns};
use pulldown_cmark::{Event, Tag, html};
use std::borrow::{Borrow, Cow};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

/// Elements open at once, the one that holds the innermost text included: each token the
/// parser and the sanitizer read may walk all of them.
const MAX_DEPTH: usize = MAX_NESTING + 1;
/// Elements, comments and text nodes. The parser makes formatting elements again in every
/// cell and paragraph, so this is not bounded by the size of the note.
const MAX_NODES: u64 = 1_000_000;
/// Bytes of attribute names and values over all elements, those made again included: the
/// sanitizer writes each copy out.
const MAX_ATTRIBUTE_BYTES: u64 = 8 * 1024 * 1024;
/// Children the tree walks past to move a node: what comes before an open `<table>` costs
/// as much as its parent already holds.
const MAX_MOVED: u64 = 200_000_000;
/// Attributes set against each other: every formatting element is compared with those
/// open around it, attribute by attribute.
const MAX_COMPARED: u64 = 5_000_000;
/// Bytes the serializer reads over again: from each `&` or non-breaking space it writes, it
/// looks ahead for the next `<` or `>`, over the whole text if there is none.
const MAX_RESCANNED: u64 = 60_000_000_000;
/// The tokenizer sets each attribute of a tag against those before it, unseen until the tag
/// ends: what could separate them is counted while no token comes out, squared per tag.
const MAX_TAG_WORK: u64 = 2_500_000_000;
/// Fed this much at a time, so that the parse stops soon after a limit.
const PIECE: usize = 64;
/// Markdown without raw HTML that nests no deeper than this is well within every limit.
const PLAIN_DEPTH: usize = 32;

/// Whether the HTML written for these events has to be counted.
pub(crate) fn needs_count<'a>(events: impl Iterator<Item = impl Borrow<Event<'a>>>) -> bool {
    let mut depth = 0_usize;
    for event in events {
        match event.borrow() {
            Event::Html(_) | Event::InlineHtml(_) => return true,
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > PLAIN_DEPTH {
            return true;
        }
    }
    false
}

/// What the serializer reads again in `text`, after `waiting` characters that look ahead.
/// The lead byte of U+00A0 stands for all that start with it, `·` among them.
fn rescanned(text: &[u8], waiting: &mut u64, attribute: bool) -> u64 {
    let mut read = 0;
    for &byte in text {
        match byte {
            b'<' | b'>' => *waiting = 0,
            b'"' if attribute => *waiting = 0,
            _ => read += *waiting,
        }
        *waiting += u64::from(matches!(byte, b'&' | 0xc2));
    }
    read
}

/// The HTML of these events, unless sanitizing it would cost more than a note may. What is
/// counted leaves out the data of inlined images: an `<img>` is never made again, the budget
/// for images bounds them, and their `/`s are not attributes.
pub(crate) fn written(events: Vec<Event>, counted: bool) -> Result<String, OverBudget> {
    let mut short = String::new();
    html::push_html(
        &mut short,
        events.iter().map(|event| match event {
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) if dest_url.starts_with("data:") => Event::Start(Tag::Image {
                link_type: *link_type,
                dest_url: "data:".into(),
                title: title.clone(),
                id: id.clone(),
            }),
            other => other.clone(),
        }),
    );
    check(&short, counted)?;
    drop(short);
    let mut full = String::new();
    html::push_html(&mut full, events.into_iter());
    Ok(full)
}

/// [`OverBudget`] when sanitizing `html` would cost more than a note may.
/// `counted` says the Markdown calls for it; plain text full of `&` calls for it too.
pub(crate) fn check(html: &str, counted: bool) -> Result<(), OverBudget> {
    let counted = counted || rescanned(html.as_bytes(), &mut 0, false) > MAX_RESCANNED;
    if counted && count(html).stopped {
        Err(OverBudget)
    } else {
        Ok(())
    }
}

/// Parses `html` as `ammonia` does (`parse_fragment` in a `<div>`), up to the first limit passed.
fn count(html: &str) -> Counts {
    let sink = Counter::new();
    let name = QualName::new(None, ns!(html), local_name!("div"));
    let context = create_element(&sink, name, Vec::new());
    let builder = TreeBuilder::new_for_fragment(sink, context, None, Default::default());
    let options = TokenizerOpts {
        initial_state: Some(builder.tokenizer_state_for_context_elem(false)),
        ..Default::default()
    };
    let watch = Watch {
        builder,
        pending: Cell::new(0),
        tag_work: Cell::new(0),
    };
    let tokenizer = Tokenizer::new(watch, options);
    let input = BufferQueue::default();
    let watch = &tokenizer.sink;
    let mut rest = html;
    while !rest.is_empty() && !watch.over() {
        let mut end = PIECE.min(rest.len());
        while !rest.is_char_boundary(end) {
            end += 1;
        }
        let separators = rest.as_bytes()[..end]
            .iter()
            .filter(|byte| {
                matches!(
                    byte,
                    b' ' | b'\t' | b'\n' | b'\r' | 0xc | b'/' | b'"' | b'\''
                )
            })
            .count();
        watch.pending.set(watch.pending.get() + separators as u64);
        input.push_back(rest[..end].into());
        // The tokenizer pauses at each `</script>` and then goes on.
        while !input.is_empty() {
            let _ = tokenizer.feed(&input);
        }
        rest = &rest[end..];
    }
    // What is held back to the end, as a long `&name` is, has its cost too.
    if !watch.over() {
        tokenizer.end();
    }
    let over = watch.over();
    let mut counts = watch.builder.sink.counts.take();
    counts.stopped = over;
    counts
}

/// Watches the tokens on their way to the tree builder.
struct Watch {
    builder: TreeBuilder<Node, Counter>,
    /// Separators fed since the last token came out.
    pending: Cell<u64>,
    tag_work: Cell<u64>,
}

impl Watch {
    fn over(&self) -> bool {
        let pending = self.pending.get();
        self.tag_work.get() + pending * pending > MAX_TAG_WORK
            || self.builder.sink.counts.borrow().over()
    }
}

impl TokenSink for Watch {
    type Handle = Node;

    fn process_token(&self, token: Token, line: u64) -> TokenSinkResult<Node> {
        if let Token::TagToken(_) = token {
            let pending = self.pending.get();
            self.tag_work.set(self.tag_work.get() + pending * pending);
        }
        // An error can come out in the middle of a tag.
        if !matches!(token, Token::ParseError(_)) {
            self.pending.set(0);
        }
        self.builder.process_token(token, line)
    }

    fn end(&self) {
        self.builder.end();
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.builder
            .adjusted_current_node_present_but_not_in_html_namespace()
    }
}

#[derive(Default)]
struct Counts {
    /// Indexed by node id; the document is node 0.
    places: Vec<Place>,
    /// Which node each list of children belongs to, so that all move at once.
    owners: Vec<usize>,
    /// Attributes added to `<html>` after it was made.
    added: HashSet<QualName>,
    deepest: usize,
    nodes: u64,
    attribute_bytes: u64,
    moved: u64,
    /// The most attributes on one formatting element so far.
    widest: u64,
    compared: u64,
    rescanned: u64,
    /// Times a node was taken out of its place.
    moves: usize,
    /// A limit was passed, the tokenizer's included.
    stopped: bool,
}

struct Place {
    /// The list of children this node is in.
    parent: Option<usize>,
    /// The list of its own children.
    inside: usize,
    /// What [`Counts::above`] last found, and after how many moves.
    above: usize,
    seen: usize,
    children: u64,
    /// Its attributes, if it is a formatting element.
    formatting: Option<u64>,
    /// Text after text joins it instead of making a node.
    text_last: bool,
    /// Characters of the text its children end with that are still looking ahead.
    waiting: u64,
}

impl Counts {
    fn over(&self) -> bool {
        self.deepest > MAX_DEPTH
            || self.nodes > MAX_NODES
            || self.attribute_bytes > MAX_ATTRIBUTE_BYTES
            || self.moved > MAX_MOVED
            || self.compared > MAX_COMPARED
            || self.rescanned > MAX_RESCANNED
    }

    fn add(&mut self, parent: Option<usize>) -> usize {
        let id = self.places.len();
        self.places.push(Place {
            parent,
            inside: self.owners.len(),
            above: 0,
            seen: 0,
            children: 0,
            formatting: None,
            text_last: false,
            waiting: 0,
        });
        self.owners.push(id);
        id
    }

    fn parent(&self, id: usize) -> Option<usize> {
        self.places[id].parent.map(|list| self.owners[list])
    }

    /// Nodes above `id`, the document included, counted no further than the limit. Kept
    /// until something moves.
    fn above(&mut self, id: usize) -> usize {
        if self.places[id].seen != self.moves + 1 {
            let (mut node, mut above) = (id, 0);
            while let Some(parent) = self.parent(node).filter(|_| above <= MAX_DEPTH + 1) {
                node = parent;
                above += 1;
            }
            self.places[id].above = above;
            self.places[id].seen = self.moves + 1;
        }
        self.places[id].above
    }

    /// Puts `child` into `parent`, as the last child or before another.
    fn insert(&mut self, parent: usize, child: &NodeOrText<Node>, last: bool) {
        match child {
            NodeOrText::AppendText(text) => {
                let waiting = &mut self.places[parent].waiting;
                self.rescanned += rescanned(text.as_bytes(), waiting, false);
                if !(last && self.places[parent].text_last) {
                    self.nodes += 1;
                    self.places[parent].children += 1;
                }
                self.places[parent].text_last |= last;
            }
            NodeOrText::AppendNode(node) => {
                self.places[node.id].parent = Some(self.places[parent].inside);
                self.places[parent].children += 1;
                if last {
                    self.places[parent].text_last = false;
                    self.places[parent].waiting = 0;
                }
                // Not counted: the document and the `<html>` element the fragment is parsed into.
                let depth = self.above(parent).saturating_sub(1) + usize::from(parent != 0);
                self.deepest = self.deepest.max(depth);
                if let Some(attributes) = self.places[node.id].formatting {
                    self.widest = self.widest.max(attributes);
                    self.compared += depth as u64 * self.widest;
                }
            }
        }
    }
}

/// The elements the parser lists and opens again.
fn is_formatting(name: &str) -> bool {
    matches!(
        name,
        "a" | "b"
            | "big"
            | "code"
            | "em"
            | "font"
            | "i"
            | "nobr"
            | "s"
            | "small"
            | "strike"
            | "strong"
            | "tt"
            | "u"
    )
}

type Node = Rc<Element>;

struct Element {
    id: usize,
    name: QualName,
    template: Option<Node>,
    integration_point: bool,
}

struct Counter {
    counts: RefCell<Counts>,
    document: Node,
}

/// A node with no name: the document, a comment or the content of a `<template>`.
fn unnamed(id: usize) -> Node {
    Rc::new(Element {
        id,
        name: QualName::new(None, ns!(), local_name!("")),
        template: None,
        integration_point: false,
    })
}

impl Counter {
    fn new() -> Self {
        let mut counts = Counts::default();
        let document = unnamed(counts.add(None));
        Self {
            counts: RefCell::new(counts),
            document,
        }
    }

    fn comment(&self) -> Node {
        let mut counts = self.counts.borrow_mut();
        counts.nodes += 1;
        unnamed(counts.add(None))
    }
}

impl TreeSink for Counter {
    type Handle = Node;
    type Output = ();
    type ElemName<'a> = ExpandedName<'a>;

    fn finish(self) {}
    fn parse_error(&self, _msg: Cow<'static, str>) {}
    fn set_quirks_mode(&self, _mode: QuirksMode) {}
    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_document(&self) -> Node {
        self.document.clone()
    }

    fn elem_name<'a>(&'a self, target: &'a Node) -> ExpandedName<'a> {
        target.name.expanded()
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Node {
        let mut counts = self.counts.borrow_mut();
        counts.nodes += 1;
        counts.rescanned += attrs
            .iter()
            .map(|attr| rescanned(attr.value.as_bytes(), &mut 0, true))
            .sum::<u64>();
        counts.attribute_bytes += attrs
            .iter()
            .map(|attr| (attr.name.local.len() + attr.value.len()) as u64)
            .sum::<u64>();
        let id = counts.add(None);
        if name.ns == ns!(html) && is_formatting(&name.local) {
            counts.places[id].formatting = Some(attrs.len() as u64);
        }
        let template = flags.template.then(|| {
            counts.nodes += 1;
            let list = counts.places[id].inside;
            unnamed(counts.add(Some(list)))
        });
        Rc::new(Element {
            id,
            name,
            template,
            integration_point: flags.mathml_annotation_xml_integration_point,
        })
    }

    fn create_comment(&self, _text: StrTendril) -> Node {
        self.comment()
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> Node {
        self.comment()
    }

    fn append(&self, parent: &Node, child: NodeOrText<Node>) {
        self.counts.borrow_mut().insert(parent.id, &child, true);
    }

    fn append_before_sibling(&self, sibling: &Node, child: NodeOrText<Node>) {
        let mut counts = self.counts.borrow_mut();
        if let Some(parent) = counts.parent(sibling.id) {
            counts.moved += counts.places[parent].children;
            counts.insert(parent, &child, false);
        }
    }

    fn append_based_on_parent_node(&self, element: &Node, prev: &Node, child: NodeOrText<Node>) {
        let parented = self.counts.borrow().places[element.id].parent.is_some();
        if parented {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev, child);
        }
    }

    fn remove_from_parent(&self, target: &Node) {
        let mut counts = self.counts.borrow_mut();
        if let Some(parent) = counts.parent(target.id) {
            counts.moved += counts.places[parent].children;
            counts.places[parent].children -= 1;
            counts.places[parent].text_last = false;
            counts.places[target.id].parent = None;
            counts.moves += 1;
        }
    }

    /// Only ever into an element just made, which has no children of its own.
    fn reparent_children(&self, node: &Node, new_parent: &Node) {
        let counts = &mut *self.counts.borrow_mut();
        let moving = counts.places[node.id].inside;
        let empty = counts.places[new_parent.id].inside;
        counts.owners[moving] = new_parent.id;
        counts.owners[empty] = node.id;
        counts.places[node.id].inside = empty;
        counts.places[new_parent.id].inside = moving;
        counts.moves += 1;
        let children = std::mem::take(&mut counts.places[node.id].children);
        counts.moved += children;
        counts.places[new_parent.id].children = children;
    }

    fn add_attrs_if_missing(&self, _target: &Node, attrs: Vec<Attribute>) {
        let mut counts = self.counts.borrow_mut();
        // `RcDom` gathers the names already there each time.
        counts.moved += (counts.added.len() + attrs.len()) as u64;
        counts.added.extend(attrs.into_iter().map(|attr| attr.name));
    }

    fn get_template_contents(&self, target: &Node) -> Node {
        target.template.clone().unwrap_or_else(|| target.clone())
    }

    fn same_node(&self, x: &Node, y: &Node) -> bool {
        x.id == y.id
    }

    fn is_mathml_annotation_xml_integration_point(&self, target: &Node) -> bool {
        target.integration_point
    }
}
