import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, type Page, test } from "@playwright/test";

const here = resolve("src-tauri/src/core");
const host = "https://host.devbox.invalid/";
const proxy = "https://sandbox.devbox.invalid/";

// Read the same response policy and documents compiled into the Windows binary.
// Only Chromium's native message port is represented by a local callback.
function documentFor(which: "host" | "sandbox") {
  const source = readFileSync(resolve(here, "mcp_document.rs"), "utf8");
  const quoted = (text: string) =>
    [...text.matchAll(/"(?:[^"\\]|\\.)*"/g)].map((m) => JSON.parse(m[0]) as string).join("");
  const prefix = source.split("concat!(")[1]!.split("$frames")[0]!;
  const suffix = source
    .split('include_str!("mcp_document/' + which + '.html")')[1]!
    .split("headers!(")[1]!
    .split(")")[0]!;
  const lines = (quoted(prefix) + quoted(suffix)).split("\r\n");
  const headers = Object.fromEntries(
    lines.map((line) => [line.slice(0, line.indexOf(":")), line.slice(line.indexOf(":") + 1).trim()]),
  );
  expect(headers["Content-Security-Policy"]).toContain("connect-src 'none'");
  return { headers, body: readFileSync(resolve(here, "mcp_document", which + ".html"), "utf8") };
}
interface Port {
  messages: { method?: string; params?: unknown; id?: number }[];
  send: (data: unknown) => void;
}
type Shell = typeof window & { port: Port };
async function openHost(page: Page) {
  const resources: string[] = [];
  const errors: string[] = [];
  const documents = new Map([
    [host, documentFor("host")],
    [proxy, documentFor("sandbox")],
  ]);
  page.on("pageerror", (error) => errors.push(error.message));
  await page.route("**/*", (route) => {
    const url = route.request().url();
    const doc = documents.get(url);
    if (doc) return route.fulfill({ status: 200, ...doc });
    if (!url.endsWith("/favicon.ico")) resources.push(url);
    return route.abort();
  });
  await page.addInitScript(() => {
    if (window !== window.top) return;
    let listener: (e: { data: unknown }) => void = () => {};
    const messages: Port["messages"] = [];
    (window as Shell).port = { messages, send: (data) => listener({ data }) };
    const shell = window as unknown as { chrome?: { webview?: object } };
    shell.chrome ??= {};
    shell.chrome.webview = {
      addEventListener(name: string, cb: typeof listener) {
        if (name === "message") listener = cb;
      },
      postMessage(m: Port["messages"][number]) {
        messages.push(m);
      },
    };
  });
  await page.goto(host);
  const messages = () => page.evaluate(() => (window as Shell).port.messages);
  const post = (message: unknown) => page.evaluate((data) => (window as Shell).port.send(data), message);
  await expect.poll(messages).toEqual([expect.objectContaining({ method: "ui/notifications/sandbox-proxy-ready" })]);
  return { messages, post, errors, resources };
}

test("isolated MCP documents exchange messages across two nested frames without external resources", async ({
  page,
}) => {
  const { messages, post, errors, resources } = await openHost(page);
  // Exercise the same resource used by the stdio server and the installed acceptance app.
  const source = readFileSync(resolve("../crates/api/tests/support/mcp_window.py"), "utf8");
  const html = source.split('HTML = """')[1]!.split('"""')[0]!;
  expect(html).toContain("ui/initialize");
  await post({ jsonrpc: "2.0", method: "ui/notifications/sandbox-resource-ready", params: { html } });
  await expect.poll(async () => (await messages()).at(-1)?.method).toBe("ui/initialize");
  expect(page.frames()).toHaveLength(3);
  const view = page.frames().find((f) => f.url() === "about:srcdoc")!;
  expect(
    await view.evaluate(() => ({
      origin: window.origin,
      device: typeof navigator.mediaDevices,
      worker: typeof Worker,
      rtc: typeof RTCPeerConnection,
      bridge: "__TAURI_INTERNALS__" in window,
      picker: "showOpenFilePicker" in window && typeof Reflect.get(window, "showOpenFilePicker") === "function",
    })),
  ).toEqual({
    origin: "null",
    device: "undefined",
    worker: "undefined",
    rtc: "undefined",
    bridge: false,
    picker: false,
  });
  expect(
    await view.evaluate(() =>
      fetch("https://offline.invalid/unused").then(
        () => true,
        () => false,
      ),
    ),
  ).toBe(false);
  await post({ jsonrpc: "2.0", id: 1, result: { protocolVersion: "2026-01-26" } });
  await expect.poll(async () => (await messages()).some((m) => m.method === "ui/notifications/initialized")).toBe(true);
  await post({ jsonrpc: "2.0", method: "ui/notifications/tool-input", params: { arguments: {} } });
  await post({
    jsonrpc: "2.0",
    method: "ui/notifications/tool-result",
    params: { content: [{ type: "text", text: "Demo result" }] },
  });
  await expect(view.locator("#status")).toHaveText("입력 및 결과 수신");
  await view.getByRole("button", { name: "검증 요청" }).click();
  await expect
    .poll(async () => (await messages()).at(-1))
    .toMatchObject({ id: 2, method: "tools/call", params: { name: "confirm_demo", arguments: { value: 17 } } });
  await post({ jsonrpc: "2.0", id: 2, result: { content: [{ type: "text", text: "Confirmed once" }] } });
  await expect(view.locator("#status")).toHaveText("추가 호출 완료");
  await view.getByRole("button", { name: "자료 확인" }).click();
  await expect.poll(async () => (await messages()).at(-1)).toMatchObject({ id: 4, method: "resources/read" });
  await post({ jsonrpc: "2.0", id: 4, result: { contents: [{ uri: "ui://devbox-demo/result" }] } });
  await expect(view.locator("#status")).toHaveText("자료 확인 완료");
  await view.getByRole("button", { name: "초안 제안" }).click();
  await expect.poll(async () => (await messages()).at(-1)).toMatchObject({ id: 3, method: "ui/message" });
  await post({ jsonrpc: "2.0", id: 3, error: { code: -32000, message: "Declined" } });
  await expect(view.locator("#status")).toHaveText("초안 거절");
  await post({ jsonrpc: "2.0", id: 6, method: "ui/resource-teardown", params: {} });
  await expect.poll(async () => (await messages()).at(-1)).toEqual({ jsonrpc: "2.0", id: 6, result: {} });
  expect(errors).toEqual([]);
  expect(resources).toEqual([]);
});

