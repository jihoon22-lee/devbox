import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { TooltipProvider } from "../../../ui";
import { FolderWire, page, view } from "../../folders/test-wire";
import { ProjectDataProvider } from "../../projects/ProjectData";
import { projects } from "../../projects/test-wire";
import { AgentDataProvider } from "../AgentData";
import { useAgentsData } from "../hooks";
import type { AgentTask } from "../model";
import { task } from "../test-fixtures";
import { useAgentsUi } from "../ui";
import { AgentDetail } from "./AgentDetail";

vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => <div data-testid="terminal" /> }));

const OFFER = "보기만 할 수 있습니다. 고치려면 프로젝트로 등록하세요.";
const managed: AgentTask = {
  ...task("w", "idle"),
  location: "managed",
  projectId: null,
  baseBranch: null,
  branch: null,
  worktreePath: null,
  workdir: "/home/u/notes",
};
beforeEach(() => useAgentsUi.setState({ detailTabs: {} }));

function Detail() {
  const data = useAgentsData();
  return <AgentDetail id="w" data={data} />;
}
async function show(item: AgentTask) {
  const wire = new FolderWire({ trustNotRequired: true });
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentDataProvider>
          <ProjectDataProvider>
            <Detail />
          </ProjectDataProvider>
        </AgentDataProvider>
      </TooltipProvider>
    </RpcProvider>,
  );
  await wire.answer("system.info", { homeDir: "/home/u" });
  await wire.answer("projects.list", { rev: "1", items: projects });
  await wire.answer("agents.list", { rev: "1", items: [item] });
  await wire.answer("agents.get", item);
  return wire;
}
const tabs = () =>
  within(screen.getByRole("tablist"))
    .getAllByRole("tab")
    .map((tab) => tab.textContent);
async function openFolder(wire: FolderWire, tab: string, count = 1) {
  await userEvent.click(screen.getByRole("tab", { name: tab }));
  await wire.answer("folders.open", view(`v${count}`), count);
}

test("a task without a base branch shows its files and changes read-only, and offers to register", async () => {
  const wire = await show(managed);
  expect(tabs()).toEqual(["터미널", "파일", "변경", "지시"]);
  await openFolder(wire, "파일");
  expect(wire.request("folders.open").params).toEqual({ task: "w" });
  expect(screen.getByText(OFFER)).toBeInTheDocument();
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  await openFolder(wire, "변경", 2);
  await wire.sends("folders.changes");
  expect(wire.requests("agents.changes")).toHaveLength(0);
  expect(wire.requests("projects.config")).toHaveLength(0);
});

test("a stored tab the task does not have falls back to the terminal", async () => {
  useAgentsUi.setState({ detailTabs: { w: "run" } });
  await show(managed);
  expect(screen.getByRole("tab", { name: "터미널" })).toHaveAttribute("aria-selected", "true");
});

test("a task with a base branch keeps its tabs, gains [파일] and is never offered for registration", async () => {
  const wire = await show({ ...task("w", "idle"), workdir: "/home/u/notes" });
  expect(tabs()).toEqual(["터미널", "파일", "변경", "커밋", "실행", "지시"]);
  await openFolder(wire, "파일");
  await wire.answer("folders.tree", page(["a.txt", "file"]));
  expect(screen.getByRole("button", { name: "a.txt" })).toBeInTheDocument();
  expect(screen.queryByText(OFFER)).toBeNull();
});

test.each(["project", "worktree"] as const)(
  "a %s task without a base branch is not offered either",
  async (location) => {
    // No work folder, so only the location keeps the offer away.
    const wire = await show({ ...managed, location, projectId: "a" });
    await openFolder(wire, "파일");
    await wire.answer("folders.tree", page(["a.txt", "file"]));
    expect(screen.queryByText(OFFER)).toBeNull();
  },
);

test.each([
  ["linked", "a", ["devbox", "~/notes"]],
  ["unlinked", null, ["~/notes"]],
])("the header of a folder task names its folder: %s", async (_, projectId, names) => {
  await show({ ...managed, projectId });
  const header = screen.getByRole("heading", { name: "작업 w" }).closest("header")!;
  for (const name of names) expect(within(header).getAllByText(name)).toHaveLength(1);
});
