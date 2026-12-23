import { act, cleanup, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test } from "vitest";
import {
  activeSource,
  folderSource,
  parseStartSource,
  type StartSource,
  useStartArea,
  useStartSource,
} from "./startSource";

afterEach(cleanup);
const shell = (id: string): StartSource => ({ kind: "terminal", id });
const folder = (path: string): StartSource => ({ kind: "folder", path });

function Source({ area, source }: { area: "page" | "bottom"; source?: StartSource }) {
  useStartSource(area, source);
  return null;
}
function Screen({ section, bottom }: { section: string; bottom: boolean }) {
  useStartArea(section);
  return (
    <>
      <button type="button">top</button>
      <div data-start-area="page">
        <button type="button">page</button>
        <Source area="page" source={folder("/page")} />
      </div>
      {bottom && (
        <div data-start-area="bottom">
          <button type="button">bottom</button>
          <Source area="bottom" source={shell("b")} />
        </div>
      )}
    </>
  );
}
const focus = (name: string) => act(() => screen.getByRole("button", { name }).focus());

test("a source is offered only while its screen is shown", () => {
  expect(activeSource()).toBeUndefined();
  const view = render(<Source area="page" source={folder("/a")} />);
  expect(activeSource()).toEqual(folder("/a"));
  view.rerender(<Source area="page" source={shell("s")} />);
  expect(activeSource()).toEqual(shell("s"));
  view.rerender(<Source area="page" />);
  expect(activeSource()).toBeUndefined();
  view.rerender(<Source area="page" source={folder("/a")} />);
  view.unmount();
  expect(activeSource()).toBeUndefined();
});

test("the bottom shell stays active through unmarked focus, until it goes away", () => {
  const view = render(<Screen section="notes" bottom />);
  expect(activeSource()).toEqual(folder("/page"));
  focus("bottom");
  expect(activeSource()).toEqual(shell("b"));
  focus("top");
  expect(activeSource()).toEqual(shell("b"));
  focus("page");
  expect(activeSource()).toEqual(folder("/page"));
  focus("bottom");
  view.rerender(<Screen section="notes" bottom={false} />);
  expect(activeSource()).toEqual(folder("/page"));
  // A new bottom shell is not active before it is focused again.
  view.rerender(<Screen section="notes" bottom />);
  expect(activeSource()).toEqual(folder("/page"));
});

test("another section returns to the page unless the bottom shell has the focus", () => {
  const view = render(<Screen section="notes" bottom />);
  focus("bottom");
  view.rerender(<Screen section="runs" bottom />);
  expect(activeSource()).toEqual(shell("b"));
  focus("top");
  view.rerender(<Screen section="source" bottom />);
  expect(activeSource()).toEqual(folder("/page"));
});

test("a screen that renders again with the same source keeps its registration", () => {
  let rerender = () => {};
  function Again() {
    useStartArea("notes");
    const [count, set] = useState(0);
    rerender = () => set(count + 1);
    return <Source area="bottom" source={shell("b")} />;
  }
  render(
    <>
      <div data-start-area="bottom">
        <button type="button">bottom</button>
        <Again />
      </div>
    </>,
  );
  focus("bottom");
  act(() => rerender());
  expect(activeSource()).toEqual(shell("b"));
});

test("folderSource is the folder that holds the file", () => {
  expect(folderSource("/w/p/", "a/b/c.ts")).toEqual(folder("/w/p/a/b"));
  expect(folderSource("/w/p", "c.ts")).toEqual(folder("/w/p"));
  expect(folderSource("/", "c.ts")).toEqual(folder("/"));
  expect(folderSource(undefined, "c.ts")).toBeUndefined();
  expect(folderSource("/w/p", undefined)).toBeUndefined();
});

test("parseStartSource accepts only a shell id or an absolute folder", () => {
  expect(parseStartSource(null)).toBeNull();
  expect(parseStartSource({ kind: "terminal", id: "a_B-1", extra: 1 })).toEqual(shell("a_B-1"));
  const path = "/작업 폴더/$HOME 'a' \"b\";";
  expect(parseStartSource(folder(path))).toEqual(folder(path));
  expect(parseStartSource(folder(`/${"a".repeat(4095)}`))).toBeDefined();
  for (const value of [
    undefined,
    "x",
    {},
    { kind: "other", path: "/a" },
    shell(""),
    shell("a".repeat(65)),
    shell("a b"),
    { kind: "terminal", id: 1 },
    { kind: "folder" },
    folder("relative"),
    folder("/a\nb"),
    folder("/a\u007f"),
    folder("/a\u0085"),
    folder(`/${"a".repeat(4096)}`),
  ])
    expect(parseStartSource(value)).toBeUndefined();
});
