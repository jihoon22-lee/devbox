import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { projects } from "../../projects/test-wire";
import { partsOf, useParts } from "../chat/parts/parts";
import { draftOf, useDrafts } from "../detail/drafts";
import { open } from "../start/start-dialog-fixture";
import { StartWire } from "../start/start-wire";
import { detached, forgetStart, readStart, useStartDraft } from "../start/startDraft";
import { chatTask, conversation, profiles, task } from "../test-fixtures";
import { useAgentsUi } from "../ui";
import { ContextHost } from "./ContextHost";
import { draftFrom, plainInstruction } from "./model";
import { shelf, showContext } from "./shelf";

vi.mock("../../../workbench/open", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../workbench/open")>()),
  openTarget: vi.fn(),
}));

const ref = {
  kind: "log" as const,
  target: "unit",
  projectId: "b",
  start: 1,
  end: 1,
  revision: "unknown",
  excerpt: "선택한 로그",
};
const extra = { ...ref, target: "private", excerpt: "제외한 항목" };
const header = { id: "mine", name: "기본 묶음", version: 4, count: 2, projectId: "b", hasRecipe: true };
const recipe = { profile: "codex", instruction: "이 지시는 제외", criteria: [], workflowId: null };
const mask = ({ text }: Record<string, unknown>) => ({ result: { text, count: 0 } });
const button = (name: string) => screen.getByRole("button", { name });
const press = (name: string) => fireEvent.click(button(name));
const project = projects[0]!;
afterEach(() => {
  cleanup();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useParts.setState({ parts: {} });
  useAgentsUi.getState().setCreating(false);
});
async function setup(damaged = false) {
  const wire = new StartWire({});
  const origin = task("origin", "idle");
  const side = task("side", "idle");
  Object.assign(wire.answers, {
    "agents.bundles": () => ({ result: { items: [header] } }),
    "agents.bundle": () =>
      damaged ? { error: { code: "agents.list_changed" } } : { result: { ...header, sources: [ref, extra], recipe } },
    "agents.list": () => ({ result: { items: [origin, side], rev: "4" } }),
    "agents.get": () => ({ result: origin }),
    "agents.task_links": () => ({ result: { origin: { id: "side", origin: "origin", kind: "side" }, children: [] } }),
    "projects.list": () => ({ result: { rev: "4", items: projects } }),
    "agents.profiles": () => ({ result: { items: profiles } }),
    "secrets.mask": mask,
  });
  render(
    <RpcProvider client={wire.client}>
      <ContextHost />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("agents.bundles")).toHaveLength(0);
  await act(async () => {
    useDrafts.getState().set("origin", "원래 작업 초안");
    useDrafts.getState().set("side", "보조 질문의 미전송 글");
    showContext(wire.client, { task: "side", projectId: project.id });
  });
  await screen.findByText(/기본 묶음/);
  expect(wire.requests("agents.bundle")).toHaveLength(0);
  fireEvent.change(screen.getByLabelText("저장한 자료 묶음"), { target: { value: "mine" } });
  if (damaged) return wire;
  const selected = await screen.findByRole("checkbox", { name: "로그 · unit" });
  expect(selected).not.toBeChecked();
  expect(button("보조 질문")).toBeDisabled();
  fireEvent.click(selected);
  return wire;
}
test("temporary sources survive hiding the main window and can be cleared without altering a saved bundle", async () => {
  const wire = await setup();
  const store = shelf(wire.client);
  const visibility = vi.spyOn(document, "visibilityState", "get");
  try {
    act(() => store.setState({ items: [{ key: "temp", source: ref }] }));
    const drop = await screen.findByRole("button", { name: "로그 · unit 빼기" });
    visibility.mockReturnValue("hidden");
    fireEvent(document, new Event("visibilitychange"));
    visibility.mockReturnValue("visible");
    fireEvent(document, new Event("visibilitychange"));
    expect(store.getState().items).toHaveLength(1);
    expect(screen.getByText(/트레이로 숨겨도/)).toHaveTextContent("빼기");
    fireEvent.click(drop);
    expect(store.getState().items).toHaveLength(0);
    expect(screen.getByRole("checkbox", { name: "로그 · unit" })).toBeInTheDocument();
  } finally {
    visibility.mockRestore();
  }
});

