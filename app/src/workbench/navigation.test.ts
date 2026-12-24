/** The product sources, by path. */
const sources = Object.entries(
  import.meta.glob<string>("../**/*.{ts,tsx}", { query: "?raw", import: "default", eager: true }),
).filter(([path]) => !/\.test\.|\/test-|\/gen\//.test(path));
const having = (pattern: RegExp) =>
  sources
    .filter(([, text]) => pattern.test(text))
    .map(([path]) => path)
    .sort();

test("only the history and the separate windows move the router, and no section waits to move", () => {
  expect(sources.length).toBeGreaterThan(100);
  expect(having(/\buseNavigate\b|\brouter\.navigate\(/)).toEqual([
    "../features/notes/PopoutNote.tsx",
    "../features/source/PopoutCode.tsx",
    "./history.ts",
  ]);
  expect(having(/\bMOVED\b|\bhomeOf\b/)).toEqual([]);
});
