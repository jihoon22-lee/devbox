import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { DefineRun, Definition, DefinitionList, RunOwner } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { DefineDialog } from "./DefineDialog";

const project: RunOwner = { kind: "project", id: "project-1" };
const personal: RunOwner = { kind: "personal" };
const emptyList: DefinitionList = {
  rev: "1",
  defs: [],
  shadowed: [],
  runs: [],
  trust: "not_required",
  nextCursor: null,
};

async function openDialog() {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <DefineDialog owner={project} onClose={() => {}} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(1));
  await act(async () => wire.reply("runtime.list", emptyList));
  await userEvent.type(screen.getByRole("textbox", { name: "명령" }), "echo hello");
  return wire;
}

test("define_success_then_list_failure_keeps_edit_mode_and_does_not_create_twice", async () => {
  const wire = await openDialog();
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  const first = wire.request("runtime.define");
  const params = first.params as DefineRun;
  expect(params.def.id).toBeTruthy();
  await act(async () =>
    wire.reply("runtime.define", {
      rev: "2",
      definition: { source: "thisPc", def: params.def },
    }),
  );
  expect(await screen.findByRole("heading", { name: "작업 수정" })).toBeVisible();
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(2));
  await act(async () => wire.fail("runtime.list"));
  expect(await screen.findByRole("alert")).toHaveTextContent("목록");
  expect(screen.getByRole("button", { name: "다시 불러오기" })).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(2));
  const second = wire.request("runtime.define", 1);
  expect((second.params as DefineRun).def.id).toBe(params.def.id);
  expect(second.clientRequestId).not.toBe(first.clientRequestId);
  expect(new Set(wire.requests("runtime.define").map((request) => (request.params as DefineRun).def.id)).size).toBe(1);
});

test("ambiguous define retry keeps the same definition and request identities", async () => {
  const wire = await openDialog();
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  const first = wire.request("runtime.define");
  await act(async () => wire.close());
  await screen.findByRole("alert");
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(2));
  const retry = wire.request("runtime.define", 1);
  expect(retry.params).toEqual(first.params);
  expect(retry.clientRequestId).toBe(first.clientRequestId);
});

test("refresh retry repairs the list without another mutation or losing edit mode", async () => {
  const wire = await openDialog();
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  const params = wire.request("runtime.define").params as DefineRun;
  const definition = { source: "thisPc" as const, def: params.def };
  await act(async () => wire.reply("runtime.define", { rev: "2", definition }));
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(2));
  await act(async () => wire.fail("runtime.list"));
  await userEvent.click(await screen.findByRole("button", { name: "다시 불러오기" }));
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(3));
  await act(async () => wire.reply("runtime.list", { ...emptyList, rev: "2", defs: [definition] }));
  await waitFor(() => expect(screen.queryByRole("alert")).not.toBeInTheDocument());
  expect(screen.getByRole("heading", { name: "작업 수정" })).toBeVisible();
  expect(wire.requests("runtime.define")).toHaveLength(1);
});

test("editing a failed request starts a new intent while retaining its definition identity", async () => {
  const wire = await openDialog();
  const name = screen.getByRole("textbox", { name: "작업 이름 (식별자)" });
  await userEvent.clear(name);
  await userEvent.type(name, "hello");
  await userEvent.dblClick(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  const first = wire.request("runtime.define");
  expect(screen.getByRole("textbox", { name: "명령" })).toBeDisabled();
  await act(async () => wire.close());
  await screen.findByRole("alert");
  expect(name).toHaveAttribute("readonly");
  expect((first.params as DefineRun).def.id).toBe("hello");
  await userEvent.type(screen.getByRole("textbox", { name: "명령" }), " world");
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(2));
  const second = wire.request("runtime.define", 1);
  expect(second.clientRequestId).not.toBe(first.clientRequestId);
  expect((second.params as DefineRun).def.id).toBe((first.params as DefineRun).def.id);
});

test("existing task preserves its settings when changing save source", async () => {
  const wire = new ProjectWire();
  const def: DefineRun["def"] = {
    kind: "task",
    id: "build",
    command: "pnpm build",
    cwd: "app",
    worktree: "/fixture/tree",
    target: "windows",
    env: { MODE: "production" },
    secrets: ["TOKEN"],
    dependsOn: ["prepare"],
  };
  render(
    <RpcProvider client={wire.client}>
      <DefineDialog owner={project} definition={{ source: "thisPc", def }} onClose={() => {}} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(1));
  await act(async () => wire.reply("runtime.list", emptyList));
  expect(screen.getByRole("textbox", { name: "작업 이름 (식별자)" })).toHaveAttribute("readonly");
  await userEvent.selectOptions(screen.getByRole("combobox", { name: "저장 위치" }), "project");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  expect(wire.request("runtime.define").params).toEqual({
    projectId: "project-1",
    def,
    saveTo: "project",
    expect: { existing: { source: "thisPc", def } },
  });
});

