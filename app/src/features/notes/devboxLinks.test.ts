import { beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { useToasts } from "../../ui";
import { watchInput } from "../../workbench/input";
import { openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { type DevboxLink, devboxLinkText, openDevboxLink, readDevboxLink } from "./devboxLinks";
import { NotesWire } from "./test-wire";

let wire: NotesWire;
const open = vi.fn();
const LINKS: DevboxLink[] = [
  { kind: "task", id: "abc123" },
  { kind: "run", id: "0a" },
  { kind: "project", id: "p9" },
];
const titles = () => useToasts.getState().items.map(({ title }) => title);
const toast = () => titles().at(-1);

beforeEach(async () => {
  wire = new NotesWire();
  wire.handlers["agents.get"] = () => ({ id: "abc123" });
  wire.handlers["runtime.get"] = () => ({});
  wire.handlers["projects.list"] = () => ({ rev: "1", items: [{ id: "other" }, { id: "p9" }] });
  open.mockClear();
  useToasts.setState({ items: [] });
  wire.client.start();
  await vi.waitFor(() => expect(wire.client.state).toBe("ready"));
});

test("the links are the daemon's: three kinds, small letters and digits, up to 64", () => {
  expect(["devbox:task/abc123", "devbox:run/0a", "devbox:project/p9"].map(readDevboxLink)).toEqual(LINKS);
  expect(readDevboxLink(`devbox:run/${"a".repeat(64)}`)).not.toBeNull();
  for (const href of [
    "devbox:open/x",
    "devbox:Task/a",
    "devbox:task/A",
    "devbox:task/a/b",
    "devbox:task/a?x=1",
    "devbox:task/a#y",
    `devbox:run/${"a".repeat(65)}`,
    "devbox:run/",
    " devbox:run/a",
    "devbox:run/a\n",
    "https://example.invalid/devbox:run/a",
  ])
    expect(readDevboxLink(href), href).toBeNull();
});

test("the text of a link is the daemon's: its name on one line, escaped, up to 200 letters", () => {
  // As `devbox_link` in crates/notes/src/insert_text.rs.
  expect(devboxLinkText({ kind: "project", id: "p1" }, `${"가".repeat(199)}[tail`)).toBe(
    `[${"가".repeat(199)}\\[](devbox:project/p1)`,
  );
  expect(devboxLinkText({ kind: "task", id: "t1" }, "a\nb")).toBe("[a b](devbox:task/t1)");
  expect(devboxLinkText({ kind: "run", id: "r1" }, "a\\ `b` [c](d) <e>\r\n\tf")).toBe(
    "[a\\\\ \\`b\\` \\[c\\](d) \\<e> f](devbox:run/r1)",
  );
  expect(devboxLinkText({ kind: "task", id: "t2" }, "a](https://x) [b")).toBe("[a\\](https://x) \\[b](devbox:task/t2)");
});

test("what is there opens: the task, the run and the Git tool of the project", async () => {
  for (const link of LINKS) await openDevboxLink(wire.client, link, open);
  expect(open.mock.calls).toEqual([
    [{ kind: "agent", id: "abc123" }],
    [{ kind: "run", id: "0a" }],
    [{ kind: "source", projectId: "p9" }],
  ]);
  expect(wire.requests("agents.get")).toEqual([{ id: "abc123" }]);
  expect(wire.requests("runtime.get")).toEqual([{ runId: "0a" }]);
  expect(titles()).toEqual([]);
});

test("what is gone is said, and nothing opens", async () => {
  wire.handlers["agents.get"] = () => {
    throw new RpcError("agents.not_found", { id: "abc123" });
  };
  wire.handlers["runtime.get"] = () => {
    throw new RpcError("runtime.run_not_found", { id: "0a" });
  };
  wire.handlers["projects.list"] = () => ({ rev: "1", items: [{ id: "other" }] });
  const said = [];
  for (const link of LINKS) {
    await openDevboxLink(wire.client, link, open);
    said.push(toast());
  }
  expect(said).toEqual([
    "에이전트 작업을 찾을 수 없습니다.",
    "실행 기록을 찾을 수 없습니다.",
    "프로젝트를 찾을 수 없습니다.",
  ]);
  expect(open).not.toHaveBeenCalled();
});

test("without the daemon that is said, not that the target is gone", async () => {
  wire.close();
  await vi.waitFor(() => expect(wire.client.state).not.toBe("ready"));
  for (const link of LINKS) {
    useToasts.setState({ items: [] });
    await openDevboxLink(wire.client, link, open);
    expect(titles()).toHaveLength(1);
    expect(toast()).not.toMatch(/찾을 수 없습니다/);
  }
  expect(open).not.toHaveBeenCalled();
});

test("after the user went on it opens behind; when the note left its place nothing happens", async () => {
  const stop = watchInput(window);
  let answer = (_: unknown) => {};
  wire.handlers["agents.get"] = () => new Promise((resolve) => (answer = resolve));
  const [task] = LINKS as [DevboxLink];
  const opened = openDevboxLink(wire.client, task, open);
  await vi.waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  openTarget({ kind: "page", name: "system" });
  const field = document.body.appendChild(document.createElement("textarea"));
  field.dispatchEvent(new Event("input", { bubbles: true }));
  answer({});
  await opened;
  expect(open.mock.calls).toEqual([[{ kind: "agent", id: "abc123" }, "behind"]]);

  wire.handlers["agents.get"] = () => {
    throw new RpcError("agents.not_found", { id: "abc123" });
  };
  open.mockClear();
  await openDevboxLink(wire.client, task, open, () => false);
  await openDevboxLink(wire.client, LINKS[2] as DevboxLink, open, () => false);
  expect(open).not.toHaveBeenCalled();
  expect(titles()).toEqual([]);
  field.remove();
  stop();
  useWorkbench.setState({ focus: undefined });
});
