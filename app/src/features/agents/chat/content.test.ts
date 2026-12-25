import { contentKey, contentOf, contentText } from "./content";

test.each<[string, string | undefined, ReturnType<typeof contentOf>]>([
  ["/review  a\nb", "review", { type: "command", name: "review", args: "a\nb" }],
  ["/review", "review", { type: "command", name: "review", args: "" }],
  ["/review\n끝 \n", "review", { type: "command", name: "review", args: "끝" }],
  ["/My Skill a b", "My Skill", { type: "command", name: "My Skill", args: "a b" }],
  ["/My Skills", "My Skill", { type: "text", text: "/My Skills" }],
  // The mark alone makes no command: the text has to say it too.
  ["review a", "review", { type: "text", text: "review a" }],
  ["/reviewer a", "review", { type: "text", text: "/reviewer a" }],
  [" /review a", "review", { type: "text", text: "/review a" }],
  ["/review a", undefined, { type: "text", text: "/review a" }],
  ["  글\n둘째 줄 \n", undefined, { type: "text", text: "글\n둘째 줄" }],
])("%j marked %s", (text, command, content) => {
  expect(contentOf({ text, command })).toEqual(content);
});

test("a text and a command are never the same request", () => {
  const keys = [
    contentOf({ text: "/review a" }),
    contentOf({ text: "/review a", command: "review" }),
    contentOf({ text: "/review a b", command: "review" }),
    contentOf({ text: "/review" }),
    contentOf({ text: "/review", command: "review" }),
  ].map(contentKey);
  expect(new Set(keys).size).toBe(keys.length);
  // A text keeps the number that was asked for it before commands were told apart.
  expect(contentKey({ type: "text", text: "계속" })).toBe("계속");
  expect(contentKey({ type: "command", name: "review", args: "a" })).toBe("\0review\0a");
});

test("a command reads as it was written", () => {
  expect(contentText({ type: "text", text: "글" })).toBe("글");
  expect(contentText({ type: "command", name: "review", args: "a\nb" })).toBe("/review a\nb");
  expect(contentText({ type: "command", name: "review", args: "" })).toBe("/review");
});
