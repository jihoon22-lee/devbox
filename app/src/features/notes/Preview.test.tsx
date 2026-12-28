import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { jsonFrame } from "../../rpc/frame";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useDocuments } from "../documents/store";
import { createSlot } from "./database/slot";
import { noteKey } from "./notePaths";
import { Preview } from "./Preview";
import { RenderedPreview } from "./RenderedPreview";
import { holdNote, NotesWire } from "./test-wire";

const mermaid = vi.hoisted(() => ({
  initialize: vi.fn(),
  render: vi.fn(
    async (id: string, source: string): Promise<{ svg: string }> => ({
      svg: `<svg data-id="${id}"><text>${source}</text></svg>`,
    }),
  ),
}));
vi.mock("mermaid", () => ({ default: mermaid }));
const external = vi.hoisted(() => ({ openExternal: vi.fn(async () => {}) }));
vi.mock("../../shell/external", () => external);

const HOSTILE = [
  "<p>hello</p>",
  '<img alt="remote" src="https://example.invalid/x.png">',
  '<img alt="protocol-relative" src="//example.invalid/y.png">',
  '<img alt="inline" src="data:image/png;base64,iVBORw0KGgo=">',
  '<picture><source srcset="https://example.invalid/z.png"></picture>',
  '<script>window.__owned = 1</script><iframe src="https://example.invalid"></iframe>',
  '<a href="/\\evil.example" onclick="window.__owned = 2">sneaky</a>',
  '<a href="//evil.example/x.md">sneaky note</a>',
  '<a href="https://example.invalid/page" target="_blank">web</a>',
  '<a href="sub/b.md#top">note b</a>',
  '<div class="_overlay_133ad_1"></div><div class="_content_133ad_8"><h2>비밀 저장소가 잠겼습니다</h2><a href="https://example.invalid/again">다시 열기</a></div>',
  '<div class="mermaid-block" data-idx="0"></div>',
  '<div class="mermaid-block" data-idx="1" data-reason="budget"></div>',
].join("");

let wire: NotesWire;
const opened = vi.fn();
beforeEach(() => {
  opened.mockClear();
  wire = new NotesWire();
  wire.handlers["notes.render"] = () => ({ html: HOSTILE, mermaid: ["graph TD; A-->B", ""] });
  wire.handlers["notes.resolve"] = () => ({ paths: ["sub/b.md"], ambiguous: false });
  holdNote("sub/a.md", "# a");
});
afterEach(() => {
  cleanup();
  mermaid.initialize.mockClear();
  mermaid.render.mockClear();
  external.openExternal.mockClear();
});

async function shown() {
  const view = render(
    <RpcProvider client={wire.client}>
      <Preview path="sub/a.md" onOpenNote={opened} />
    </RpcProvider>,
  );
  await screen.findByText("hello");
  return view.container.querySelector("[data-preview]") as HTMLElement;
}

test("the render request carries the note path so relative images resolve from its folder", async () => {
  await shown();
  expect(wire.requests("notes.render")).toEqual([{ path: "sub/a.md", text: "# a" }]);
});

test("an offline preview keeps its drawing only at the path that supplied it", async () => {
  const preview = (path: string) => (
    <RpcProvider client={wire.client}>
      <Preview path={path} onOpenNote={opened} />
    </RpcProvider>
  );
  const view = render(preview("sub/a.md"));
  const link = await screen.findByRole("link", { name: "note b" });
  await act(async () => wire.close());
  expect(link).toBeInTheDocument();
  const doc = useDocuments.getState().find(noteKey("sub/a.md"))!;
  act(() => {
    useDocuments.setState({ docs: { [doc.id]: { ...doc, key: noteKey("a.md") } } });
    view.rerender(preview("a.md"));
  });
  expect(link).not.toBeInTheDocument();
  await act(async () => wire.connect());
  await screen.findByRole("link", { name: "note b" });
  expect(wire.requests("notes.render").at(-1)).toEqual({ path: "a.md", text: "# a" });
});

