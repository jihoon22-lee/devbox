import { CATALOG } from "./model";
import { parseSurface } from "./parse";

const id = "comparison-1";
const text = { id: "root", component: "Text", text: "Done" };
const create = (props: object) => ({ version: "1.0", createSurface: { surfaceId: id, ...props } });
const start = create({ catalogId: CATALOG.basic });
const inline = create({ catalogId: CATALOG.basic, components: [text] });
const components = (...items: object[]) => ({
  version: "1.0",
  updateComponents: { surfaceId: id, components: items },
});
const data = (value: unknown, path?: string) => ({ version: "1.0", updateDataModel: { surfaceId: id, path, value } });
const remove = { version: "1.0", deleteSurface: { surfaceId: id } };
const path = (name: string) => ({ "@path": name });
const column = (...children: string[]) => ({ id: "root", component: "Column", children });
const parse = (value: unknown) => parseSurface(JSON.stringify(value));

it("preserves the exact answer and converts only the last complete state of its active surface", () => {
  const raw = `  ${JSON.stringify(inline)}\r\n${JSON.stringify(components({ ...text, text: "마지막" }))}\n`;
  const result = parseSurface(raw);
  expect(result).toMatchObject({ surfaceId: id, catalogId: CATALOG.basic, raw });
  expect(result?.nodes.get("root")).toEqual({ kind: "text", text: "마지막", variant: "body" });
  expect(parse({ messages: [start, components(text)] })?.nodes.size).toBe(1);
  expect(parse([inline, remove])).toBeNull();
  expect(parse([inline, remove, components(text)])).toBeNull();
});

it("resolves ordered ez-code table updates before calling the real catalog", () => {
  const messages = [
    create({ catalogId: CATALOG.ez }),
    components({ id: "root", component: "EzTable", columns: path("/table/columns"), rows: path("/table/rows") }),
    data({ columns: ["Language", "Result"], rows: [["Rust", "Pending"]] }, "/table"),
    data([["Rust", "OK"]], "/table/rows"),
    data("통과", "/table/rows/0/1"),
  ];
  expect(parse(messages)?.nodes.get("root")).toMatchObject({
    kind: "table",
    columns: ["Language", "Result"],
    rows: [["Rust", "통과"]],
  });
  expect(parse([...messages, data(null, "/table/columns")])).toBeNull();
  expect(parse([...messages, data({ unrelated: true })])).toBeNull();
});

it("uses supported per-component catalog IDs even without a default", () => {
  const root = { ...column("항목"), "@catalogId": CATALOG.basic };
  const item = { id: "항목", component: "Text", "@catalogId": CATALOG.browser, variant: "h2", text: "결과" };
  const result = parse(create({ components: [root, item], metadata: { extensions: {} }, sendDataModel: false }));
  expect(result?.catalogId).toBe(CATALOG.basic);
  expect(result?.nodes.get("항목")).toMatchObject({ kind: "text", text: "결과" });
  expect(parse(create({ components: [text] }))).toBeNull();
  expect(parse([start, components({ ...text, "@catalogId": "https://other.invalid/" })])).toBeNull();
});

it("checks nested event bindings but never turns an event context into a block or a field", () => {
  const button = {
    id: "root",
    component: "Button",
    child: "label",
    action: { event: { name: "submit", context: { answer: path("/values/answer") } } },
  };
  const send = components(button, { ...text, id: "label" });
  expect(parse([start, send])).toBeNull();
  const result = parse([start, send, data({ values: { answer: "not a field" } })]);
  expect(result?.nodes.get("root")).toEqual({ kind: "button", child: "label", event: "submit" });
  expect(result?.nodes.size).toBe(2);
  const container = { ...column("leaf"), id: "label" };
  expect(
    parse([start, components(button, container, { ...text, id: "leaf" }), data({ values: { answer: "x" } })]),
  ).toBeNull();
});

it("uses escaped JSON Pointer tokens and replaces the entire model at the root", () => {
  const bound = components({ ...text, text: path("/x~1y/0/a~0b") });
  const initial = create({ catalogId: CATALOG.devbox, dataModel: { "x/y": [{ "a~b": "first" }] } });
  expect(parse([initial, bound])?.nodes.get("root")).toMatchObject({ text: "first" });
  expect(parse([initial, bound, data({ "x/y": [{ "a~b": "second" }] }, "/")])?.nodes.get("root")).toMatchObject({
    text: "second",
  });
  expect(parse([initial, bound, data(null)])).toBeNull();
  expect(
    parse([start, data(["from array"]), components({ ...text, text: path("/0") })])?.nodes.get("root"),
  ).toMatchObject({
    text: "from array",
  });
});