function TrustProbe() {
  const list = useRpcQuery("runtime.list", { projectId: "project-1", cursor: null });
  return <output aria-label="목록 신뢰 상태">{list.data?.trust}</output>;
}

test("authoritative same-revision refresh updates trust after a successful project save", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <DefineDialog owner={project} onClose={() => {}} />
      <TrustProbe />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(1));
  await act(async () => wire.reply("runtime.list", { ...emptyList, trust: "approval_required" }));
  await userEvent.type(screen.getByRole("textbox", { name: "명령" }), "echo hello");
  await userEvent.selectOptions(screen.getByRole("combobox", { name: "저장 위치" }), "project");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  const params = wire.request("runtime.define").params as DefineRun;
  const definition = { source: "projectFile" as const, def: params.def };
  await act(async () => wire.reply("runtime.define", { rev: "2", definition }));
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(2));
  expect(screen.getByLabelText("목록 신뢰 상태")).toHaveTextContent("approval_required");
  await act(async () => wire.reply("runtime.list", { ...emptyList, rev: "2", defs: [definition], trust: "approved" }));
  await waitFor(() => expect(screen.getByLabelText("목록 신뢰 상태")).toHaveTextContent(/^approved$/));
  expect(screen.getByRole("heading", { name: "작업 수정" })).toBeVisible();
});

const suggestion = { id: "test", command: "pnpm test", kind: "task", from: "package.json" } as const;
const listWith = (id: string): DefinitionList => ({
  ...emptyList,
  defs: [
    {
      source: "projectFile",
      def: {
        id,
        kind: "task",
        command: "old",
        cwd: null,
        worktree: null,
        target: "linux",
        env: {},
        dependsOn: [],
        secrets: [],
      } as unknown as DefinitionList["defs"][number]["def"],
    },
  ],
});
async function openSuggestion(existing: string, manual = false) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <DefineDialog owner={project} suggestion={manual ? undefined : suggestion} onClose={() => {}} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(1));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await act(async () => wire.reply("runtime.list", listWith(existing)));
  return wire;
}
test("a stale suggestion cannot replace an existing definition", async () => {
  const wire = await openSuggestion("test");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  expect(
    await screen.findByText("‘test’ 정의가 이미 있습니다. 다른 이름을 입력하거나 목록에서 기존 정의를 수정하세요."),
  ).toBeVisible();
  expect(wire.requests("runtime.define")).toHaveLength(0);
  const name = screen.getByRole("textbox", { name: "작업 이름 (식별자)" });
  await userEvent.clear(name);
  await userEvent.type(name, "test-2");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  expect((wire.request("runtime.define").params as DefineRun).def.id).toBe("test-2");
});
test("a suggestion whose id is not listed saves with the suggestion's id", async () => {
  const wire = await openSuggestion("other");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  expect((wire.request("runtime.define").params as DefineRun).def.id).toBe("test");
});
test("failed creation unlocks id and kind fields so the user can fix and retry", async () => {
  const wire = await openSuggestion("other");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  const req = wire.request("runtime.define");
  await act(async () => wire.deliver({ type: "response", id: req.id, error: { code: "internal" } }));
  await waitFor(() =>
    expect(screen.getByRole("textbox", { name: "작업 이름 (식별자)" })).not.toHaveAttribute("readonly"),
  );
  expect(screen.getByRole("combobox", { name: "종류" })).not.toBeDisabled();
});

test("a new definition is not saved before the list is read, or after reading it failed", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <DefineDialog owner={project} suggestion={suggestion} onClose={() => {}} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(1));
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  expect(screen.getByRole("status")).toHaveTextContent("실행 목록을 불러오는 중…");
  await act(async () => wire.fail("runtime.list"));
  expect(await screen.findByRole("alert")).toHaveTextContent("실행 목록을 불러오지 못했습니다.");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  expect(wire.requests("runtime.define")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(2));
  await act(async () => wire.reply("runtime.list", listWith("test")));
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  expect(await screen.findByText(/‘test’ 정의가 이미 있습니다/)).toBeVisible();
  expect(wire.requests("runtime.define")).toHaveLength(0);
});

test("a list read before the dialog opened does not let a new definition be saved", async () => {
  const wire = new ProjectWire();
  const page = (open: boolean) => (
    <RpcProvider client={wire.client}>
      <TrustProbe />
      {open && <DefineDialog owner={project} suggestion={suggestion} onClose={() => {}} />}
    </RpcProvider>
  );
  const view = render(page(false));
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(1));
  await act(async () => wire.reply("runtime.list", emptyList));
  view.rerender(page(true));
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(2));
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  expect(wire.requests("runtime.define")).toHaveLength(0);
  await act(async () => wire.reply("runtime.list", listWith("other")));
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
});