test("old links and pictures expire while database focus holds the previous drawing in place", () => {
  const database = createSlot();
  const cell = database.host.appendChild(document.createElement("input"));
  const body = (name: string) => ({
    html: `<a href="${name}.md">${name}</a><img src="data:image/png;base64,AA" alt="${name}"><pre><code class="language-devbox-db">{}</code></pre>`,
    mermaid: [],
  });
  const preview = (name?: string) => (
    <RenderedPreview database={database} result={name ? body(name) : undefined} onNoteLink={opened} tabIndex={0} />
  );
  const view = render(preview("이전"));
  const link = screen.getByRole("link");
  const image = screen.getByAltText("이전");
  const icon = database.host.appendChild(document.createElement("img"));
  expect(image).toBeVisible();
  cell.focus();
  for (const name of [undefined, "새로"]) {
    view.rerender(preview(name));
    expect(cell).toHaveFocus();
    expect(icon).toBeVisible();
    expect(link).toBeInTheDocument();
    expect(image).not.toBeVisible();
    fireEvent.click(link);
    fireEvent.keyDown(link, { key: "Enter" });
    expect(opened).not.toHaveBeenCalled();
  }
  act(() => screen.getByRole("region").focus());
  expect(image).not.toBeInTheDocument();
  expect(screen.getByAltText("새로")).toBeVisible();
  fireEvent.click(screen.getByRole("link", { name: "새로" }));
  expect(opened).toHaveBeenCalledExactlyOnceWith({ kind: "md", href: "새로.md" });
});

test("closing a preview cancels only the unanswered render", async () => {
  const requests = () => wire.sent.filter(({ method }) => method === "notes.render");
  wire.handlers["notes.render"] = () => ({ html: "<h1>a</h1>", mermaid: [] });
  const view = render(
    <RpcProvider client={wire.client}>
      <Preview path="sub/a.md" onOpenNote={opened} />
    </RpcProvider>,
  );
  await screen.findByRole("heading", { name: "a" });
  const send = vi.spyOn(wire, "send");
  let finish!: (value: unknown) => void;
  wire.handlers["notes.render"] = () =>
    new Promise((resolve) => {
      finish = resolve;
    });
  act(() => holdNote("sub/a.md", "# b"));
  await waitFor(() => expect(requests()).toHaveLength(2));
  const [first, second] = requests();
  view.rerender(<RpcProvider client={wire.client}>{null}</RpcProvider>);
  expect(send).not.toHaveBeenCalledWith(jsonFrame({ type: "cancel", id: first!.id }));
  expect(send).toHaveBeenCalledWith(jsonFrame({ type: "cancel", id: second!.id }));
  await act(async () => finish({ html: "<h1>b</h1>", mermaid: [] }));
  expect(screen.queryByRole("heading")).toBeNull();
});

test("while an answer is on its way nothing more is asked, then the newest text", async () => {
  const answers: ((value: unknown) => void)[] = [];
  wire.handlers["notes.render"] = () => new Promise((resolve) => answers.push(resolve));
  const asked = () => wire.requests("notes.render").map(({ text }) => text);
  const type = async (text: string) => {
    act(() => holdNote("sub/a.md", text));
    await act(() => new Promise((done) => setTimeout(done, 400)));
  };
  render(
    <RpcProvider client={wire.client}>
      <Preview path="sub/a.md" onOpenNote={opened} />
    </RpcProvider>,
  );
  await waitFor(() => expect(asked()).toEqual(["# a"]));
  await type("# ab");
  await type("# abc");
  expect(asked()).toEqual(["# a"]);
  answers[0]?.({ html: "<h1>a</h1>", mermaid: [] });
  await waitFor(() => expect(asked()).toEqual(["# a", "# abc"]));
  answers[1]?.({ html: "<h1>abc</h1>", mermaid: [] });
  expect(await screen.findByRole("heading", { name: "abc" })).toBeInTheDocument();
  expect(asked()).toHaveLength(2);
});

