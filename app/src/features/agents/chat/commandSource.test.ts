import { commandSource } from "./commandSource";

const command = (name: string, description = "") => ({ name, description });

describe("at", () => {
  const { at } = commandSource(null);
  /** `|` is the cursor. */
  const line = (text: string, first = true) => {
    const [before = "", after = ""] = text.split("|");
    return at({ before, after, first });
  };
  test.each([
    ["/|", { from: 0, to: 1, query: "" }],
    ["/re|", { from: 0, to: 3, query: "re" }],
    ["/re|view a", { from: 0, to: 7, query: "re" }],
    ["/이|", { from: 0, to: 2, query: "이" }],
    ["|/re", undefined],
    ["|", undefined],
    [" /re|", undefined],
    ["a /re|", undefined],
    ["/re |", undefined],
    ["/re a|", undefined],
  ])("%s", (text, place) => expect(line(text)).toEqual(place));

  test("not in the second line", () => expect(line("/re|", false)).toBeUndefined());
});

describe("find", () => {
  const found = (commands: ReturnType<typeof command>[], query: string) => {
    const now = commandSource(commands).find(query);
    if (now instanceof Promise) throw new Error("The commands are at hand");
    return now;
  };
  const names = (commands: ReturnType<typeof command>[], query: string) =>
    found(commands, query).items.map((item) => item.command);

  test("the start of a name comes first, then of a part of it, then what is inside, then what is said of it", () => {
    const commands = [
      command("check", "Before a review"),
      command("prepare"),
      command("code-review"),
      command("other", "Something else"),
      command("rename"),
      command("review"),
    ];
    expect(names(commands, "re")).toEqual(["rename", "review", "code-review", "prepare", "check"]);
    expect(names(commands, "RE")).toEqual(["rename", "review", "code-review", "prepare", "check"]);
    expect(names(commands, "")).toEqual(commands.map(({ name }) => name));
  });

  test("a name that is written in full comes before the longer ones", () => {
    const commands = [command("review-pr"), command("Review"), command("review-all")];
    for (const query of ["review", "REVIEW"])
      expect(names(commands, query)).toEqual(["Review", "review-pr", "review-all"]);
  });

  test.each(["skill:first-skill", "my_first", "Not-First"])("a part of `%s` starts with it", (name) => {
    expect(names([command("the1first"), command(name)], "first")).toEqual([name, "the1first"]);
  });

  test("a part goes on behind the next stroke", () => {
    expect(names([command("xfirst-s"), command("skill:first-skill")], "first-s")).toEqual([
      "skill:first-skill",
      "xfirst-s",
    ]);
  });

  test("Korean words are found in what is said of a command", () => {
    const commands = [command("review", "바뀐 코드를 살펴본다"), command("rename", "이름을 바꾼다")];
    expect(names(commands, "이")).toEqual(["rename"]);
  });

  test("a candidate shows the name with its stroke and writes it with a space", () => {
    expect(found([command("review", "바뀐 코드를 살펴본다")], "re")).toEqual({
      items: [{ label: "/review", detail: "바뀐 코드를 살펴본다", insert: "/review ", command: "review" }],
    });
  });

  test("the three ways of finding nothing", () => {
    expect(commandSource(null).find("re")).toEqual({
      items: [],
      note: "도구가 아직 명령 목록을 알려 주지 않았습니다.",
    });
    expect(found([], "")).toEqual({ items: [], note: "이 도구가 알려 준 명령이 없습니다." });
    expect(found([command("review")], "x")).toEqual({ items: [], note: "맞는 명령이 없습니다." });
  });
});
