import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { runInNewContext } from "node:vm";

const host = "https://host.devbox.invalid";
const sandbox = "https://sandbox.devbox.invalid";
const prefix = "ui/notifications/sandbox-";
const rpc = (method: string, params: unknown = {}) => ({ jsonrpc: "2.0", method, params });
const frame = (data: unknown, source: object, origin: string) => ({ data, source, origin });

function load(file: "host" | "sandbox") {
  const location = resolve("src-tauri/src/core/mcp_document", file + ".html");
  const source = readFileSync(location, "utf8").match(/<script>([\s\S]*?)<\/script>/)?.[1];
  expect(source).toBeTruthy();
  const listener = vi.fn();
  const parent = { postMessage: vi.fn() };
  const native = { postMessage: vi.fn(), addEventListener: vi.fn() };
  const child = { postMessage: vi.fn() };
  const iframe = { contentWindow: child, srcdoc: "", src: "", setAttribute: vi.fn() };
  const document = { body: { replaceChildren: vi.fn() }, createElement: vi.fn(() => iframe) };
  const window = { parent, chrome: { webview: native }, addEventListener: listener, document };
  // Only the two fixed Devbox bridge scripts are executed. The fixture resource is always inert.
  runInNewContext(source!, {
    window,
    parent,
    chrome: window.chrome,
    document,
    TextEncoder,
    URL,
    addEventListener: listener,
  });
  const receive = listener.mock.calls.find(([name]) => name === "message")?.[1];
  const fromNative = native.addEventListener.mock.calls.find(([name]) => name === "message")?.[1];
  return { document, parent, native, child, iframe, receive, fromNative };
}
test("only the exact outer frame may post to the native top level", () => {
  const { child, iframe, native, receive, fromNative } = load("host");
  expect(iframe.src).toBe(sandbox + "/");
  expect(iframe.setAttribute).toHaveBeenCalledWith("sandbox", "allow-scripts allow-same-origin");
  const ready = rpc(prefix + "proxy-ready");
  receive(frame(ready, {}, sandbox));
  receive(frame(ready, child, "null"));
  receive(frame(ready, child, host));
  expect(native.postMessage).not.toHaveBeenCalled();
  receive(frame(ready, child, sandbox));
  expect(native.postMessage).toHaveBeenCalledExactlyOnceWith(ready);
  const resource = rpc(prefix + "resource-ready", { html: "<p>result</p>" });
  fromNative({ data: resource });
  expect(child.postMessage).toHaveBeenCalledExactlyOnceWith(resource, sandbox);
});

test("a proxy accepts one host resource, enforces a nested opaque origin and blocks sandbox control from the app", () => {
  const { document, parent, child, iframe, receive } = load("sandbox");
  expect(parent.postMessage).toHaveBeenCalledWith(expect.objectContaining({ method: prefix + "proxy-ready" }), host);
  const html = "<p>fixture only</p>";
  const resource = rpc(prefix + "resource-ready", { html });
  receive(frame(resource, parent, sandbox));
  receive(frame(resource, {}, host));
  expect(document.createElement).not.toHaveBeenCalled();
  receive(frame(resource, parent, host));
  expect(iframe.setAttribute).toHaveBeenCalledWith("sandbox", "allow-scripts");
  expect(iframe.srcdoc).toContain("Content-Security-Policy");
  expect(iframe.srcdoc).toContain("connect-src 'none'");
  expect(iframe.srcdoc).toContain("frame-src 'none'");
  expect(iframe.srcdoc).toContain("base-uri 'none'");
  expect(iframe.srcdoc).toContain("RTCPeerConnection");
  expect(iframe.srcdoc).toContain("showOpenFilePicker");
  expect(iframe.srcdoc.endsWith(html)).toBe(true);
  receive(frame(rpc(prefix + "resource-ready", { html: "unexpected" }), parent, host));
  expect(iframe.srcdoc.endsWith(html)).toBe(true);
  expect(document.createElement).toHaveBeenCalledTimes(1);
  parent.postMessage.mockClear();
  receive(frame(resource, child, "null"));
  receive(frame(rpc(prefix + "proxy-ready"), child, "null"));
  receive(frame(rpc("ui/initialize"), child, host));
  receive(frame(rpc("ui/initialize"), {}, "null"));
  expect(parent.postMessage).not.toHaveBeenCalled();
  const input = rpc("ui/notifications/tool-input", { arguments: { item: "selected" } });
  receive(frame(input, parent, host));
  expect(child.postMessage).toHaveBeenCalledExactlyOnceWith(input, "*");
  const init = { ...rpc("ui/initialize"), id: 4 };
  receive(frame(init, child, "null"));
  expect(parent.postMessage).toHaveBeenCalledExactlyOnceWith(init, host);
});
test("the proxy accepts only bounded JSON-RPC frames", () => {
  const { parent, child, receive } = load("sandbox");
  receive(frame(rpc(prefix + "resource-ready", { html: "<main>1</main>" }), parent, host));
  parent.postMessage.mockClear();
  const loop: Record<string, unknown> = {};
  loop.ref = loop;
  for (const data of [
    null,
    "text",
    {},
    [],
    [rpc("ui/message")],
    { jsonrpc: "1.0" },
    rpc("ui/message", loop),
    rpc("ui/message", { text: "x".repeat(1024 * 1024) }),
  ])
    receive(frame(data, child, "null"));
  expect(parent.postMessage).not.toHaveBeenCalled();
});
