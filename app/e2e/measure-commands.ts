import { createCommandGroup, useCommands } from "../src/shell/commands";

declare global {
  interface Window {
    publish: (size: number) => number;
  }
}

declare const __DEVBOX_MEASURE__: boolean;
if (typeof __DEVBOX_MEASURE__ !== "undefined" && __DEVBOX_MEASURE__) {
  const group = createCommandGroup();
  const tasks = Array.from({ length: 1000 }, (_, i) => ({ id: String(i), label: "Task " + i, run: () => {} }));
  let turn = 0;
  let sent = 0;
  let at = 0;
  useCommands.subscribe(() => {
    at = performance.now();
    sent++;
  });
  window.publish = (size) => {
    const middle = size / 2;
    const title = "Changed " + (turn++ % 2);
    sent = 0;
    const start = performance.now();
    tasks[middle]!.label = title;
    group.replace(tasks.slice(0, size).map((task) => ({ ...task })));
    const state = useCommands.getState();
    if (sent !== 1 || state.items.size !== size || state.items.get(String(middle))?.label !== title)
      throw new Error("Expected one publication of the changed title");
    return at - start;
  };
}
