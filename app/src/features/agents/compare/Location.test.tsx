import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider, useRpcSession } from "../../../rpc/RpcProvider";
import { StartWire } from "../start/start-wire";
import { item } from "./comparison-fixture";
import { Location } from "./Location";

vi.mock("../../../ui/code/deferredCode", () => ({
  CodeView: ({ value, reveal, readOnly }: { value: string; reveal: { line: number }; readOnly: boolean }) => (
    <pre>
      {readOnly ? "보기" : "수정"} · {reveal.line}줄 · {value}
    </pre>
  ),
}));
afterEach(cleanup);
async function setup(
  path: string,
  changed = false,
  digest = "78e17d52e65591c06d2b6933e4593a9053d908ab2aeb98b0fcbe071cb348850a",
) {
  const wire = new StartWire({});
  wire.answers["folders.open"] = () => ({ result: { id: "owned", path: "/task/selected", git: true } });
  wire.answers["folders.read"] = () => ({ result: { text: "first\nthis definition", unreadable: null, size: 21 } });
  wire.answers["agents.compare"] = () => ({
    result: { items: [item("selected", { expect: changed ? "moved" : "preview" })], overlaps: [] },
  });
  render(
    <RpcProvider client={wire.client}>
      <Ready path={path} digest={digest} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return wire;
}
function Ready({ path, digest }: { path: string; digest: string }) {
  const { state } = useRpcSession();
  return state === "ready" ? (
    <Location jump={{ digest, id: "selected", title: "right", expect: "preview", path, line: 2 }} close={vi.fn()} />
  ) : null;
}
test("definition and reference links resolve only through the selected task and are read-only", async () => {
  const wire = await setup("src/ref.ts");
  expect(await screen.findByText(/보기 · 2줄 · first/)).toBeVisible();
  expect(wire.request("folders.open").params).toEqual({ task: "selected" });
  expect(wire.request("folders.read").params).toEqual({ view: "owned", path: "src/ref.ts" });
  expect(wire.request("agents.compare").params).toEqual({ ids: ["selected"] });
});
test.each(["../file.rs", "/home/another", ".git/config", "D:/file.rs", "src/../outside"])(
  "unusable path %s is never read",
  async (path) => {
    const wire = await setup(path);
    expect(await screen.findByRole("alert")).toHaveTextContent("다시 비교");
    expect(wire.requests("folders.open")).toHaveLength(0);
  },
);
test("a changed comparison invalidates the source preview", async () => {
  await setup("src/ref.ts", true);
  expect(await screen.findByRole("alert")).toHaveTextContent("다시 비교");
  expect(screen.queryByText(/this definition/)).toBeNull();
});
test("a same-length edit in an ignored generated source invalidates the old reference", async () => {
  await setup("generated/ref.ts", false, "0".repeat(64));
  expect(await screen.findByRole("alert")).toHaveTextContent("다시 비교");
  expect(screen.queryByText(/this definition/)).toBeNull();
});
