import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { bracketMatching, indentOnInput } from "@codemirror/language";
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search";
import { Annotation, Compartment, EditorState, Transaction } from "@codemirror/state";
import { drawSelection, EditorView, keymap, lineNumbers } from "@codemirror/view";
import { type RefCallback, useLayoutEffect, useRef } from "react";
import { loadLanguage } from "./languages";
import { codePhrases } from "./phrases";
import { codeTheme } from "./theme";

export interface CodeViewProps {
  value: string;
  language?: string;
  onSelectLines?: (range?: {
    from: number;
    to: number;
    text: string;
    startColumn?: number;
    endColumn?: number;
  }) => void;
  exactSelection?: boolean;
  readOnly?: boolean;
  onChange?: (text: string) => void;
  ariaLabel: string;
  /** Given the editor's scrolling element, so that a read-only screen can keep its place. */
  scrollRef?: RefCallback<HTMLElement>;
  /** Chooses that line and shows it in the middle, once for each version. */
  reveal?: { line: number; version: number };
}

const externalValue = Annotation.define<boolean>();

function editability(readOnly: boolean) {
  return [EditorState.readOnly.of(readOnly), EditorView.editable.of(!readOnly)];
}

function attributes(ariaLabel: string, readOnly: boolean) {
  return EditorView.contentAttributes.of({
    role: "textbox",
    "aria-label": ariaLabel,
    "aria-multiline": "true",
    "aria-readonly": String(readOnly),
    tabindex: "0",
  });
}

export function CodeView({
  value,
  language,
  readOnly = false,
  onChange,
  onSelectLines,
  exactSelection,
  ariaLabel,
  scrollRef,
  reveal,
}: CodeViewProps) {
  const host = useRef<HTMLDivElement>(null);
  const initial = useRef({ value, readOnly, ariaLabel });
  const change = useRef(onChange);
  const exact = useRef(exactSelection);
  exact.current = exactSelection;
  const select = useRef(onSelectLines);
  select.current = onSelectLines;
  const editor = useRef<{
    view: EditorView;
    syntax: Compartment;
    editing: Compartment;
    accessibility: Compartment;
  } | null>(null);

  useLayoutEffect(() => {
    change.current = onChange;
  }, [onChange]);

  useLayoutEffect(() => {
    if (!host.current) return;
    const syntax = new Compartment();
    const editing = new Compartment();
    const accessibility = new Compartment();
    const view = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: initial.current.value,
        extensions: [
          codeTheme,
          codePhrases,
          lineNumbers(),
          drawSelection(),
          history(),
          indentOnInput(),
          bracketMatching(),
          highlightSelectionMatches(),
          keymap.of([...defaultKeymap, ...historyKeymap, ...searchKeymap]),
          syntax.of([]),
          editing.of(editability(initial.current.readOnly)),
          accessibility.of(attributes(initial.current.ariaLabel, initial.current.readOnly)),
          EditorView.updateListener.of((update) => {
            if (select.current && (update.selectionSet || update.docChanged)) {
              const { doc, selection } = update.state;
              const { from, to, empty } = selection.main;
              if (empty || selection.ranges.length !== 1 || update.docChanged) select.current();
              else {
                const first = doc.lineAt(from),
                  last = doc.lineAt(to - 1);
                select.current({
                  from: first.number,
                  to: last.number,
                  ...(exact.current
                    ? {
                        text: doc.sliceString(from, to),
                        startColumn: from - first.from,
                        endColumn: to - last.from,
                      }
                    : { text: doc.sliceString(first.from, last.to) }),
                });
              }
            }
            if (
              update.transactions.some(
                (transaction) => transaction.docChanged && !transaction.annotation(externalValue),
              )
            ) {
              change.current?.(update.state.doc.toString());
            }
          }),
        ],
      }),
    });
    editor.current = { view, syntax, editing, accessibility };
    return () => {
      editor.current = null;
      view.destroy();
    };
  }, []);

  // Declared after the one that makes the editor, which therefore exists.
  useLayoutEffect(() => {
    const node = editor.current?.view.scrollDOM;
    if (!node) return;
    const cleanup = scrollRef?.(node);
    return typeof cleanup === "function" ? cleanup : undefined;
  }, [scrollRef]);

  useLayoutEffect(() => {
    const current = editor.current;
    if (!current) return;
    const { view, editing, accessibility } = current;
    view.dispatch({
      effects: [editing.reconfigure(editability(readOnly)), accessibility.reconfigure(attributes(ariaLabel, readOnly))],
      changes: value === view.state.doc.toString() ? undefined : { from: 0, to: view.state.doc.length, insert: value },
      annotations: [externalValue.of(true), Transaction.addToHistory.of(false)],
    });
  }, [value, readOnly, ariaLabel]);

  useLayoutEffect(() => {
    const current = editor.current;
    if (!current) return;
    const { view, syntax } = current;
    let cancelled = false;
    view.dispatch({ effects: syntax.reconfigure([]) });
    if (language) {
      void loadLanguage(language).then(
        (support) => {
          if (!cancelled) view.dispatch({ effects: syntax.reconfigure(support ?? []) });
        },
        () => {
          // A missing parser chunk must not prevent viewing or editing the text.
        },
      );
    }
    return () => {
      cancelled = true;
    };
  }, [language]);

  const wanted = reveal?.line;
  // biome-ignore lint/correctness/useExhaustiveDependencies: The same line can be asked for again.
  useLayoutEffect(() => {
    const view = editor.current?.view;
    if (!view || wanted === undefined) return;
    const { doc } = view.state;
    const line = doc.line(Math.min(Math.max(wanted, 1), doc.lines));
    view.dispatch({
      selection: { anchor: line.from, head: line.to },
      effects: EditorView.scrollIntoView(line.from, { y: "center" }),
    });
  }, [wanted, reveal?.version]);

  return <div ref={host} />;
}
