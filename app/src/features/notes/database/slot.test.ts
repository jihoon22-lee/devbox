import { createSlot } from "./slot";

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
