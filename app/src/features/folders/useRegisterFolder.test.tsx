import { render, screen } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import { AgentDataProvider } from "../agents/AgentData";
import { task } from "../agents/test-fixtures";
import { projects } from "../projects/test-wire";
import { FolderView } from "./FolderView";
import { FolderWire, view } from "./test-wire";

const OFFER = "보기만 할 수 있습니다. 고치려면 프로젝트로 등록하세요.";

test.each([
  ["a task's work folder", "/home/u/work/t1", false],
  ["a folder inside one", "/home/u/work/t1/src", false],
  ["a folder whose name only starts like one", "/home/u/work/t10", true],
  ["a folder task's folder", "/home/u/notes", true],
  ["the work folder of a task that ended long ago", "/home/u/app-agents/old", false],
  ["a folder inside one of those", "/home/u/app-agents/old/src", false],
  ["a folder that holds work folders", "/home/u/app-agents", true],
])("a plain shell in %s: registration offered for %s is %s", async (_, path, offered) => {
  const wire = new FolderWire();
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <AgentDataProvider>
          <FolderView target={{ session: "s1" }} />
        </AgentDataProvider>
      </RpcProvider>
    </TooltipProvider>,
  );
  await wire.answer("agents.list", {
    rev: "1",
    items: [
      { ...task("t1"), worktreePath: "/home/u/work/t1", workdir: "/home/u/work/t1" },
      { ...task("t2"), location: "directory", worktreePath: null, workdir: "/home/u/notes" },
    ],
  });
  await wire.answer("projects.list", { rev: "1", items: projects });
  await wire.answer("folders.open", view("v1", path));
  expect(await screen.findByRole("button", { name: "새로고침" })).toBeInTheDocument();
  expect(screen.queryByText(OFFER) !== null).toBe(offered);
});

test("nothing is offered before the list of tasks is read", async () => {
  const wire = new FolderWire();
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <AgentDataProvider>
          <FolderView target={{ session: "s1" }} />
        </AgentDataProvider>
      </RpcProvider>
    </TooltipProvider>,
  );
  await wire.answer("projects.list", { rev: "1", items: projects });
  await wire.answer("folders.open", view("v1", "/home/u/notes"));
  expect(await screen.findByRole("button", { name: "새로고침" })).toBeInTheDocument();
  expect(screen.queryByText(OFFER)).not.toBeInTheDocument();
  await wire.answer("agents.list", { rev: "1", items: [] });
  expect(await screen.findByText(OFFER)).toBeVisible();
});
