import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { bracketMatching, indentOnInput, type LanguageSupport } from "@codemirror/language";
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search";
import { Annotation, Compartment, EditorState, type Extension, Prec } from "@codemirror/state";
import { drawSelection, EditorView, keymap, lineNumbers } from "@codemirror/view";
import { loadLanguage } from "../../ui/code/languages";
import { codePhrases } from "../../ui/code/phrases";
import { codeColors, codeLook, codeTheme } from "../../ui/code/theme";
import { watchComposition } from "./composition";
import { type EditorSnapshot, LARGE_NOTE_LENGTH } from "./documentText";
import { layerSlot } from "./editorLayer";
import { editedSnapshot, editedText, forgetText } from "./editorText";
import { fullText, heldChanges, outsideText } from "./outsideText";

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
  /** Publish an ordinary large note edit before a string is needed. */
  editLarge?(snapshot: EditorSnapshot): void;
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
      const { transactions, state } = update;
      if (!transactions.some((tr) => tr.docChanged)) return;
      // Outside changes can be held during composition or applied in the same batch as a user edit.
      // The visible positions alone do not describe what the store must save in either case.
      if (transactions.some((tr) => tr.annotation(fromStore) || heldChanges(tr.startState) || heldChanges(tr.state))) {
        forgetText(state);
        if (transactions.some((tr) => tr.docChanged && !tr.annotation(fromStore))) handlers.edit(fullText(state));
        return;
      }
      if (handlers.editLarge && state.doc.length >= LARGE_NOTE_LENGTH) handlers.editLarge(editedSnapshot(update));
      else handlers.edit(editedText(update));
    }),
  ];
}

/** An empty, read-only state shown while a document is loading. */
export function placeholderState(label: string): EditorState {
  return EditorState.create({ extensions: [codeTheme, editingSlot.of(editing(true, label))] });
}

/** The parser a language name or file name asks for, loaded on demand. */
export async function languageFor(language: string | undefined): Promise<LanguageSupport | null> {
  return language ? loadLanguage(language) : null;
}
