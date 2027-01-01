import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, test } from "@playwright/test";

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
test("isolated MCP documents exchange messages across two nested frames without external resources", async ({
  page,
}) => {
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
