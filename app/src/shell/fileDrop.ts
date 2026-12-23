// The app windows run without Tauri's file-drop handler, so that HTML drags work on Windows. The WebView
// then receives files from outside, and opens a dropped one in place of the app unless a page refuses it.

const EVENTS = ["dragenter", "dragover", "drop"] as const;
// Where a dropped link is inserted as text. Everywhere else the WebView would follow it.
const TEXT_ENTRY = 'textarea, input, [contenteditable]:not([contenteditable="false"])';
// The other inputs (checkbox, range, ...) take no text. An input without a known type reads as "text".
const TEXT_INPUTS = new Set(["text", "search", "url", "tel", "email", "password", "number"]);

function takesText(element: Element | null | undefined) {
  const entry = element?.closest(TEXT_ENTRY);
  if (!entry) return false;
  // A read-only or disabled control inserts nothing either. `:disabled` includes a disabled fieldset.
  if (entry.matches(":disabled") || (entry as HTMLInputElement).readOnly) return false;
  return entry.tagName !== "INPUT" || TEXT_INPUTS.has((entry as HTMLInputElement).type);
}

/** 밖에서 끌어온 파일과 링크를 이 창이 열지 않게 한다. `data-file-drop`이 있는 요소 안은 그 화면에 맡긴다(PR10이 쓴다). */
export function refuseFileDrops(target: Window): () => void {
  const refuse = (event: DragEvent) => {
    const data = event.dataTransfer;
    if (!data) return;
    const files = data.types.includes("Files");
    if (!files && !data.types.includes("text/uri-list")) return;
    const node = event.target as Node;
    const element = "closest" in node ? (node as Element) : node.parentElement;
    if (element?.closest("[data-file-drop]")) return;
    if (!files && takesText(element)) return;
    event.preventDefault();
    event.stopPropagation();
    data.dropEffect = "none";
  };
  for (const name of EVENTS) target.addEventListener(name, refuse, true);
  return () => {
    for (const name of EVENTS) target.removeEventListener(name, refuse, true);
  };
}
