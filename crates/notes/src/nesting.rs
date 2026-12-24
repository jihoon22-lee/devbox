//! What a note's HTML makes the sanitizer build and how deep, counted by the HTML parser
//! itself: html5ever reads the written HTML, the one `ammonia` reads next, into a sink that
//! builds nothing. Whatever else a note can cost, [`Until`] bounds.

use crate::pace::{PIECE, Until, pieces};
use crate::render::{MAX_NESTING, OverBudget};
use html5ever::interface::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, ExpandedName, Parser, QualName, driver, local_name, ns};
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

/// Elements open at once, the one that holds the innermost text included. Never counted
/// too few; too many for some of what the parser has moved about.
const MAX_DEPTH: usize = MAX_NESTING + 1;
/// What is built, each element, text and comment with its weight below. The parser makes
/// formatting elements again in every cell and paragraph, so the size of the note does not
/// bound this; the memory of the whole rendering goes with it.
const MAX_BUILT: usize = 135 * 1024 * 1024;
const ELEMENT: usize = 200;
const ATTRIBUTE: usize = 40;
/// A run of text, which mostly joins the one before it.
const TEXT: usize = 64;

/// [`OverBudget`] when `html` nests too deep, would have too much built, or `until` passes
/// while it is read.
pub(crate) fn check(html: &str, until: Until) -> Result<(), OverBudget> {
    let mut parser = parser();
    for piece in pieces(html, PIECE) {
        until.check()?;
        parser.process(piece.into());
        let sink = &parser.tokenizer.sink.sink;
        if sink.deepest.get() > MAX_DEPTH || sink.built.get() > MAX_BUILT {
            return Err(OverBudget);
        }
    }
    Ok(())
}

/// As `ammonia` parses: a fragment in a `<div>`.
fn parser() -> Parser<Sink> {
    let name = QualName::new(None, ns!(html), local_name!("div"));
    driver::parse_fragment(Sink::default(), Default::default(), name, Vec::new(), false)
}

type Node = Rc<Element>;

struct Element {
    name: QualName,
    /// Below the document; 0 until placed. A move takes an element higher up, never deeper,
    /// so for what it holds, which is not counted again, this is an upper bound.
    depth: Cell<usize>,
    template: Option<Node>,
    integration_point: bool,
}

fn node(name: QualName, template: Option<Node>, integration_point: bool) -> Node {
    Rc::new(Element {
        name,
        depth: Cell::new(0),
        template,
        integration_point,
    })
}

/// A node with no name: the document, a comment or the content of a `<template>`.
fn unnamed() -> Node {
    node(QualName::new(None, ns!(), local_name!("")), None, false)
}

struct Sink {
    document: Node,
    deepest: Cell<usize>,
    built: Cell<usize>,
}

impl Default for Sink {
    fn default() -> Self {
        Self {
            document: unnamed(),
            deepest: Cell::new(0),
            built: Cell::new(0),
        }
    }
}

impl Sink {
    fn build(&self, bytes: usize) {
        self.built.set(self.built.get().saturating_add(bytes));
    }

    fn put(&self, depth: usize, child: &NodeOrText<Node>) {
        match child {
            NodeOrText::AppendNode(node) => {
                node.depth.set(depth);
                if let Some(content) = &node.template {
                    content.depth.set(depth);
                }
                // The `<html>` element the fragment is parsed into is not counted.
                self.deepest
                    .set(self.deepest.get().max(depth.saturating_sub(1)));
            }
            NodeOrText::AppendText(text) => self.build(TEXT + text.len()),
        }
    }

    fn attributes(&self, attributes: &[Attribute]) {
        for attribute in attributes {
            self.build(ATTRIBUTE + attribute.name.local.len() + attribute.value.len());
        }
    }
}

impl TreeSink for Sink {
    type Handle = Node;
    type Output = ();
    type ElemName<'a> = ExpandedName<'a>;

