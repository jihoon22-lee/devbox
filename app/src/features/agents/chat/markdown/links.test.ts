import { describe, expect, it } from "vitest";
import { namesHost, paths, target, wholePath } from "./links";

const web = (href: string, host: string) => ({ kind: "web", href, host });
const path = (name: string, line?: number) => ({ kind: "path", path: name, line });
const other = { kind: "other" };

describe("target", () => {
  it.each([
    ["https://example.com/a", web("https://example.com/a", "example.com")],
    ["HTTP://e.x", web("HTTP://e.x", "e.x")],
    ["www.a.com/x", web("https://www.a.com/x", "www.a.com")],
    ["https://accounts.google.com@evil.com/", web("https://accounts.google.com@evil.com/", "evil.com")],
    ["src/a.ts", path("src/a.ts")],
    ["docs/설계%20문서.md", path("docs/설계 문서.md")],
    ["docs/100%.md", path("docs/100%.md")],
    ["a.ts:12", path("a.ts", 12)],
    ["a.ts#L12", path("a.ts", 12)],
    ["src/a.ts:12:3", path("src/a.ts", 12)],
    ["src/a.ts#L42-L51", path("src/a.ts", 42)],
    ["src/a.ts:42-51", path("src/a.ts", 42)],
    ["node_modules/@types/a.ts", path("node_modules/@types/a.ts")],
    ["", other],
    ["#top", other],
    ["//e.x/a", other],
    ["https://[", other],
    ["javascript:alert(1)", other],
    ["javascript:12", other],
    ["file:///etc/passwd", other],
    ["mailto:a@b.com", other],
    ["data:text/html,x", other],
    ["kim@example.com", other],
  ])("reads %j", (url, expected) => {
    expect(target(url)).toEqual(expected);
  });
});

const found = (text: string) => paths(text).filter((part) => typeof part !== "string");

describe("paths", () => {
  it("finds a path with its line and leaves the particle outside", () => {
    expect(paths("src/a.ts:12:3를 봐")).toEqual([{ path: "src/a.ts", line: 12, text: "src/a.ts:12:3" }, "를 봐"]);
    expect(paths("a.ts를 봐.")).toEqual([{ path: "a.ts", text: "a.ts" }, "를 봐."]);
    expect(paths("(docs/설계.md:12), ./x/y.rs#L3-L9.")).toEqual([
      "(",
      { path: "docs/설계.md", line: 12, text: "docs/설계.md:12" },
      "), ",
      { path: "./x/y.rs", line: 3, text: "./x/y.rs#L3-L9" },
      ".",
    ]);
    expect(found("/w/app/src/a.ts .github/ci.yml docs/v1.2판/x.md")).toMatchObject([
      { path: "/w/app/src/a.ts" },
      { path: ".github/ci.yml" },
      { path: "docs/v1.2판/x.md" },
    ]);
  });

  it.each([
    "https://e.x/a.ts",
    "kim@example.com",
    "참고(https://e.x/src/a.ts)",
    "a.ts.bak 와 e.g. 그리고 and/or",
    "~/a/b.ts C:\\w\\b.ts",
    "script.exe 는 .env 옆",
  ])("finds nothing in %j", (text) => {
    expect(paths(text)).toEqual([text]);
  });

  it("does not look into a very long text", () => {
    const long = `src/a.ts ${"a".repeat(19_992)}`;
    expect(long).toHaveLength(20_001);
    expect(paths(long)).toEqual([long]);
  });
});

describe("namesHost", () => {
  it.each(["https://example.com", "http://example.com/a?b#c", "https://example.com\\a", "www.example.com/a"])(
    "%j says where it leads",
    (literal) => {
      const to = target(literal);
      expect(to.kind === "web" && namesHost(literal, to.host)).toBe(true);
    },
  );

  it.each([
    "https://google.com@evil.com/",
    "https://%65vil.com/a?host=evil.com",
    "https://%65vil.com/evil.com",
    "https://%65vil.com/#evil.com",
    "https://google.com@evil.com?evil.com",
    "https://Example.com/",
    "https:evil.com",
    "https://evil.com:443/",
  ])("%j does not", (literal) => {
    const to = target(literal);
    expect(to.kind === "web" && namesHost(literal, to.host)).toBe(false);
  });
});

describe("wholePath", () => {
  it.each([
    ["src/a.ts", { path: "src/a.ts" }],
    ["a.ts:12", { path: "a.ts", line: 12 }],
    ["cargo test src/a.ts", undefined],
    [" src/a.ts", undefined],
    ["src/a.ts()", undefined],
    ["a.b", undefined],
    ["https://e.x/a.ts", undefined],
  ])("reads %j", (text, expected) => {
    expect(wholePath(text)).toEqual(expected && { ...expected, text });
  });
});