test("only selected sources enter a side question, preserving both original drafts", async () => {
  const wire = await setup();
  press("보조 질문");
  await waitFor(() => expect(useAgentsUi.getState().creating).toBe(true));
  const draft = useAgentsUi.getState().draft;
  expect(draft).toMatchObject({
    projectId: project.id,
    prompt: "",
    profile: null,
    context: { kind: "side", origin: "side", sources: [ref] },
  });
  expect(JSON.stringify(draft)).not.toMatch(/미전송|제외|원래 작업 초안/);
  expect(draftOf("origin").text).toBe("원래 작업 초안");
  expect(draftOf("side").text).toBe("보조 질문의 미전송 글");
  expect(wire.requests("agents.start")).toHaveLength(0);
  expect(wire.requests("agents.timeline")).toHaveLength(0);
  expect(wire.requests("runtime.list")).toHaveLength(0);
});
test("a parent receives exactly one selected result as an approved draft, never an instruction", async () => {
  const wire = await setup();
  press("원래 작업의 지시에 추가");
  expect(await screen.findByText(/다른 프로젝트의 자료/)).toBeVisible();
  expect(draftOf("origin").text).toBe("원래 작업 초안");
  press("초안 끝에 추가");
  await waitFor(() => expect(draftOf("origin").text).toContain("선택한 로그"));
  expect(draftOf("origin").text).not.toMatch(/제외|미전송/);
  expect(plainInstruction(draftOf("origin").text)).toBe("원래 작업 초안");
  expect(draftOf("side").text).toBe("보조 질문의 미전송 글");
  expect(wire.requests("agents.start")).toHaveLength(0);
  expect(wire.requests("agents.send")).toHaveLength(0);
  expect(wire.requests("agents.get")).toHaveLength(2);
});
test("a draft changed in another editor requires a fresh confirmation", async () => {
  await setup();
  press("원래 작업의 지시에 추가");
  await screen.findByRole("button", { name: "초안 끝에 추가" });
  await act(async () => useDrafts.getState().set("origin", "다른 글"));
  press("초안 끝에 추가");
  expect(await screen.findByText(/초안이 달라졌습니다/)).toBeVisible();
  expect(draftOf("origin").text).toBe("다른 글");
});
test("a changed receiver or a new secret between previews keeps the old draft", async () => {
  const wire = await setup();
  press("원래 작업의 지시에 추가");
  await screen.findByRole("button", { name: "초안 끝에 추가" });
  wire.answers["agents.get"] = () => ({ result: { ...task("origin", "idle"), workdir: "/other" } });
  press("초안 끝에 추가");
  expect(await screen.findByText(/초안을 확인하지 못했습니다/)).toBeVisible();
  expect(draftOf("origin").text).toBe("원래 작업 초안");
  press("원래 작업의 지시에 추가");
  await screen.findByRole("button", { name: "초안 끝에 추가" });
  wire.answers["secrets.mask"] = () => ({ result: { text: "[REDACTED]", count: 1 } });
  press("초안 끝에 추가");
  await waitFor(() => expect(button("원래 작업의 지시에 추가")).toBeEnabled());
  expect(draftOf("origin").text).toBe("원래 작업 초안");
});
test("a lost follow-up link retries only the link after one confirmed start", async () => {
  const filled = {
    ...draftFrom({
      kind: "side",
      origin: "other",
      projectId: null,
      sources: [ref],
      prompt: "원인을 알려줘",
      profile: "claude",
    }),
    mode: "cli" as const,
  };
  const { wire, created } = await open({ items: [], filled, answers: { "secrets.mask": mask } });
  expect(button("시작")).toBeDisabled();
  fireEvent.click(await screen.findByLabelText("이 도구와 위치에 위의 글 전체를 보냅니다"));
  await waitFor(() => expect(button("시작")).toBeEnabled());
  press("시작");
  await screen.findByRole("button", { name: "이 내용으로 시작" });
  expect(wire.starts()).toHaveLength(0);
  expect(screen.getByText(/받는 도구 · Claude Code/)).toBeVisible();
  press("이 내용으로 시작");
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]).toHaveProperty("handover", true);
  expect(wire.starts()[0]?.prompt).toContain("선택한 로그");
  expect(plainInstruction(String(wire.starts()[0]?.prompt))).toBe("원인을 알려줘");
  expect(wire.starts()[0]).not.toHaveProperty("context");
  await act(async () => wire.reply("agents.start", task("created", "preparing")));
  await waitFor(() => expect(wire.requests("agents.link_task")).toHaveLength(1));
  expect(wire.request("agents.link_task").params).toEqual({ id: "created", origin: "other", kind: "side" });
  await act(async () => wire.fail("agents.link_task"));
  press("연결만 다시 저장");
  await waitFor(() => expect(wire.requests("agents.link_task")).toHaveLength(2));
  await act(async () => wire.reply("agents.link_task", { rev: "5" }));
  await waitFor(() => expect(created).toHaveBeenCalledWith("created"));
  expect(wire.starts()).toHaveLength(1);
});
test("a saved bundle with unreadable contents can be removed using its current header", async () => {
  const wire = await setup(true);
  await screen.findByText(/저장한 자료를 다시 확인하세요/);
  fireEvent.click(screen.getByText("선택한 자료 묶음 저장·관리"));
  expect(button("새 작업 만들기")).toBeDisabled();
  press("묶음 삭제");
  press("삭제");
  await waitFor(() => expect(wire.requests("agents.delete_bundle")).toHaveLength(1));
  expect(wire.request("agents.delete_bundle").params).toEqual({ id: "mine", version: 4 });
  expect(wire.requests("agents.save_bundle")).toHaveLength(0);
});
test("forgetting a parent detaches a saved side question without losing the user's prompt", () => {
  const own = {
    ...detached({ prompt: "직접 쓴 글", title: "질문" }),
    context: { kind: "side" as const, origin: "parent", sources: [ref] },
  };
  useStartDraft.getState().save(own);
  forgetStart(new Set(["else"]));
  expect(readStart()?.context).toBeDefined();
  forgetStart(new Set(["parent"]));
  expect(readStart()?.context).toBeUndefined();
  expect(readStart()?.prompt).toBe("직접 쓴 글");
  expect(readStart()?.requestId).not.toBe(own.requestId);
});
test("a newly registered secret cannot enter a persisted side draft", async () => {
  const wire = await setup();
  wire.answers["secrets.mask"] = () => ({ result: { text: "[REDACTED]", count: 1 } });
  press("보조 질문");
  expect(await screen.findByText(/가려야 할 내용이 바뀌었습니다/)).toBeVisible();
  expect(useAgentsUi.getState().creating).toBe(false);
  expect(draftOf("side").text).toBe("보조 질문의 미전송 글");
  expect(localStorage.getItem("devbox.startDraft") ?? "").not.toContain("선택한 로그");
});
test("return to a conversation keeps the old text and attaches sources for the final check", async () => {
  const wire = await setup();
  wire.answers["agents.get"] = () => ({ result: chatTask("origin") });
  wire.answers["agents.conversation"] = () => ({ result: conversation("origin") });
  press("원래 작업의 지시에 추가");
  await screen.findByRole("button", { name: "초안 끝에 추가" });
  press("초안 끝에 추가");
  await waitFor(() => expect(partsOf("origin").quotes).toHaveLength(1));
  expect(partsOf("origin").quotes[0]).toMatchObject({
    text: ref.excerpt,
    reference: { projectId: ref.projectId, target: ref.target },
  });
  expect(draftOf("origin").text).toBe("원래 작업 초안");
  expect(wire.requests("agents.send")).toHaveLength(0);
});
