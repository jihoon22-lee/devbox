import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import { FolderWire, view } from "../folders/test-wire";
import { SessionList } from "./SessionList";

const shell = (id: string, title: string, alive = true) => ({
  id,
  title,
  alive,
  projectId: null,
  cwd: "/home/u/start",
  currentPath: "/home/u/notes",
  command: "bash",
  kind: "shell" as "shell" | "agent",
  createdMs: 1,
});
function list(wire: FolderWire, sessions: ReturnType<typeof shell>[]) {
  return (
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <SessionList
          sessions={sessions}
          loading={false}
          failed={false}
          scope={{ kind: "unlinked" }}
          onRetry={vi.fn()}
          onOpen={vi.fn()}
          onEnded={vi.fn()}
        />
      </RpcProvider>
    </TooltipProvider>
  );
}

test("[이 폴더 보기] opens the folder of a live shell and follows where the shell is now", async () => {
  const wire = new FolderWire();
  const rendered = render(list(wire, [shell("s1", "bash")]));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "bash 메뉴" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "이 폴더 보기" }));
  expect(await screen.findByRole("dialog")).toBeInTheDocument();
  expect((await wire.sends("folders.open")).params).toEqual({ session: "s1" });
  await wire.answer("folders.open", view("v1"));
  expect(screen.queryByText("셸이 다른 폴더로 옮겼습니다.")).not.toBeInTheDocument();
  rendered.rerender(list(wire, [{ ...shell("s1", "bash"), currentPath: "/home/u/other" }]));
  expect(await screen.findByText("셸이 다른 폴더로 옮겼습니다.")).toBeVisible();
  expect(wire.requests("folders.open")).toHaveLength(1);
});

test("an ended shell has no folder to look into", async () => {
  const wire = new FolderWire();
  render(list(wire, [shell("s1", "bash", false)]));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "bash 메뉴" }));
  expect(await screen.findByRole("menuitem", { name: "이름 바꾸기" })).toBeInTheDocument();
  expect(screen.queryByRole("menuitem", { name: "이 폴더 보기" })).not.toBeInTheDocument();
});

test("an agent terminal's folder is not offered for registration", async () => {
  const wire = new FolderWire();
  render(list(wire, [{ ...shell("s1", "bash"), kind: "agent" }]));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "bash 메뉴" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "이 폴더 보기" }));
  await wire.answer("folders.open", view("v1", "/home/u/app-agents/fix"));
  await wire.answer("projects.list", { items: [], rev: "1" });
  expect(screen.queryByRole("button", { name: "프로젝트로 등록" })).not.toBeInTheDocument();
});
