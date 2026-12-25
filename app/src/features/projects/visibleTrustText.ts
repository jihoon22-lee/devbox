/** What the window says of the text below. */
export const visibleTrustNote =
  "방향 제어 문자 등 보이지 않는 제어 문자는 \u005cuXXXX로, 역슬래시는 \u005c\u005c로 표시합니다. 실행할 원문은 바뀌지 않습니다.";

/**
 * Display escapes only; approval and execution retain the original preview bytes. Escaped is what cannot be
 * seen or passes for something else: controls, characters that draw nothing, and every space but the usual.
 */
export function visibleTrustText(value: string): string {
  return value.replace(/\\|[\p{Cc}\p{Cf}\p{DI}\u2028\u2029]|[^\P{Zs} ]/gu, (char) => {
    if (char === "\n" || char === "\t") return char;
    if (char === "\\") return "\\\\";
    return char
      .split("")
      .map((unit) => `\\u${unit.charCodeAt(0).toString(16).toUpperCase().padStart(4, "0")}`)
      .join("");
  });
}
