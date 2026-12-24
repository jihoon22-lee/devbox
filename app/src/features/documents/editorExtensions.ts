import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { markdown } from "@codemirror/lang-markdown";
import { bracketMatching, indentOnInput, type LanguageSupport } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search";
import { Annotation, Compartment, EditorState, type Extension, Prec } from "@codemirror/state";
import { drawSelection, EditorView, keymap, lineNumbers } from "@codemirror/view";
import { loadLanguage } from "../../ui/code/languages";
import { codePhrases } from "../../ui/code/phrases";
import { codeColors, codeLook, codeTheme } from "../../ui/code/theme";
import { watchComposition } from "./composition";
import { layerSlot } from "./editorLayer";
import { fullText, outsideText } from "./outsideText";

/** Marks text the store applied (external reload, restore, [disk]); it is not a user edit. */
export const fromStore = Annotation.define<boolean>();
export const languageSlot = new Compartment();
export const editingSlot = new Compartment();

export function editing(readOnly: boolean, label: string): Extension {
  return [
    EditorState.readOnly.of(readOnly),
    EditorView.editable.of(!readOnly),
    EditorView.contentAttributes.of({
      role: "textbox",
      "aria-label": label,
      "aria-multiline": "true",
      "aria-readonly": String(readOnly),
      tabindex: "0",
    }),
  ];
}

export interface DocumentHandlers {
  /** Called with the full text after a user change in the active document, what is held from outside included. */
  edit(text: string): void;
  save(): void;
}

/** Everything a document state needs; one set per `EditorState` so each document keeps its own history. */
export function documentExtensions(handlers: DocumentHandlers, readOnly: boolean, label: string): Extension[] {
  return [
    Prec.highest(keymap.of([{ key: "Mod-s", preventDefault: true, run: () => (handlers.save(), true) }])),
    codeLook,
    layerSlot.of(codeColors),
    codePhrases,
    lineNumbers(),
    drawSelection(),
    history(),
    indentOnInput(),
    bracketMatching(),
    closeBrackets(),
    highlightSelectionMatches(),
    keymap.of([...closeBracketsKeymap, ...defaultKeymap, ...historyKeymap, ...searchKeymap]),
    EditorView.lineWrapping,
    languageSlot.of([]),
    editingSlot.of(editing(readOnly, label)),
    watchComposition,
    outsideText,
    EditorView.updateListener.of((update) => {
      if (update.transactions.some((tr) => tr.docChanged && !tr.annotation(fromStore)))
        handlers.edit(fullText(update.state));
    }),
  ];
}

/** An empty, read-only state shown while a document is loading. */
export function placeholderState(label: string): EditorState {
  return EditorState.create({ extensions: [codeTheme, editingSlot.of(editing(true, label))] });
}

/** Notes use Markdown with fenced code highlighting; other documents load their parser on demand. */
export async function languageFor(
  language: string | undefined,
  kind: "note" | "code",
): Promise<LanguageSupport | null> {
  if (!language && kind === "note") return markdown({ codeLanguages: languages });
  return language ? loadLanguage(language) : null;
}
