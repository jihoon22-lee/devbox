import type { EditorState, Facet } from "@codemirror/state";

/** The editor supplies CodeMirror on first use. Only the facet key is shared across documents. */
export function editorOperation<T>() {
  let key: Facet<T, T | undefined> | undefined;
  return {
    install(facet: typeof Facet, value: T) {
      key ??= facet.define<T, T | undefined>({ static: true, combine: (values) => values[0] });
      return key.of(value);
    },
    get(state?: EditorState) {
      return key && state?.facet(key);
    },
  };
}
