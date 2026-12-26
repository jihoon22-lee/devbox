import { expect, test, vi } from "vitest";
import { type RpcClient, RpcError } from "../../rpc/client";
import { followable, type NoteLink, resolveLink } from "./linkTarget";

function client(answer: unknown = { paths: ["b.md"], ambiguous: false }) {
  const call = vi.fn(async () => {
    if (answer instanceof Error) throw answer;
    return answer;
  });
  return { rpc: { call } as unknown as RpcClient, call };
}
const wiki = (target: string): NoteLink => ({ kind: "wiki", target });
const md = (href: string): NoteLink => ({ kind: "md", href });

test("[[note#heading]] resolves the note and keeps the heading", async () => {
  const { rpc, call } = client();
  expect(await resolveLink(rpc, "a.md", wiki("노트#제목"))).toEqual({ kind: "note", path: "b.md", heading: "제목" });
  expect(call).toHaveBeenCalledWith("notes.resolve", { target: "노트", kind: "wiki", from: "a.md" });
});

test.each([wiki("#제목"), md("#%EC%A0%9C%EB%AA%A9")])("a heading alone is in the same note: %j", async (link) => {
  const { rpc, call } = client();
  expect(await resolveLink(rpc, "sub/a.md", link)).toEqual({ kind: "note", path: "sub/a.md", heading: "제목" });
  expect(call).not.toHaveBeenCalled();
});

test("a Markdown path goes to the daemon as written; only the heading is decoded", async () => {
  const { rpc, call } = client();
  expect(await resolveLink(rpc, "sub/a.md", md("../x.md"))).toEqual({ kind: "note", path: "b.md" });
  expect(call).toHaveBeenLastCalledWith("notes.resolve", { target: "../x.md", kind: "md", from: "sub/a.md" });
  const encoded = "%EC%84%B1%EB%8A%A5%2030%25%20%EA%B0%9C%EC%84%A0.md";
  expect(await resolveLink(rpc, "a.md", md(`${encoded}#%EC%84%A4%EC%B9%98`))).toEqual({
    kind: "note",
    path: "b.md",
    heading: "설치",
  });
  expect(call).toHaveBeenLastCalledWith("notes.resolve", { target: encoded, kind: "md", from: "a.md" });
  await resolveLink(rpc, "a.md", md("C%23%20(초안).md"));
  expect(call).toHaveBeenLastCalledWith("notes.resolve", { target: "C%23%20(초안).md", kind: "md", from: "a.md" });
});

test.each([
  "https://example.invalid/a.md",
  "mailto:a@b.md",
  "//host/a.md",
  "%2F%2Fhost/a.md",
  "/a.md",
  "\\\\host\\a.md",
  "a%5Cb.md",
  "a.png",
  "#",
  "",
])("%j does nothing", async (href) => {
  const { rpc, call } = client();
  expect(followable(md(href))).toBe(false);
  expect(await resolveLink(rpc, "a.md", md(href))).toEqual({ kind: "none" });
  expect(call).not.toHaveBeenCalled();
});

test("several candidates ask, none is none, and a daemon error is an error", async () => {
  const two = client({ paths: ["x/b.md", "y/b.md"], ambiguous: true });
  expect(await resolveLink(two.rpc, "a.md", wiki("b#h"))).toEqual({
    kind: "choose",
    paths: ["x/b.md", "y/b.md"],
    heading: "h",
  });
  const none = client({ paths: [], ambiguous: false });
  expect(await resolveLink(none.rpc, "a.md", wiki("b"))).toEqual({ kind: "none" });
  const failing = client(new RpcError("notes.disabled"));
  await expect(resolveLink(failing.rpc, "a.md", wiki("b"))).rejects.toThrow(RpcError);
});