test("remote images never reach the page; inline data images stay; scripts and handlers are dropped", async () => {
  const host = await shown();
  const sources = [...host.querySelectorAll("img")].map((img) => img.getAttribute("src"));
  expect(sources).toEqual(["data:image/png;base64,iVBORw0KGgo="]);
  expect(host.querySelectorAll('[data-reason="remote-blocked"]')).toHaveLength(2);
  expect(host.querySelector("source, picture, script, iframe")).toBeNull();
  expect(host.innerHTML).not.toContain("example.invalid/x.png");
  expect(host.innerHTML).not.toContain("onclick");
  expect((window as { __owned?: number }).__owned).toBeUndefined();
});

test("a note cannot borrow the app's classes to draw over the window", async () => {
  const host = await shown();
  const heading = screen.getByRole("heading", { name: "비밀 저장소가 잠겼습니다" });
  expect(heading.parentElement).not.toHaveAttribute("class");
  expect(host.querySelector('[class*="_overlay"]')).toBeNull();
  expect(host.querySelectorAll(".mermaid-block")).toHaveLength(2);
});

test("a callout folds as its button says, and as the file says in the next drawing", async () => {
  const callout = (text: string) =>
    `<p>hello</p><blockquote><p>[!TIP]- 접는 안내<br>${text}</p><div class="mermaid-block" data-idx="0"></div></blockquote>`;
  wire.handlers["notes.render"] = () => ({ html: callout("숨은 글"), mermaid: ["graph TD; A-->B"] });
  const host = await shown();
  expect(host).not.toHaveTextContent("[!TIP]");
  expect(screen.getByText("숨은 글")).not.toBeVisible();
  // What is hidden is drawn as well.
  await waitFor(() => expect(host.querySelector(".mermaid-block svg")).not.toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "펴기" }));
  expect(screen.getByText("숨은 글")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "접기" }));
  expect(screen.getByText("숨은 글")).not.toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "펴기" }));
  wire.handlers["notes.render"] = () => ({ html: callout("다른 글"), mermaid: [""] });
  act(() => holdNote("sub/a.md", "# b"));
  expect(await screen.findByText("다른 글")).not.toBeVisible();
});

test("without callouts a quote stays as it is", () => {
  render(<RenderedPreview result={{ html: "<blockquote><p>[!TIP]- 글<br>둘</p></blockquote>", mermaid: [] }} />);
  expect(screen.getByRole("region", { name: "미리보기" })).toHaveTextContent("[!TIP]- 글");
  expect(screen.queryByRole("button")).toBeNull();
});

test("a link with several candidates asks which note", async () => {
  wire.handlers["notes.resolve"] = () => ({ paths: ["x/b.md", "y/b.md"], ambiguous: true });
  await shown();
  fireEvent.click(screen.getByRole("link", { name: "note b" }));
  expect(await screen.findByRole("dialog", { name: "어느 노트를 열까요?" })).toBeInTheDocument();
  expect(opened).not.toHaveBeenCalled();
});

test("mermaid renders in strict mode, skips budget placeholders and replaces only its own block", async () => {
  const host = await shown();
  await waitFor(() => expect(host.querySelector("svg")).not.toBeNull());
  expect(mermaid.initialize).toHaveBeenCalledWith(
    expect.objectContaining({
      startOnLoad: false,
      securityLevel: "strict",
      htmlLabels: false,
      flowchart: { htmlLabels: false },
      layout: "dagre",
      theme: "default",
      look: "classic",
    }),
  );
  expect(mermaid.render).toHaveBeenCalledTimes(1);
  expect(mermaid.render.mock.calls[0]?.[1]).toBe("graph TD; A-->B");
  expect(host.querySelector('[data-idx="0"] svg')).not.toBeNull();
  expect(host.querySelector('[data-idx="1"] svg')).toBeNull();
});

test("a diagram is measured where it cannot make the page longer, and nothing of it stays there", async () => {
  const places: { style: string; there: boolean; place: HTMLElement }[] = [];
  mermaid.render.mockImplementationOnce(async (...args: unknown[]) => {
    const place = args[2] as HTMLElement;
    places.push({ style: `${place.style.position} ${place.style.overflow}`, there: place.isConnected, place });
    // What mermaid leaves behind when it fails.
    place.append("rest");
    throw new Error("syntax");
  });
  const before = document.body.childElementCount;
  await shown();
  expect(await screen.findByText("다이어그램을 그리지 못했습니다. 문법을 확인해 주세요.")).toBeInTheDocument();
  expect(places).toEqual([{ style: "fixed hidden", there: true, place: expect.any(HTMLElement) }]);
  await waitFor(() => expect(places[0]?.place.isConnected).toBe(false));
  // The container of the test itself.
  expect(document.body.childElementCount).toBe(before + 1);
});

