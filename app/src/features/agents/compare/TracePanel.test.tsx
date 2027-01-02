import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { StartWire } from "../start/start-wire";
import { item } from "./comparison-fixture";
import { TracePanel } from "./TracePanel";

const save = vi.fn();
vi.mock("../../tools/transforms/frame/ToolActions", () => ({
  downloadTextResult: (text: string, name: string) => save(text, name),
}));
afterEach(() => {
  cleanup();
  save.mockClear();
});
const button = (name: string) => screen.getByRole("button", { name });
const click = (name: string) => fireEvent.click(button(name));
async function setup() {
  const wire = new StartWire({});
  const subject = item("one");
  wire.answers["agents.compare"] = () => ({ result: { items: [subject], overlaps: [] } });
  wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
  const identity = { id: "one", tool: "claude", model: "latest", generation: 1, projectId: "my-project" };
  render(
    <RpcProvider client={wire.client}>
      <TracePanel item={subject} identity={identity} close={vi.fn()} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return wire;
}
test("only explicitly checked metadata and line ranges can leave the comparison as a local JSON file", async () => {
  const wire = await setup();
  expect(save).not.toHaveBeenCalled();
  expect(button("JSON 파일로 저장")).toBeDisabled();
  click("기록 확인");
  await waitFor(() => expect(button("JSON 파일로 저장")).toBeEnabled());
  expect(wire.requests("agents.compare")).toHaveLength(1);
  fireEvent.change(screen.getByRole("combobox", { name: /src\/build.ts/ }), { target: { value: "human" } });
  expect(button("JSON 파일로 저장")).toBeDisabled();
  click("기록 확인");
  await waitFor(() => expect(button("JSON 파일로 저장")).toBeEnabled());
  click("JSON 파일로 저장");
  await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
  const [text, filename] = save.mock.calls[0]!;
  expect(filename).toMatch(/^agent-trace-.*\.json$/);
  expect(JSON.parse(text).files[0].conversations[0].contributor.type).toBe("human");
  expect(wire.requests("agents.compare")).toHaveLength(3);
  expect(wire.requests("agents.timeline")).toHaveLength(0);
});
test("unknown transport state, a replaced worktree or a newly registered secret cancels download", async () => {
  const wire = await setup();
  click("기록 확인");
  await waitFor(() => expect(button("JSON 파일로 저장")).toBeEnabled());
  wire.answers["secrets.mask"] = () => ({ result: { text: "masked", count: 1 } });
  click("JSON 파일로 저장");
  expect(await screen.findByRole("alert")).toBeVisible();
  expect(save).not.toHaveBeenCalled();
  expect(button("JSON 파일로 저장")).toBeDisabled();
  wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
  click("기록 확인");
  await waitFor(() => expect(button("JSON 파일로 저장")).toBeEnabled());
  wire.answers["agents.compare"] = () => ({ result: { items: [item("one", { expect: "another" })], overlaps: [] } });
  click("JSON 파일로 저장");
  expect(await screen.findByRole("alert")).toBeVisible();
  expect(save).not.toHaveBeenCalled();
  await act(async () => wire.close());
  expect(button("기록 확인")).toBeDisabled();
});
