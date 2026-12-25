import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const ui = join(here, "../../../ui");
/** The files of `folder`, by their path. Read from the disk: Vitest gives CSS as an empty text. */
const files = (folder: string, name: RegExp, deep = false) =>
  readdirSync(folder, { recursive: deep, encoding: "utf8" })
    .filter((path) => name.test(path) && !/\.test\.tsx?$/.test(path))
    .map((path) => [path, readFileSync(join(folder, path), "utf8")] as const);

test("nothing_moves_by_itself", () => {
  const read = [...files(here, /\.(css|tsx?)$/, true), ...files(ui, /^ChoiceMenu\./)];
  const styles = read.filter(([path]) => path.endsWith(".css"));
  expect(styles.map(([path]) => path)).toEqual(
    expect.arrayContaining(["Chat.module.css", "markdown/Markdown.module.css", "ChoiceMenu.module.css"]),
  );
  for (const [path, text] of styles) expect(text, path).not.toMatch(/@keyframes|\b(animation|transition)\b/);
  const code = read.filter(([path]) => !path.endsWith(".css"));
  expect(code.length).toBeGreaterThan(50);
  for (const [path, text] of code) {
    expect(text, path).not.toMatch(/["'`]smooth["'`]|\.animate\(/);
    // The styles that CodeMirror gets from us.
    expect(text, path).not.toMatch(/@keyframes|\b(animation|transition)[A-Za-z]*["']?:/);
  }
});
