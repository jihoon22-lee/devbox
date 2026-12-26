/** What a window that asks for an approval says of the text below. */
export const visibleTrustNote =
  "보이지 않는 문자, 일반 빈칸이 아닌 빈칸, 줄 끝의 빈칸과 탭은 \u005cuXXXX로, 역슬래시는 \u005c\u005c로 표시합니다. 실행할 원문은 바뀌지 않습니다.";

/** Characters that draw nothing although no Unicode category or property says so: by their names, or drawn. */
const BLANK = String.raw`\u2800\u2D7F\uFFFC\u{1107F}\u{13440}-\u{13442}\u{16FE4}\u{1D159}`;
/**
 * In this order: a backslash, the blanks and tabs a line ends with, controls and what only a font could tell
 * (private and unassigned characters), what draws nothing, and unusual spaces.
 */
const ESCAPED = new RegExp(
  String.raw`\\|(?<![ \t])[ \t]+(?=\n|$)|[^\P{C}\n\t]|[\p{DI}\u2028\u2029${BLANK}]|[^\P{Zs} ]`,
  "gu",
);

/**
 * Display escapes only; approval and execution retain the original preview bytes. Letters that look like
 * others (Cyrillic, Greek, full-width) and tabs inside a line stay as they are.
 */
export function visibleTrustText(value: string): string {
  return value.replace(ESCAPED, (text) =>
    text === "\\"
      ? "\\\\"
      : text
          .split("")
          .map((unit) => `\\u${unit.charCodeAt(0).toString(16).toUpperCase().padStart(4, "0")}`)
          .join(""),
  );
}