it("rejects incomplete envelopes, ambiguous actions, unknown fields, and material from a different surface", () => {
  const bare = JSON.stringify(inline);
  for (const invalid of [
    "",
    bare.slice(0, -1),
    bare + "\n{",
    bare + "\nplain text",
    bare + bare,
    "```a2ui\n" + bare + "\n```",
    bare.replace('"version"', '"version":"0.9","\\u0076ersion"'),
    bare.replace('"Done"', '"\\ud800"'),
    bare.replace('"Done"', "1e999"),
  ])
    expect(parseSurface(invalid)).toBeNull();
  for (const value of [
    null,
    [],
    [start],
    [components(text), start],
    [inline, inline],
    [inline, create({ surfaceId: "other", catalogId: CATALOG.basic, components: [text] })],
    [inline, { version: "1.0", updateComponents: { surfaceId: "other", components: [text] } }],
    { ...inline, version: "v0.9" },
    { ...inline, deleteSurface: remove.deleteSurface },
    { ...inline, extra: true },
    { messages: [inline], extra: true },
    [inline, components()],
    [inline, data(undefined)],
    [inline, { ...remove, deleteSurface: { surfaceId: id, extra: true } }],
    [inline, { version: "1.0", callRendererFunction: {} }],
    ...[
      { metadata: { extensions: { remote: {} } } },
      { metadata: { unknown: true } },
      { sendDataModel: true },
      { sendDataModel: "false" },
      { dataModel: [] },
      { catalogId: "file:///unknown" },
    ].map((extra) => create({ ...inline.createSurface, ...extra })),
  ])
    expect(parse(value)).toBeNull();
});

it("rejects missing, shared, cyclic, duplicate and orphaned components", () => {
  const leaf = { ...text, id: "leaf" };
  for (const update of [
    components(leaf),
    components(text, text),
    components(text, leaf),
    components(column("root")),
    components(column("missing")),
    components(column("leaf", "leaf"), leaf),
    components(column("leaf", "other"), { ...column("leaf"), id: "other" }, leaf),
    components(column("leaf"), { ...column("root"), id: "leaf" }),
    components(column("bad-id"), { ...leaf, id: "bad-id" }),
    components({ ...text, component: "Image", url: "https://example.invalid/" }),
    components({ ...text, unknown: true }),
  ])
    expect(parse([start, update])).toBeNull();
});

it("rejects expressions, inherited keys, invalid indices and missing path data", () => {
  const model = { list: ["value"], name: "ok" };
  for (const token of ["/list/01", "/list/length", "/list/-1", "/list/1", "/toString", "/bad~2", "/missing"]) {
    expect(parse([start, data(model), components({ ...text, text: path(token) })])).toBeNull();
  }
  for (const token of ["/__proto__/surface_test", "/constructor/prototype/surface_test", "/list/4294967294"]) {
    expect(parse([inline, data(model), data("fail", token)])).toBeNull();
  }
  for (const bad of [{ "@call": "open" }, { ...path("/name"), extra: true }, "${run()}"]) {
    expect(parse([start, data(model), components({ ...text, text: bad })])).toBeNull();
  }
  expect(parse([start, data({ name: path("/name") }), components({ ...text, text: path("/name") })])).toBeNull();
  expect(parseSurface(JSON.stringify(inline).replace('"Done"', '"Done","__proto__":{"surface_test":true}'))).toBeNull();
  expect(Object.hasOwn(Object.prototype, "surface_test")).toBe(false);
});

it("bounds bytes, JSON depth, graph depth and repeated binding expansion independently", () => {
  expect(parse([inline, data("한".repeat(41_000))])).toBeNull();
  const nested = "[".repeat(1_000) + "0" + "]".repeat(1_000);
  expect(parseSurface(JSON.stringify([inline, data("replace")]).replace('"replace"', nested))).toBeNull();
  const deep = Array.from({ length: 70 }, (_, i) => ({
    ...column("node" + (i + 1)),
    id: i ? "node" + i : "root",
  }));
  expect(parse([start, components(...deep, { ...text, id: "node70" })])).toBeNull();
  const many = Array.from({ length: 99 }, (_, i) => ({ ...text, id: "n" + i, text: path("/message") }));
  const message = data("x".repeat(4_000), "/message");
  expect(parse([start, message, components(column(...many.map((c) => c.id)), ...many)])).toBeNull();
});

it("isolates a recreated surface and treats a deletion for an absent ID as a no-op", () => {
  const other = { version: "1.0", deleteSurface: { surfaceId: "elsewhere" } };
  expect(parse([remove, inline, other])?.nodes.get("root")).toMatchObject({ text: "Done" });
  expect(parse([inline, remove, remove, inline])?.nodes.size).toBe(1);
  const bound = components({ ...text, text: path("/name") });
  expect(parse([inline, data({ name: "old" }), remove, start, bound])).toBeNull();
});

it("upserts nested paths, normalizes slashes and refuses data-driven edges and action names", () => {
  const bound = components({ ...text, text: path("//user///name/") });
  expect(parse([start, data("Alice", "/user/name"), bound])?.nodes.get("root")).toMatchObject({ text: "Alice" });
  const action = { event: { name: path("/name") } };
  const leaf = { ...text, id: "leaf" };
  for (const root of [
    { ...column(), children: path("/children") },
    { ...column(), children: [path("/child")] },
    { id: "root", component: "Button", child: "leaf", action },
  ]) {
    expect(parse([start, data({ children: ["leaf"], child: "leaf", name: "go" }), components(root, leaf)])).toBeNull();
  }
});