test.each([true, false])("a creation cannot replace another definition, manual %s", async (manual) => {
  const wire = await openSuggestion("build", manual);
  if (manual) await userEvent.type(screen.getByRole("textbox", { name: "명령" }), "new command");
  const name = screen.getByRole("textbox", { name: "작업 이름 (식별자)" });
  await userEvent.clear(name);
  await userEvent.type(name, "build");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  expect(wire.requests("runtime.define")).toHaveLength(0);
  expect(screen.getByRole("alert")).toHaveTextContent("build");
});
test("a manual create stays editable when another writer has saved that id", async () => {
  const wire = await openDialog();
  const name = screen.getByRole("textbox", { name: "작업 이름 (식별자)" });
  await userEvent.clear(name);
  await userEvent.type(name, "build");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  const req = wire.request("runtime.define");
  expect(req.params).toMatchObject({ expect: "absent" });
  await act(async () =>
    wire.deliver({
      type: "response",
      id: req.id,
      error: { code: "runtime.definition_exists", detail: { id: "build" } },
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent("build");
  expect(name).not.toHaveAttribute("readonly");
  expect(screen.getByRole("textbox", { name: "명령" })).toHaveValue("echo hello");
});

const commandField = () => screen.getByRole("textbox", { name: "명령" });
const nameField = () => screen.getByRole("textbox", { name: "작업 이름 (식별자)" });
const save = () => userEvent.click(screen.getByRole("button", { name: "저장" }));
const backup: Definition = {
  source: "thisPc",
  def: {
    kind: "task",
    id: "backup",
    command: "tar cf notes.tar notes",
    cwd: "/home/me/notes",
    worktree: null,
    target: "linux",
    env: {},
    secrets: [],
    dependsOn: [],
  },
};
async function openPersonal(definition?: Definition, defs: Definition[] = definition ? [definition] : []) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <DefineDialog owner={personal} definition={definition} onClose={() => {}} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(1));
  await act(async () => wire.reply("runtime.list", { ...emptyList, defs }));
  return wire;
}
/** Picks a folder by typing it into the chooser and pressing Enter. */
async function chooseFolder(wire: ProjectWire, path: string, resolved = path, button = "폴더 선택…") {
  await userEvent.click(screen.getByRole("button", { name: button }));
  const field = await screen.findByRole("textbox", { name: "폴더" });
  await userEvent.clear(field);
  await userEvent.type(field, `${path}{Enter}`);
  await waitFor(() => expect(wire.requests("runtime.resolve_folder")).toHaveLength(1));
  expect(wire.request("runtime.resolve_folder").params).toEqual({ path });
  expect(wire.requests("runtime.define")).toHaveLength(0);
  await act(async () => wire.reply("runtime.resolve_folder", { path: resolved }));
  await waitFor(() => expect(screen.queryByRole("textbox", { name: "폴더" })).not.toBeInTheDocument());
}
async function refuse(wire: ProjectWire, code: string, detail?: unknown) {
  const { id } = wire.request("runtime.define", -1);
  await act(async () => wire.deliver({ type: "response", id, error: { code, detail } }));
}

test("a personal window leaves out what only a project has and starts without a name", async () => {
  const wire = await openPersonal();
  const dialog = screen.getByRole("dialog", { name: "개인 작업 추가" });
  expect(dialog).toHaveAccessibleDescription("이 PC에만 저장하고, 고른 폴더에서 실행합니다.");
  expect(wire.request("runtime.list").params).toEqual({ owner: personal, cursor: null });
  expect(nameField()).toHaveValue("");
  expect(screen.getByRole("group", { name: "실행 폴더" })).toBeVisible();
  for (const label of ["실행 대상", "작업 폴더 참조", "저장 위치", "작업 폴더"])
    expect(screen.queryByLabelText(label)).not.toBeInTheDocument();
});

test("a personal task is saved with its folder, and the next save expects what the daemon kept", async () => {
  const wire = await openPersonal();
  await userEvent.type(nameField(), "backup");
  await userEvent.type(commandField(), "tar cf notes.tar notes");
  await save();
  expect(await screen.findByText("실행 폴더를 선택해 주세요.")).toBeVisible();
  expect(wire.requests("runtime.define")).toHaveLength(0);

  // Enter in the chooser picks the folder; it does not save the task behind it.
  await chooseFolder(wire, "/home/me/link ", "/home/me/notes");
  expect(wire.requests("runtime.define")).toHaveLength(0);
  expect(screen.getByRole("button", { name: "폴더 바꾸기" })).toHaveFocus();
  expect(screen.getByText("/home/me/notes")).toBeVisible();

  await save();
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  const first = wire.request("runtime.define").params;
  expect(first).toEqual({ owner: personal, expect: "absent", def: backup.def, saveTo: "thisPc" });
  await act(async () => wire.reply("runtime.define", { rev: "2", definition: backup }));
  expect(await screen.findByRole("heading", { name: "개인 작업 수정" })).toBeVisible();
  expect(screen.getByText("/home/me/notes")).toBeVisible();

  await userEvent.type(commandField(), " -v");
  await save();
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(2));
  expect(wire.request("runtime.define", 1).params).toEqual({
    owner: personal,
    def: { ...backup.def, command: "tar cf notes.tar notes -v" },
    saveTo: "thisPc",
    expect: { existing: backup },
  });
});

