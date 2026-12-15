import { LanguageDescription } from "@codemirror/language";
import { languages } from "@codemirror/language-data";

const INTERPRETERS: Record<string, string> = {
  bash: "shell",
  sh: "shell",
  zsh: "shell",
  fish: "shell",
  python: "python",
  python2: "python",
  python3: "python",
  node: "javascript",
  nodejs: "javascript",
  deno: "typescript",
  ruby: "ruby",
  perl: "perl",
  php: "php",
};

/** File names have priority over a shebang; parsers are still loaded by EditorHost lazily. */
export function detectLanguage(path: string, text: string): string | undefined {
  const match = LanguageDescription.matchFilename(languages, path);
  if (match) return match.name.toLowerCase();
  const first = text.slice(0, 512).split(/\r?\n/, 1)[0] ?? "";
  if (!first.startsWith("#!")) return;
  const words = first.slice(2).trim().split(/\s+/);
  let interpreter = words.shift()?.split("/").at(-1);
  if (interpreter === "env") interpreter = words.find((word) => !word.startsWith("-") && !word.includes("="));
  return interpreter ? INTERPRETERS[interpreter] : undefined;
}

export function detectIndent(text: string): string {
  let tabs = 0;
  const widths = new Map<number, number>();
  let start = 0;
  for (let row = 0; row < 500 && start < text.length; row++) {
    const first = text[start];
    if (first === " " || first === "\t") {
      let end = start + 1;
      while (text[end] === first && (first === "\t" || end - start < 8)) end++;
      if (/\S/.test(text.charAt(end))) {
        const width = end - start;
        if (first === "\t") tabs++;
        else widths.set(width, (widths.get(width) ?? 0) + 1);
      }
    }
    const next = text.indexOf("\n", start);
    if (next < 0) break;
    start = next + 1;
  }
  const candidates = [...widths].sort((a, b) => b[1] - a[1] || a[0] - b[0]);
  if (tabs > (candidates[0]?.[1] ?? 0)) return "\t";
  return " ".repeat(candidates[0]?.[0] ?? 2);
}