function exercisePage(index: 0 | 3 | 4) {
  // Use the installed test's exact resource. run_path never starts the
  // server, opens a connection or grants access to a trial's signal files.
  return execFileSync(
    "python3",
    [
      "-I",
      "-B",
      "-c",
      "import runpy,sys; sys.stdout.buffer.write(runpy.run_path(sys.argv[1])['exercise_page'](int(sys.argv[2])).encode())",
      resolve("../crates/api/tests/support/mcp_window.py"),
      String(index),
    ],
    { encoding: "utf8", timeout: 5000 },
  );
}

const demo = "ui://devbox-demo/result";
const gate = "ui://devbox-demo/step";
const mimeType = "text/html;profile=mcp-app";
const body = (text: string) => ({ content: [{ type: "text", text }] });
const content = (uri: string, text: string) => ({ contents: [{ uri, mimeType, text }] });
const declined = { error: { code: -32000, message: "Declined" } };
const refused = { error: { code: -32000, message: "Operation could not be confirmed" } };

async function exercise(page: Page, index: 0 | 3 | 4) {
  const { messages, post, errors, resources } = await openHost(page);
  const html = exercisePage(index);
  const jsonrpc = "2.0";
  await post({ jsonrpc, method: "ui/notifications/sandbox-resource-ready", params: { html } });
  const seen = new Set<number>();
  let position = 1;
  async function request(method: string, expected?: unknown) {
    const slot = position++;
    await expect.poll(async () => (await messages())[slot]?.method).toBe(method);
    const { id, params } = (await messages())[slot]!;
    if (expected) expect(params).toEqual(expected);
    if (typeof id !== "number" || seen.has(id)) throw new Error("Missing or repeated request ID");
    seen.add(id);
    return (response: Record<string, unknown>) => post({ jsonrpc, id, ...response });
  }
  const initialize = await request("ui/initialize");
  await initialize({ result: { protocolVersion: "2026-01-26", hostInfo: { name: "Devbox", version: "1.2.0" } } });
  for (const kind of ["initialized", "size-changed"]) {
    const slot = position++;
    await expect.poll(async () => (await messages())[slot]?.method).toBe("ui/notifications/" + kind);
  }
  await post({ jsonrpc, method: "ui/notifications/tool-input", params: { arguments: {} } });
  await post({ jsonrpc, method: "ui/notifications/tool-result", params: body("Demo result") });
  const list = await request("resources/list");
  await list({
    result: {
      resources: [
        { uri: demo, name: "Demo", mimeType },
        { uri: gate, name: "Step", mimeType },
      ],
    },
  });
  const view = page.frames().find((frame) => frame.url() === "about:srcdoc")!;
  const status = view.locator("#status");
  await expect(status).toHaveText("입력 및 결과 수신");
  async function step(name: string) {
    const release = await request("resources/read", { uri: gate });
    expect(await messages()).toHaveLength(position);
    await release({ result: content(gate, name) });
  }
  const draft = () => request("ui/message", { role: "user", content: { type: "text", text: "Devbox draft demo" } });
  const follow = () => request("tools/call", { name: "confirm_demo", arguments: { value: 17 } });
  async function finish(text: string) {
    await expect(status).toHaveText(text);
    await post({ jsonrpc, id: 900, method: "ui/resource-teardown", params: {} });
    await expect.poll(async () => (await messages())[position]).toEqual({ jsonrpc, id: 900, result: {} });
    expect(await messages()).toHaveLength(position + 1);
    expect(errors).toEqual([]);
    expect(resources).toEqual([]);
  }
  return { html, status, request, step, draft, follow, finish };
}

test("the first view reads the resource and waits for each explicit refusal", async ({ page }) => {
  const app = await exercise(page, 0);
  await app.step("read");
  const read = await app.request("resources/read", { uri: demo });
  await read({ result: content(demo, app.html) });
  await expect(app.status).toHaveText("자료 확인 완료");
  await app.step("draft-1");
  await (await app.draft())(declined);
  await expect(app.status).toHaveText("초안 거절");
  await app.step("call-1");
  await (await app.follow())(declined);
  await app.finish("추가 호출 거절");
});

test("a second view sees a single tool result and a new connection only asks for a draft", async ({ page }) => {
  const second = await exercise(page, 3);
  await second.step("call-2");
  await (await second.follow())({ result: body("Confirmed once") });
  await second.finish("추가 호출 완료");
  const thirdPage = await page.context().newPage();
  const last = await exercise(thirdPage, 4);
  await last.step("draft-3");
  await (await last.draft())({ result: {} });
  await last.finish("초안 추가 완료");
});

test("an uncertain reply never starts the next request or reports a refusal", async ({ page }) => {
  const app = await exercise(page, 0);
  await app.step("read");
  const read = await app.request("resources/read", { uri: demo });
  await read({ result: content(demo, app.html) });
  await app.step("draft-1");
  await (await app.draft())(refused);
  await app.finish("격리 미확인");
});