test("an edit expects the definition the window opened with, not the list that came later", async () => {
  const changed = { ...backup, def: { ...backup.def, command: "changed meanwhile" } } as Definition;
  const wire = await openPersonal(backup, [changed]);
  await userEvent.type(commandField(), " -v");
  await save();
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  expect(wire.request("runtime.define").params).toMatchObject({ expect: { existing: backup } });
  await refuse(wire, "runtime.definition_changed");
  expect(await within(screen.getByRole("dialog")).findByRole("alert")).toHaveTextContent(
    "실행 정의가 바뀌었습니다.",
  );
  expect(commandField()).toHaveValue("tar cf notes.tar notes -v");
});

test.each([
  ["runtime.definition_exists", { id: "backup" }, "‘backup’ 정의가 이미 있습니다."],
  ["runtime.definition_limit", { limit: 200 }, "개인 작업은 200개까지 둘 수 있습니다."],
  ["runtime.folder_invalid", { path: "/gone" }, "폴더를 열 수 없습니다."],
  ["runtime.folder_private", { path: "/data" }, "Devbox가 쓰는 폴더에서는 실행할 수 없습니다."],
  ["runtime.folder_changed", { id: "backup", path: "/gone" }, "‘backup’의 폴더가 없거나 다른 곳을 가리킵니다."],
])("a save refused with %s keeps the window and what was typed", async (code, detail, text) => {
  const wire = await openPersonal();
  await userEvent.type(nameField(), "backup");
  await userEvent.type(commandField(), "tar cf notes.tar notes");
  await chooseFolder(wire, "/gone");
  await save();
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  await refuse(wire, code, detail);
  const dialog = within(screen.getByRole("dialog", { name: "개인 작업 추가" }));
  expect(await dialog.findByRole("alert")).toHaveTextContent(text);
  expect(commandField()).toHaveValue("tar cf notes.tar notes");
  expect(dialog.getByText("/gone")).toBeVisible();
  // The name can be changed, and the next press is a new request.
  await userEvent.type(nameField(), "-2");
  await save();
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(2));
  const again = wire.request("runtime.define", 1).params as DefineRun;
  expect(again.def.id).toBe("backup-2");
  expect(again.expect).toBe("absent");
});

test("a save cut off by a disconnect is sent once and what was typed stays", async () => {
  const wire = await openPersonal();
  await userEvent.type(nameField(), "backup");
  await userEvent.type(commandField(), "tar cf notes.tar notes");
  await chooseFolder(wire, "/home/me/notes");
  await save();
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  await act(async () => wire.close());
  await screen.findByRole("alert");
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await waitFor(() => expect(wire.requests("runtime.list").length).toBeGreaterThan(1));
  expect(wire.requests("runtime.define")).toHaveLength(1);
  expect(commandField()).toHaveValue("tar cf notes.tar notes");
});

test("a personal schedule picks among the personal tasks and asks for no folder", async () => {
  const wire = await openPersonal(undefined, [backup]);
  await userEvent.type(nameField(), "nightly");
  await userEvent.selectOptions(screen.getByRole("combobox", { name: "종류" }), "schedule");
  expect(screen.queryByRole("group", { name: "실행 폴더" })).not.toBeInTheDocument();
  await userEvent.selectOptions(screen.getByRole("combobox", { name: "예약할 작업" }), "backup");
  await userEvent.type(screen.getByRole("textbox", { name: "예약 식" }), "0 9 * * *");
  await save();
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  expect(wire.request("runtime.define").params).toEqual({
    owner: personal,
    expect: "absent",
    def: { kind: "schedule", id: "nightly", task: "backup", cron: "0 9 * * *", tz: null, missed: "skip" },
    saveTo: "thisPc",
  });
});

test("editing another field keeps each dependency and the folder exactly as stored", async () => {
  const def = { ...backup.def, dependsOn: ["a,b", "a", "b", "c "], cwd: "/home/me/work " };
  const wire = await openPersonal({ ...backup, def } as Definition);
  await userEvent.type(commandField(), " -v");
  await save();
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  expect(wire.request("runtime.define").params).toMatchObject({ def: { dependsOn: def.dependsOn, cwd: def.cwd } });
});