test("links cannot navigate the app: no href survives; web links open outside, note links open the note", async () => {
  const host = await shown();
  expect(host.querySelector("a[href], [target]")).toBeNull();
  const sneaky = screen.getByRole("link", { name: "sneaky" });
  expect(sneaky).toHaveAttribute("data-href", "/\\evil.example");
  expect(fireEvent.click(sneaky)).toBe(false);
  fireEvent.keyDown(sneaky, { key: "Enter" });
  fireEvent.click(screen.getByRole("link", { name: "sneaky note" }));
  expect(external.openExternal).not.toHaveBeenCalled();
  expect(wire.requests("notes.resolve")).toEqual([]);
  fireEvent.keyDown(screen.getByRole("link", { name: "web" }), { key: "Enter" });
  expect(external.openExternal).toHaveBeenCalledWith("https://example.invalid/page");
  expect(fireEvent.click(screen.getByRole("link", { name: "note b" }))).toBe(false);
  await waitFor(() => expect(opened).toHaveBeenCalledWith("sub/b.md"));
  expect(wire.requests("notes.resolve")).toEqual([{ target: "sub/b.md", kind: "md", from: "sub/a.md" }]);
});

test.each([
  'sequenceDiagram\nparticipant A\nproperties A: {"icon":"tracker.png"}\nA->>A: hi',
  "architecture-beta\nservice a(internet)[a]",
  'flowchart TD\nA@{ img: "https://example.invalid/x" }',
  '%%{init: {"htmlLabels":true}}%%\nflowchart TD\nA["<img src=https://example.invalid/x>"]',
  '---\nconfig:\n  themeCSS: "@import url(https://example.invalid/x)"\n---\nflowchart TD; A-->B',
  'flowchart TD\nA["&lt;img src=https://example.invalid/x&gt;"]',
  'flowchart TD\nA["#60;img src=https://example.invalid/x#62;"]',
  "flowchart TD\nclassDef image fill:url(https://example.invalid/x)",
])("resource-capable Mermaid input is rejected before rendering: %s", async (source) => {
  wire.handlers["notes.render"] = () => ({ html: '<div class="mermaid-block" data-idx="0"></div>', mermaid: [source] });
  holdNote("a.md", "diagram");
  render(
    <RpcProvider client={wire.client}>
      <Preview path="a.md" onOpenNote={opened} />
    </RpcProvider>,
  );
  await screen.findByText("외부 리소스 차단을 위해 이 다이어그램 종류나 문법은 표시하지 않습니다.");
  expect(mermaid.render).not.toHaveBeenCalled();
});

test("a preview refused because notes are off says how to turn them back on", async () => {
  wire.handlers["notes.render"] = () => {
    throw new RpcError("notes.disabled");
  };
  render(
    <RpcProvider client={wire.client}>
      <Preview path="sub/a.md" onOpenNote={opened} />
    </RpcProvider>,
  );
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("노트 설정을 읽지 못해 노트를 껐습니다.");
  expect(alert).toHaveTextContent("설정 → 앱 진단 → [다시 설정]을 눌러 주세요.");
});

test("review: undo to the cached preview clears the failure without another render", async () => {
  await shown();
  wire.handlers["notes.render"] = () => {
    throw new RpcError("notes.too_large");
  };
  act(() => holdNote("sub/a.md", "B"));
  expect(await screen.findByRole("alert", {}, { timeout: 5000 })).toBeVisible();
  act(() => holdNote("sub/a.md", "# a"));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull(), { timeout: 5000 });
  expect(screen.getByText("hello")).toBeVisible();
  expect(wire.requests("notes.render")).toHaveLength(2);
});