    fn finish(self) {}
    fn parse_error(&self, _: Cow<'static, str>) {}
    fn set_quirks_mode(&self, _: QuirksMode) {}
    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_document(&self) -> Node {
        self.document.clone()
    }

    fn elem_name<'a>(&'a self, target: &'a Node) -> ExpandedName<'a> {
        target.name.expanded()
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Node {
        self.build(ELEMENT);
        self.attributes(&attrs);
        node(
            name,
            flags.template.then(unnamed),
            flags.mathml_annotation_xml_integration_point,
        )
    }

    fn create_comment(&self, text: StrTendril) -> Node {
        self.build(ELEMENT + text.len());
        unnamed()
    }

    fn create_pi(&self, _: StrTendril, data: StrTendril) -> Node {
        self.create_comment(data)
    }

    fn append(&self, parent: &Node, child: NodeOrText<Node>) {
        // An element that moves gets its new parents before those are placed themselves.
        if let NodeOrText::AppendNode(node) = &child
            && parent.depth.get() == 0
        {
            parent.depth.set(node.depth.get().saturating_sub(1));
        }
        self.put(parent.depth.get() + 1, &child);
    }

    fn append_before_sibling(&self, sibling: &Node, child: NodeOrText<Node>) {
        self.put(sibling.depth.get(), &child);
    }

    fn append_based_on_parent_node(&self, element: &Node, prev: &Node, child: NodeOrText<Node>) {
        if element.depth.get() > 0 {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev, child);
        }
    }

    /// Only to be put elsewhere right after, for which the depth it had is needed.
    fn remove_from_parent(&self, _: &Node) {}

    fn reparent_children(&self, _: &Node, _: &Node) {}

    fn add_attrs_if_missing(&self, _: &Node, attrs: Vec<Attribute>) {
        self.attributes(&attrs);
    }

    fn get_template_contents(&self, target: &Node) -> Node {
        target.template.clone().unwrap_or_else(|| target.clone())
    }

    fn same_node(&self, x: &Node, y: &Node) -> bool {
        Rc::ptr_eq(x, y)
    }

    fn is_mathml_annotation_xml_integration_point(&self, target: &Node) -> bool {
        target.integration_point
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(html: &str) -> usize {
        let mut parser = parser();
        parser.process(html.into());
        parser.tokenizer.sink.sink.deepest.get()
    }

    /// How deep the sanitizer's own tree of `html` is, read from what it writes of it: it
    /// keeps every element here, and each is one that is closed.
    fn built(html: &str) -> usize {
        let mut builder = ammonia::Builder::default();
        let written = builder.add_tags(["form"]).clean(html).to_string();
        let (mut depth, mut deepest) = (0_usize, 0);
        for tag in written.split('<').skip(1) {
            if tag.starts_with('/') {
                depth -= 1;
            } else {
                depth += 1;
                deepest = deepest.max(depth);
            }
        }
        deepest
    }

    #[test]
    fn elements_the_parser_moves_are_never_counted_too_high_up() {
        for (unit, deep) in [
            ("<a><b><div></a>", 61),
            ("<b><i><u><div></b>", 91),
            ("<a><b><i><u><s><div></a>", 121),
            ("<u><h1><h1><a>", 61),
            ("<i><p><b><div></i></p>", 61),
            ("<b><i><code><em><u><div><p></b></i>", 47),
            ("<table><b><i><div></b>", 6),
            // What is moved again and again does not go deeper by it.
            ("<form><a></form>", 2),
            ("<b><p></b>", 2),
        ] {
            assert_eq!(built(&unit.repeat(30)), deep, "{unit}");
            for times in [1, 2, 30] {
                let html = unit.repeat(times);
                let (counted, built) = (counted(&html), built(&html));
                assert!(
                    (built..=2 * built).contains(&counted),
                    "{unit} x{times}: {counted} of {built}"
                );
            }
        }
    }
}
