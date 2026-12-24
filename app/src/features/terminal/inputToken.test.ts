import { trackInputToken } from "./inputToken";

function fixture() {
  const area = document.body.appendChild(document.createElement("textarea"));
  const other = document.body.appendChild(document.createElement("input"));
  let attachment: object | undefined = {};
  const token = trackInputToken(area, () => attachment);
  area.focus();
  // jsdom reports no focus while it fires blur; a browser moving focus within the page does not.
  const hasFocus = vi.spyOn(document, "hasFocus").mockReturnValue(true);
  const leaveAndReturn = () => {
    other.focus();
    area.focus();
  };
  const attach = (next: object | undefined) => {
    attachment = next;
  };
  return { token, leaveAndReturn, attach, hasFocus };
}
afterEach(() => {
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

test("the same attachment and focus keep the same token", () => {
  const { token } = fixture();
  expect(token.current()).toBeDefined();
  expect(token.current()).toBe(token.current());
});
test("leaving the input and coming back makes a new token", () => {
  const { token, leaveAndReturn } = fixture();
  const before = token.current();
  leaveAndReturn();
  expect(token.current()).toBeDefined();
  expect(token.current()).not.toBe(before);
});
test("a blur of the whole window keeps the token", () => {
  const { token, leaveAndReturn, hasFocus } = fixture();
  const before = token.current();
  hasFocus.mockReturnValue(false);
  leaveAndReturn();
  expect(token.current()).toBe(before);
});
test("another attachment makes a new token, and no attachment has none", () => {
  const { token, attach } = fixture();
  const before = token.current();
  attach(undefined);
  expect(token.current()).toBeUndefined();
  attach({});
  expect(token.current()).toBeDefined();
  expect(token.current()).not.toBe(before);
});
test("dispose stops watching the input", () => {
  const { token, leaveAndReturn } = fixture();
  const before = token.current();
  token.dispose();
  leaveAndReturn();
  expect(token.current()).toBe(before);
});
