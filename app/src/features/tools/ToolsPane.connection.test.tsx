import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { decodeFrame } from "../../rpc/frame";
import { renderSection } from "../../workbench/test-area";
import { ProjectWire } from "../projects/test-wire";
import { emptyDraft } from "./api/model/draft";
import { fileFromDraft } from "./api/model/fileDraft";
import { useApiTabs } from "./api/store";
import { ToolsRoute } from "./ToolsRoute";
import { ToolsSession } from "./ToolsSession";
import { resetTools, showTools } from "./test-tools";

async function setup(wire: DelayedWire) {
  renderSection(<ToolsRoute />, {
    client: wire.client,
    path: "/tools",
    around: (tree) => <ToolsSession>{tree}</ToolsSession>,
  });
  await screen.findByRole("heading", { name: "API 컬렉션" });
}
class DelayedWire extends ProjectWire {
  override send(frame: Uint8Array) {
    const message = JSON.parse(new TextDecoder().decode(decodeFrame(frame).body));
    if (message.type === "hello") {
      this.sent.push(message);
      return;
    }
    super.send(frame);
    if (message.method === "api.collections") {
      queueMicrotask(() =>
        this.deliver({
          type: "response",
          id: message.id,
          result: {
            items: [{ path: "hello.request.json", size: 1, digest: "d1", unreadable: false, reviewed: true }],
            truncated: false,
          },
        }),
      );
    }
    if (message.method === "api.collection_read") {
      queueMicrotask(() =>
        this.deliver({
          type: "response",
          id: message.id,
          result: {
            text: JSON.stringify(fileFromDraft(emptyDraft(), "hello")),
            digest: "d1",
            reviewed: true,
          },
        }),
      );
    }
  }
  welcome() {
    this.deliver({ type: "welcome", protocol: 1, version: "1.0.0-dev", daemonId: "tools" });
  }
}
afterEach(() => {
  cleanup();
  useApiTabs.getState().reset();
});
beforeEach(resetTools);
it("initial runner navigation refreshes failed collection reads after Welcome without executing requests", async () => {
  const wire = new DelayedWire();
  await setup(wire);
  // The collection tree can show its own error before the runner has even loaded.
  await screen.findByRole("alert");
  const calls = vi.spyOn(wire.client, "call");
  showTools({ view: "api", tool: "runner", root: "personal" });
  const plan = await screen.findByRole("list", { name: "실행 순서" });
  const read = calls.mock.calls.findIndex(([method]) => method === "api.collections");
  await expect(calls.mock.results[read]?.value).rejects.toMatchObject({ code: "connection_lost" });
  expect(wire.requests("api.collections")).toHaveLength(0);
  act(() => wire.welcome());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(await within(plan).findByRole("listitem", { name: "1. hello" })).toBeInTheDocument();
  expect(screen.getByRole("treeitem", { name: "hello" })).toBeInTheDocument();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(wire.requests("api.send")).toHaveLength(0);
});

it("a direct request path waits for Welcome and later readiness does not reopen it over another tab", async () => {
  const wire = new DelayedWire();
  await setup(wire);
  showTools({ view: "api", root: "personal", path: "hello.request.json" });
  await screen.findByRole("alert");
  act(() => wire.welcome());
  expect(await screen.findByRole("textbox", { name: "URL" })).toBeInTheDocument();
  const opened = useApiTabs.getState().tabs[0]!;
  let manual: string;
  act(() => {
    useApiTabs.getState().setDraftById(opened.id, { ...opened.draft, url: "https://edited.invalid/" });
    manual = useApiTabs.getState().openNew({ kind: "personal" });
    wire.close();
    wire.connect();
  });
  await waitFor(() => expect(wire.sent.filter((message) => message.type === "hello")).toHaveLength(2));
  act(() => wire.welcome());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(useApiTabs.getState().active).toBe(manual!);
  expect(useApiTabs.getState().tabs.find((tab) => tab.id === opened.id)?.draft.url).toBe("https://edited.invalid/");
  expect(wire.requests("api.send")).toHaveLength(0);
});
