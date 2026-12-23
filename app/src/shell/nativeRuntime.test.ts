import { act } from "@testing-library/react";
import { consumeNativeIntents, useNativeRuntime } from "./nativeRuntime";

beforeEach(() => useNativeRuntime.setState({ intents: [], openTasks: null, bottomFocus: 0 }));
test("native intents survive gate startup and wait for modal dismissal without disturbing its input", async () => {
  useNativeRuntime.getState().push({ kind: "palette" });
  const dialog = document.createElement("div");
  dialog.setAttribute("role", "dialog");
  document.body.append(dialog);
  const run = vi.fn();
  const off = consumeNativeIntents(run);
  expect(run).not.toHaveBeenCalled();
  await act(async () => dialog.remove());
  expect(run).toHaveBeenCalledExactlyOnceWith({ kind: "palette" });
  expect(useNativeRuntime.getState().intents).toHaveLength(0);
  off();
  useNativeRuntime.getState().push({ kind: "bottom-terminal", wasFocused: false });
  expect(run).toHaveBeenCalledTimes(1);
});

test("a permanent list does not defer a native intent but a completion list does", async () => {
  const list = document.body.appendChild(document.createElement("div"));
  list.setAttribute("role", "listbox");
  list.setAttribute("data-inline", "true");
  const popup = document.createElement("ul");
  popup.setAttribute("role", "listbox");
  const run = vi.fn();
  const off = consumeNativeIntents(run);
  try {
    act(() => useNativeRuntime.getState().push({ kind: "palette" }));
    expect(run).toHaveBeenCalledTimes(1);
    document.body.append(popup);
    act(() => useNativeRuntime.getState().push({ kind: "palette" }));
    expect(run).toHaveBeenCalledTimes(1);
    await act(async () => popup.remove());
    expect(run).toHaveBeenCalledTimes(2);
  } finally {
    off();
    list.remove();
    popup.remove();
  }
});
