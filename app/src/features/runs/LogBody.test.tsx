import { fireEvent, render, screen } from "@testing-library/react";
import { LogBody } from "./LogBody";
import { logLocations } from "./logLocations";

const source = { kind: "run" as const, runId: "r" };
const line = { src: source, ts: "2026-10-20T00:00:00Z", stream: "stderr" as const, text: "" };

test("a maximal path-like token with no location does not stall the renderer", () => {
  const text = "a".repeat(32_768);
  // Three independent samples exclude DOM setup. This broad guard catches
  // a return to quadratic scanning, with the 5ms target measured separately.
  const timings = Array.from({ length: 3 }, () => {
    const start = performance.now();
    const found = [...logLocations(text)];
    const elapsed = performance.now() - start;
    expect(found).toEqual([]);
    return elapsed;
  });
  expect(timings.sort((a, b) => a - b)[1]).toBeLessThan(100);
  const { container } = render(<LogBody line={{ ...line, text }} onOpenLocation={vi.fn()} />);
  expect(container.textContent).toContain(text);
  expect(screen.queryByRole("button")).toBeNull();
});

test("keeps Unicode offsets for adjacent diagnostics and ignores ports and unsafe numbers", () => {
  const open = vi.fn();
  const text =
    "🛠️ [src/앱.ts:7:9] https://localhost:8080 foo:0 a:9007199254740992 " +
    "(C:/src/🚀.ts:8) '테스트 폴더/안 내.ts':12 b:2:9007199254740999";
  render(<LogBody line={{ ...line, text }} onOpenLocation={open} />);
  const links = screen.getAllByRole("button");
  expect(links.map((button) => button.textContent)).toEqual([
    "src/앱.ts:7:9",
    "C:/src/🚀.ts:8",
    "'테스트 폴더/안 내.ts':12",
  ]);
  for (const link of links) fireEvent.click(link);
  expect(open.mock.calls.map(([location]) => location)).toEqual([
    { source, path: "src/앱.ts", line: 7, column: 9 },
    { source, path: "C:/src/🚀.ts", line: 8 },
    { source, path: "테스트 폴더/안 내.ts", line: 12 },
  ]);
});

test("never creates a link to a row number cut off by the display limit", () => {
  const text = " ".repeat(32_768 - "file.ts:1".length) + "file.ts:123";
  render(<LogBody line={{ ...line, text }} onOpenLocation={vi.fn()} />);
  expect(screen.queryByRole("button")).toBeNull();
  expect(screen.getByText(/표시 길이 제한/)).toBeVisible();
});

test.each(["file.ts:1", "file.ts:12:", "file.ts:12:3"])(
  "does not link the final coordinate cut off by the daemon (%s)",
  (suffix) => {
    const prefix = "safe.ts:4 " + "한".repeat(21_830);
    const text = `${prefix} ${suffix} [log line truncated]`;
    const { container } = render(<LogBody line={{ ...line, text }} onOpenLocation={vi.fn()} />);
    expect(screen.getAllByRole("button").map((link) => link.textContent)).toEqual(["safe.ts:4"]);
    expect(container).toHaveTextContent("[log line truncated]");
  },
);

test("the display cap can also fall inside the daemon's truncation marker", () => {
  const text = " ".repeat(32_768 - "file.ts:2 [log".length) + "file.ts:2 [log line truncated]";
  render(<LogBody line={{ ...line, text }} onOpenLocation={vi.fn()} />);
  expect(screen.queryByRole("button")).toBeNull();
});

test("only produces valid RPC coordinates and keeps finding links after URL authorities", () => {
  const text = 'x://host:80 "https://service":44 src/a:4294967296 b:3:4294967296 src/c.rs:4294967295:1';
  render(<LogBody line={{ ...line, text }} onOpenLocation={vi.fn()} />);
  expect(screen.getAllByRole("button").map((item) => item.textContent)).toEqual(["src/c.rs:4294967295:1"]);
});

test("links an assigned drive path without treating the trailing letter of a URL scheme as a drive", () => {
  const text = "url=https://local:8443 file=C:\\src\\app.ts:12:3";
  const open = vi.fn();
  render(<LogBody line={{ ...line, text }} onOpenLocation={open} />);
  fireEvent.click(screen.getByRole("button"));
  expect(open).toHaveBeenCalledWith({ path: "C:\\src\\app.ts", line: 12, column: 3, source });
});

test("links file locations across ANSI spans while retaining their styles", () => {
  const open = vi.fn();
  render(<LogBody line={{ ...line, text: "\x1b[36msrc/app.ts\x1b[0m:12:3 error" }} onOpenLocation={open} />);
  const link = screen.getByRole("button", { name: "src/app.ts:12:3" });
  expect(screen.getByText("src/app.ts").style.color).toBe("var(--log-ansi-cyan)");
  fireEvent.click(link);
  expect(open).toHaveBeenCalledWith({ path: "src/app.ts", line: 12, column: 3, source });
});

test.each<[string, string, number, number | undefined]>([
  ["src/한글.ts:42", "src/한글.ts", 42, undefined],
  ['"src/한 글.ts":12:3', "src/한 글.ts", 12, 3],
  ["'src/hello world.ts':7", "src/hello world.ts", 7, undefined],
  ["C:\\개발\\app.ts:8:2", "C:\\개발\\app.ts", 8, 2],
])("links Unicode and quoted filenames: %s", (text, path, row, column) => {
  const open = vi.fn();
  render(<LogBody line={{ ...line, text }} onOpenLocation={open} />);
  fireEvent.click(screen.getByRole("button", { name: text }));
  expect(open).toHaveBeenCalledWith({ path, line: row, ...(column === undefined ? {} : { column }), source });
});

test("disabling ANSI colours preserves emphasis, diagnostic links and the log timestamp's timezone", () => {
  const open = vi.fn();
  render(<LogBody colors={false} line={{ ...line, text: "\x1b[1;4;31;47msrc/a.ts:2\x1b[0m" }} onOpenLocation={open} />);
  const span = screen.getByText("src/a.ts:2");
  expect(span.style.color).toBe("");
  expect(span.style.backgroundColor).toBe("");
  expect(span.style.fontWeight).toBe("bold");
  expect(span.style.textDecoration).toBe("underline");
  expect(screen.getByTitle(line.ts)).toHaveTextContent("UTC");
  fireEvent.click(screen.getByRole("button", { name: "src/a.ts:2" }));
  expect(open).toHaveBeenCalled();
});
