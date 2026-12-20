import { createCommandGroup, useCommands } from "./commands";

const items = () => useCommands.getState().items;
afterEach(() => useCommands.setState({ items: new Map() }));

test("equal registrations are silent, but a new action or shortcut replaces the entry", () => {
  const group = createCommandGroup();
  const command = { id: "one", label: "하나", keys: ["Ctrl", "N"], run: vi.fn() };
  group.replace([command]);
  const before = items();
  group.replace([{ ...command, keys: [...command.keys] }]);
  expect(items()).toBe(before);
  const run = vi.fn();
  group.replace([{ ...command, run }]);
  items().get("one")?.run();
  expect(run).toHaveBeenCalledOnce();
  expect(command.run).not.toHaveBeenCalled();
  group.replace([{ ...command, run, keys: ["Ctrl", "O"] }]);
  expect(items().get("one")?.keys).toEqual(["Ctrl", "O"]);
  expect(before.get("one")?.keys).toEqual(["Ctrl", "N"]);
  group.clear();
  const empty = items();
  group.clear();
  expect(items()).toBe(empty);
});

test("a target change alone replaces a grouped command", () => {
  const group = createCommandGroup();
  const command = { id: "projects.launch", targetId: "a", label: "시작 구성 실행 · devbox", run: vi.fn() };
  group.replace([command]);
  group.replace([{ ...command, targetId: "b" }]);
  expect(items().get(command.id)?.targetId).toBe("b");
});

test("same-object handoffs have separate owners, including duplicate ids and interleaved replacements", () => {
  const one = { id: "one", label: "하나", run: vi.fn() };
  const two = { id: "two", label: "둘", run: vi.fn() };
  const three = { id: "three", label: "셋", run: vi.fn() };
  const release = useCommands.getState().register(two);
  const first = createCommandGroup();
  first.replace([one, two, three, { ...one, label: "마지막" }]);
  release();
  expect(
    useCommands
      .getState()
      .list()
      .map((command) => command.label),
  ).toEqual(["마지막", "둘", "셋"]);
  const second = createCommandGroup();
  const old = items().get("two")!;
  second.replace([old]);
  const newer = items().get("two");
  expect(newer).not.toBe(old);
  first.replace([one, two, three]);
  first.replace([three, two, one]);
  expect([...items().keys()]).toEqual(["three", "two", "one"]);
  first.clear();
  expect(items().size).toBe(1);
  expect(items().get("two")).toBe(newer);
  second.clear();
  expect(items().size).toBe(0);
});
