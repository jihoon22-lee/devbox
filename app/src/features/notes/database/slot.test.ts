import { afterHostFocus, createSlot } from "./slot";

test("an editor takes priority and the first waiting claim gets the same host back", () => {
  const slot = createSlot();
  const host = slot.host;
  const a = document.createElement("div"),
    b = document.createElement("div"),
    c = document.createElement("div");
  const one = vi.fn(),
    two = vi.fn(),
    editor = vi.fn();
  expect(slot.placed).toBe(false);
  const removeA = slot.claim(a, "read", one);
  const removeB = slot.claim(b, "read", two);
  expect(a.firstChild).toBe(host);
  expect(two).toHaveBeenLastCalledWith(true);
  const removeC = slot.claim(c, "editor", editor);
  expect(c.firstChild).toBe(host);
  expect(one).toHaveBeenLastCalledWith(true);
  removeC();
  expect(a.firstChild).toBe(host);
  expect(one).toHaveBeenLastCalledWith(false);
  removeA();
  expect(b.firstChild).toBe(host);
  expect(two).toHaveBeenLastCalledWith(false);
  removeB();
  expect(host.parentNode).toBeNull();
  expect(slot.placed).toBe(true);
});

test("unknown focus destinations wait one frame and keep listening after an internal move", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const first = host.appendChild(document.createElement("button"));
  const next = host.appendChild(document.createElement("button"));
  const outside = document.body.appendChild(document.createElement("button"));
  const ready = vi.fn();
  first.focus();
  const stop = afterHostFocus(host, ready);
  try {
    first.blur();
    await Promise.resolve();
    expect(ready).not.toHaveBeenCalled();
    next.focus();
    await new Promise(requestAnimationFrame);
    expect(ready).not.toHaveBeenCalled();
    first.focus();
    expect(ready).not.toHaveBeenCalled();
    outside.focus();
    expect(ready).toHaveBeenCalledOnce();
    next.focus();
    outside.focus();
    expect(ready).toHaveBeenCalledOnce();
  } finally {
    stop();
    host.remove();
    outside.remove();
  }
});

test("the editor restores scroll after putting its detached widget into the document", async () => {
  const slot = createSlot();
  const read = document.body.appendChild(document.createElement("div"));
  const editor = document.createElement("div");
  const release = slot.claim(read, "read", vi.fn());
  const connected: boolean[] = [];
  slot.host.addEventListener("db-placed", () => connected.push(slot.host.isConnected));
  const done = slot.claim(editor, "editor", vi.fn());
  document.body.append(editor);
  try {
    await Promise.resolve();
    expect(connected).toEqual([true]);
  } finally {
    done();
    release();
    editor.remove();
    read.remove();
  }
});
