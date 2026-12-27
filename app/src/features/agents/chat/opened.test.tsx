import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { closeTargets, openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { forgetEnded } from "./forgetEnded";
import { read } from "./markdown/read";
import { dropOpened, OpenedContext, openedOf, previousReading, rememberReading, useOpened } from "./opened";

afterEach(cleanup);

const drawn: Record<string, number> = {};

function Part({ name }: { name: string }) {
  const [count, set] = useOpened(name, 0);
  drawn[name] = (drawn[name] ?? 0) + 1;
  return (
    <button type="button" onClick={() => set(count + 1)}>
      {name} {count}
    </button>
  );
}

const parts = (task: string) => (
  <OpenedContext.Provider value={openedOf(task)}>
    <Part name="1:a" />
    <Part name="1:b" />
  </OpenedContext.Provider>
);

it("keeps a value after the row is taken off and drawn again, and draws only the part that changed", () => {
  const first = render(parts("a"));
  fireEvent.click(screen.getByRole("button", { name: "1:a 0" }));
  expect(screen.getByRole("button", { name: "1:a 1" })).toBeInTheDocument();
  expect(drawn).toEqual({ "1:a": 2, "1:b": 1 });
  first.unmount();
  render(parts("a"));
  expect(screen.getByRole("button", { name: "1:a 1" })).toBeInTheDocument();
});

it("keeps one map for a task and none of it in another", () => {
  openedOf("a").set("9:x", true);
  expect(openedOf("a").get("9:x")).toBe(true);
  expect(openedOf("b").has("9:x")).toBe(false);
});

it("works without a provider", () => {
  const first = render(<Part name="2:c" />);
  fireEvent.click(screen.getByRole("button", { name: "2:c 0" }));
  first.unmount();
  render(<Part name="2:c" />);
  expect(screen.getByRole("button", { name: "2:c 1" })).toBeInTheDocument();
});

it.each(["closed", "ended", "deleted"])("drops a hidden answer when its task is %s", async (action) => {
  resetWorkbench();
  const id = "hidden";
  await openTarget({ kind: "agent", id });
  const opened = openedOf(id);
  const reading = read("answer", true);
  rememberReading(opened, "1:answer", reading);
  await openTarget({ kind: "agent", id: "other" });
  expect(previousReading(opened, "1:answer")).toBe(reading);
  if (action === "closed") await closeTargets(["agent:hidden"]);
  else if (action === "ended") forgetEnded(id);
  else dropOpened(new Set([id]));
  expect(previousReading(opened, "1:answer")).toBeUndefined();
});
