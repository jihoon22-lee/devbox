import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { useSendToNote } from "../../notes/sendToNote";
import { ProjectWire } from "../../projects/test-wire";
import { runFixture } from "../../runs/test-wire";
import { formatInstruction } from "../context/model";
import type { AgentTask } from "../model";
import { instructionOf, referenceFields, terminalText } from "../quotes/quote";
import { chatTask, task } from "../test-fixtures";
import { Records } from "./Records";

const source = {
  kind: "file" as const,
  target: "src/a",
  start: 1,
  end: 2,
  revision: "unknown",
  excerpt: "비밀 인용",
  projectId: "a",
  task: "target",
};
const chosen = { id: "mine", version: 2, name: "기존 자료", projectId: "a", count: 1 };
const run = { ...runFixture, id: "r1", agentId: "one", projectId: "a", kind: "task", defId: "unit" };
class Wire extends ProjectWire {
  item: AgentTask = { ...chatTask("one", "closed"), prompt: "비밀 지시", delegatedBy: "private-parent" };
  answer = "비밀 답변";
  turn: string | null = "g1-t1";
  change = 1;
  locked = false;
  evidenceOwner = "one";
  origin = "a";
  workflowVersion = 2;
  pages = false;
  linkedTask = "one";
  override send(frame: Uint8Array) {
    super.send(frame);
    const { method, id, params } = this.sent.at(-1)!;
    let result: unknown;
    switch (method) {
      case "agents.get":
        result = this.item;
        break;
      case "workflows.run":
        result = {
          id: (params as { id: string }).id,
          definition: {
            id: "236dab39-ccef-47bd-b254-daacc249fe05",
            version: this.workflowVersion,
            name: "고친 뒤 검토",
            steps: [],
          },
          steps: [{ task: this.linkedTask }],
        };
        break;
      case "workflows.list": {
        const older = (params as { before: string | null }).before;
        result = {
          definitions: [],
          runs: [
            {
              id: older ? "earlier-run" : "owned-run",
              definition: {
                id: "236dab39-ccef-47bd-b254-daacc249fe05",
                version: this.workflowVersion,
                name: "고친 뒤 검토",
              },
              change: 7,
              awaiting: 0,
              state: "completed",
              updatedMs: 1,
            },
          ],
          next: !older && this.pages ? "owned-run" : null,
          rev: "8",
        };
        break;
      }
      case "agents.outline":
        result = {
          rows: [
            { position: 42, kind: "answer", label: "감춘 요약", atMs: 1 },
            { position: 41, kind: "user", label: "", atMs: 1 },
          ],
          before: 20,
        };
        break;
      case "agents.timeline":
        result = {
          items: [
            { position: 42, turn: this.turn, open: false, body: { kind: "answer", text: this.answer, questions: [] } },
          ],
          change: this.change,
          more: true,
        };
        break;
      case "agents.bundles":
        result = { items: [chosen, { ...chosen, name: "다른 프로젝트", projectId: "b", id: "theirs" }] };
        break;
      case "agents.bundle":
        result = {
          ...chosen,
          recipe: { instruction: "옛 구성", profile: "other" },
          sources: [{ ...source, projectId: this.origin }],
        };
        break;
      case "agents.criteria":
        result = {
          id: "one",
          version: 1,
          closedMs: null,
          items: [
            { label: "수동", source: { kind: "manual", checked: true }, status: "passed", resultMark: "receipt" },
            { label: "검토", source: { kind: "review", reviewed: true }, status: "passed" },
          ],
        };
        break;
      case "runtime.runs":
        result = { items: [run] };
        break;
      case "runtime.evidence":
        result = {
          run: { ...run, agentId: this.evidenceOwner },
          validity: "unknown",
          unresolved: [],
          historyLimited: false,
        };
        break;
      case "secrets.mask": {
        if (this.locked) {
          queueMicrotask(() => this.deliver({ type: "response", id, error: { code: "secrets_locked" } }));
          return;
        }
        const { text } = params as { text: string };
        result = { text: text.replaceAll("비밀", "[REDACTED]"), count: Number(text.includes("비밀")) };
        break;
      }
      case "agents.save_bundle":
        result = { ...chosen, version: 1 };
        break;
      default:
        return;
    }
    queueMicrotask(() => this.deliver({ type: "response", id, result }));
  }
}

afterEach(() => {
  cleanup();
  useSendToNote.setState({ parcel: undefined });
});
const press = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
async function setup(terminal = false) {
  const wire = new Wire();
  if (terminal) wire.item = { ...task("one"), prompt: "비밀 지시", sessionId: "sensitive-session" };
  render(
    <RpcProvider client={wire.client}>
      <Records task={wire.item} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return wire;
}

test("an older workflow is verified by its own id and cannot lose its task link before saving", async () => {
  const wire = await setup(true);
  wire.pages = true;
  press("작업 구성 저장");
  fireEvent.click(await screen.findByRole("button", { name: "이전 워크플로 보기" }));
  await waitFor(() =>
    expect(screen.getByLabelText("워크플로 구성").querySelector('option[value="earlier-run"]')).not.toBeNull(),
  );
  fireEvent.change(screen.getByLabelText("워크플로 구성"), { target: { value: "earlier-run" } });
  fireEvent.change(screen.getByLabelText("구성 이름"), { target: { value: "이전 작업" } });
  fireEvent.change(screen.getByLabelText("지시"), { target: { value: "prompt" } });
  press("미리보기");
  await screen.findByLabelText("구성 미리보기");
  expect(wire.request("workflows.run").params).toEqual({ id: "earlier-run" });
  wire.linkedTask = "not-this-task";
  press("구성 저장");
  await screen.findByText("작업과 연결된 워크플로를 다시 확인하세요.");
  expect(wire.requests("agents.save_bundle")).toHaveLength(0);
});
test("reusing a workflow saves only the selected immutable revision without preauthorizing another run", async () => {
  const wire = await setup(true);
  press("작업 구성 저장");
  const workflow = await screen.findByLabelText("워크플로 구성");
  expect(workflow).toHaveValue("");
  fireEvent.change(workflow, { target: { value: "owned-run" } });
  fireEvent.change(screen.getByLabelText("구성 이름"), { target: { value: "검토 구성" } });
  fireEvent.change(screen.getByLabelText("지시"), { target: { value: "prompt" } });
  press("미리보기");
  expect(await screen.findByLabelText("구성 미리보기")).toHaveTextContent("고친 뒤 검토 · 버전 2");
  press("구성 저장");
  await waitFor(() => expect(wire.requests("agents.save_bundle")).toHaveLength(1));
  expect(wire.request("agents.save_bundle").params).toMatchObject({
    recipe: { workflowId: "236dab39-ccef-47bd-b254-daacc249fe05#2" },
  });
  expect(JSON.stringify(wire.request("agents.save_bundle").params)).not.toContain("owned-run");
  expect(wire.requests("workflows.start")).toHaveLength(0);
  expect(wire.requests("workflows.confirm")).toHaveLength(0);
});

test("a closed task reads only the selected answer, checks it again and opens the existing note handoff", async () => {
  const wire = await setup();
  expect(wire.requests("agents.bundles")).toHaveLength(0);
  expect(wire.requests("agents.outline")).toHaveLength(0);
  press("개발 기록");
  fireEvent.click(await screen.findByLabelText("최근 답변 포함"));
  fireEvent.change(screen.getByLabelText("지시"), { target: { value: "prompt" } });
  expect(screen.queryByText("감춘 요약")).toBeNull();
  expect(wire.requests("agents.timeline")).toHaveLength(0);
  expect(wire.requests("agents.bundle")).toHaveLength(0);
  fireEvent.change(screen.getByLabelText("사용자 메모"), { target: { value: "비밀 메모" } });
  press("미리보기");
  const text = await screen.findByLabelText("기록 미리보기");
  expect(text).toHaveTextContent("[REDACTED] 지시");
  expect(text).toHaveTextContent("[REDACTED] 메모");
  expect(text).toHaveTextContent("[REDACTED] 답변");
  expect(wire.request("agents.timeline").params).toEqual({ id: "one", before: 43, limit: 1 });
  expect(wire.requests("runtime.evidence")).toHaveLength(0);
  expect(useSendToNote.getState().parcel).toBeUndefined();
  wire.answer = "바뀐 답변";
  fireEvent.click(screen.getByLabelText("확인이 필요한 내용을 검토했습니다"));
  press("노트로 보내기");
  expect(await screen.findByRole("alert")).toHaveTextContent("바뀌었");
  expect(screen.getByLabelText("기록 미리보기")).toHaveTextContent("바뀐 답변");
  expect(useSendToNote.getState().parcel).toBeUndefined();
  expect(screen.getByRole("button", { name: "노트로 보내기" })).toBeDisabled();
  fireEvent.click(screen.getByLabelText("확인이 필요한 내용을 검토했습니다"));
  press("노트로 보내기");
  await waitFor(() => expect(useSendToNote.getState().parcel?.text).toContain("바뀐 답변"));
  const parcel = useSendToNote.getState().parcel!;
  expect(parcel.text).not.toMatch(/비밀|private-parent|옛 구성|unit/);
  expect(await parcel.sources).toEqual([expect.objectContaining({ kind: "task", id: "one" })]);
  expect(wire.requests("agents.save_bundle")).toHaveLength(0);
});

test("only acknowledged stored excerpts are copied, without prior grants or receipt marks", async () => {
  const wire = await setup(true);
  press("작업 구성 저장");
  const list = await screen.findByLabelText("참고 자료 묶음");
  expect(screen.queryByText(/다른 프로젝트/)).toBeNull();
  expect(wire.requests("agents.bundle")).toHaveLength(0);
  fireEvent.change(list, { target: { value: "mine" } });
  expect(screen.getByLabelText("같은 도구 사용")).not.toBeChecked();
  expect(screen.getByLabelText("완료 조건 포함")).not.toBeChecked();
  fireEvent.click(screen.getByLabelText("같은 도구 사용"));
  fireEvent.click(screen.getByLabelText("완료 조건 포함"));
  fireEvent.change(screen.getByLabelText("지시"), { target: { value: "prompt" } });
  fireEvent.change(screen.getByLabelText("구성 이름"), { target: { value: "나의 구성" } });
  fireEvent.change(screen.getByLabelText("검사 정의 추가"), { target: { value: "r1" } });
  press("미리보기");
  expect(await screen.findByLabelText("구성 미리보기")).toHaveTextContent("[REDACTED] 인용");
  expect(screen.getByRole("button", { name: "구성 저장" })).toBeDisabled();
  fireEvent.click(screen.getByLabelText("확인이 필요한 내용을 검토했습니다"));
  press("구성 저장");
  await waitFor(() => expect(wire.requests("agents.save_bundle")).toHaveLength(1));
  const sent = wire.request("agents.save_bundle").params;
  expect(sent).toEqual({
    id: expect.any(String),
    projectId: "a",
    version: 0,
    name: "나의 구성",
    sources: [{ ...source, excerpt: "[REDACTED] 인용", masked: 1 }],
    recipe: {
      instruction: "[REDACTED] 지시",
      workflowId: null,
      profile: "claude",
      criteria: [
        { label: "수동", source: { kind: "manual", checked: false } },
        { label: "검토", source: { kind: "review", reviewed: false } },
        { label: expect.any(String), source: { kind: "check", definition: "unit" } },
      ],
    },
  });
  expect(wire.requests("agents.timeline")).toHaveLength(0);
  expect(wire.requests("agents.outline")).toHaveLength(0);
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("a locked store and another pending note both leave the original note intact", async () => {
  const wire = await setup();
  press("개발 기록");
  await screen.findByLabelText("최근 답변 포함");
  wire.locked = true;
  press("미리보기");
  expect(await screen.findByRole("alert")).toBeVisible();
  expect(screen.queryByLabelText("기록 미리보기")).toBeNull();
  wire.locked = false;
  press("미리보기");
  await screen.findByLabelText("기록 미리보기");
  await act(async () => useSendToNote.setState({ parcel: { text: "원래 글", sources: Promise.resolve([]) } }));
  press("노트로 보내기");
  expect(await screen.findByRole("alert")).toHaveTextContent("먼저 열어 둔");
  expect(useSendToNote.getState().parcel?.text).toBe("원래 글");
  expect(screen.getByLabelText("기록 미리보기")).toBeVisible();
});

test("the selected run is verified again before a note, rejecting a replaced owner", async () => {
  const wire = await setup(true);
  press("개발 기록");
  fireEvent.change(await screen.findByLabelText("실행"), { target: { value: "r1" } });
  fireEvent.click(screen.getByLabelText("검증 근거 포함"));
  fireEvent.click(screen.getByLabelText("미해결 실패 포함"));
  press("미리보기");
  expect(await screen.findByLabelText("기록 미리보기")).toHaveTextContent("검증 근거 · 검사 중");
  expect(wire.request("runtime.runs").params).toEqual({ projectId: "a", agentId: "one", limit: 20 });
  expect(wire.request("runtime.evidence").params).toEqual({ runId: "r1" });
  fireEvent.click(screen.getByLabelText("확인이 필요한 내용을 검토했습니다"));
  wire.evidenceOwner = "another";
  press("노트로 보내기");
  expect(await screen.findByRole("alert")).toHaveTextContent("실행이 바뀌었습니다");
  expect(useSendToNote.getState().parcel).toBeUndefined();
});

test("an oversized answer is refused without fragmenting it before masking", async () => {
  const wire = await setup();
  wire.answer = "가".repeat(22_000) + "비밀";
  press("개발 기록");
  fireEvent.click(await screen.findByLabelText("최근 답변 포함"));
  press("미리보기");
  expect(await screen.findByRole("alert")).toHaveTextContent("64 KiB");
  expect(wire.request("secrets.mask").params).toMatchObject({ text: expect.stringContaining(wire.answer) });
  expect(useSendToNote.getState().parcel).toBeUndefined();
});

test("a reconnect preserves a typed memo and requires a new review", async () => {
  const wire = await setup();
  press("개발 기록");
  fireEvent.change(await screen.findByLabelText("사용자 메모"), { target: { value: "로컬 메모" } });
  press("미리보기");
  await screen.findByLabelText("기록 미리보기");
  await act(async () => wire.close());
  expect(await screen.findByText("다시 연결한 뒤 확인하세요.")).toBeVisible();
  expect(screen.queryByLabelText("기록 미리보기")).toBeNull();
  await act(async () => wire.connect());
  expect(await screen.findByLabelText("사용자 메모")).toHaveValue("로컬 메모");
  expect(useSendToNote.getState().parcel).toBeUndefined();
});

test("a saved collection reveals the project of each excerpt and requires review when it differs", async () => {
  const wire = await setup();
  wire.origin = "another-project";
  press("개발 기록");
  fireEvent.change(await screen.findByLabelText("참고 자료 묶음"), { target: { value: "mine" } });
  press("미리보기");
  expect(await screen.findByLabelText("기록 미리보기")).toHaveTextContent("프로젝트 another-project");
  expect(screen.getByText(/다른 프로젝트에서 가져온/)).toBeVisible();
  expect(screen.getByRole("button", { name: "노트로 보내기" })).toBeDisabled();
});

test("a recipe separates attached material from the original instruction", async () => {
  const wire = await setup(true);
  wire.item.prompt = formatInstruction("수정할 지시", {
    kind: "new",
    sources: [{ ...source, excerpt: "제외할 예전 인용" }],
  });
  press("작업 구성 저장");
  fireEvent.change(await screen.findByLabelText("구성 이름"), { target: { value: "다음 구성" } });
  fireEvent.change(screen.getByLabelText("지시"), { target: { value: "prompt" } });
  press("미리보기");
  const preview = await screen.findByLabelText("구성 미리보기");
  expect(preview).toHaveTextContent("수정할 지시");
  expect(preview).not.toHaveTextContent("제외할 예전 인용");
  expect(screen.getByText(/이전 지시에 붙인 참고 자료를 분리/)).toBeVisible();
  expect(wire.requests("agents.bundle")).toHaveLength(0);
});

test("a saved instruction keeps comments but not the source text of ordinary and mixed quotes", async () => {
  const wire = await setup(true);
  wire.item.prompt = instructionOf("사용자 지시 원문", [
    {
      id: "file",
      atMs: 1,
      source: { kind: "file", path: "hidden.dat" },
      text: "이전 파일 내용\n```\n끝",
      masked: 0,
      note: "일반 의견",
    },
    { id: "ref", atMs: 2, ...referenceFields(source), note: "자료 의견" },
    {
      id: "log",
      atMs: 3,
      source: { kind: "log", title: "earlier-job" },
      text: "이전 작업 로그",
      masked: 0,
      note: "마지막 의견",
    },
  ]);
  press("작업 구성 저장");
  fireEvent.change(await screen.findByLabelText("구성 이름"), { target: { value: "다음 구성" } });
  fireEvent.change(screen.getByLabelText("지시"), { target: { value: "prompt" } });
  press("미리보기");
  const preview = await screen.findByLabelText("구성 미리보기");
  for (const text of ["사용자 지시 원문", "일반 의견", "자료 의견", "마지막 의견"])
    expect(preview).toHaveTextContent(text);
  for (const text of ["이전 파일 내용", "hidden.dat", source.excerpt, "이전 작업 로그", "earlier-job"])
    expect(preview).not.toHaveTextContent(text);
});

test("a terminal follow-up excludes ranged and whole-file quotes by default when saving a recipe", async () => {
  const wire = await setup(true);
  const range = terminalText({ kind: "file", path: "a`b.ts", from: 1, to: 3 }, "첫 줄\n```\n이전 코드");
  const file = terminalText({ kind: "file", path: "input.txt" }, "이전 파일\u0007");
  const text = "원래 지시\n" + range + "사이 의견\n" + file + "마지막 의견";
  wire.item.followUps = [{ atMs: 1, text, delivery: "delivered" }];
  press("작업 구성 저장");
  fireEvent.change(await screen.findByLabelText("구성 이름"), { target: { value: "다음 구성" } });
  fireEvent.change(screen.getByLabelText("지시"), { target: { value: "followUp" } });
  press("미리보기");
  const preview = await screen.findByLabelText("구성 미리보기");
  expect(preview).toHaveTextContent("원래 지시 사이 의견 마지막 의견");
  expect(preview).not.toHaveTextContent(/a`b\.ts|input\.txt|이전 코드|이전 파일|제어 문자/);
  fireEvent.click(screen.getByLabelText("확인이 필요한 내용을 검토했습니다"));
  press("구성 저장");
  await waitFor(() => expect(wire.requests("agents.save_bundle")).toHaveLength(1));
  expect(wire.request("agents.save_bundle").params).toMatchObject({
    recipe: { instruction: "원래 지시\n사이 의견\n마지막 의견" },
  });
});

test("including a terminal code example requires an explicit choice for that same follow-up", async () => {
  const wire = await setup(true);
  const mixed = instructionOf("", [
    { id: "file", atMs: 1, source: { kind: "file", path: "old.ts" }, text: "이전 원문", masked: 0, note: "내 의견" },
    { id: "ref", atMs: 2, ...referenceFields(source), note: "참고 의견" },
  ]);
  const text = "직접 쓴 예시\n" + terminalText({ kind: "file", path: "예시" }, "비밀 코드") + mixed;
  wire.item.followUps = [{ atMs: 1, text, delivery: "delivered" }];
  press("개발 기록");
  const select = await screen.findByLabelText("지시");
  const label = "터미널 인용으로 보이는 제목과 코드 포함";
  fireEvent.change(select, { target: { value: "followUp" } });
  expect(screen.getByLabelText(label)).not.toBeChecked();
  fireEvent.click(screen.getByLabelText(label));
  fireEvent.change(select, { target: { value: "prompt" } });
  expect(screen.queryByLabelText(label)).toBeNull();
  fireEvent.change(select, { target: { value: "followUp" } });
  expect(screen.getByLabelText(label)).not.toBeChecked();
  fireEvent.click(screen.getByLabelText(label));
  press("미리보기");
  const preview = await screen.findByLabelText("기록 미리보기");
  expect(preview).toHaveTextContent("[REDACTED] 코드");
  expect(preview).toHaveTextContent("내 의견");
  expect(preview).toHaveTextContent("참고 의견");
  expect(preview).not.toHaveTextContent(/비밀|old\.ts|이전 원문|인용/);
  wire.item = { ...wire.item, followUps: [{ atMs: 2, text: text.replace("비밀", "다른"), delivery: "delivered" }] };
  fireEvent.click(screen.getByLabelText("확인이 필요한 내용을 검토했습니다"));
  press("노트로 보내기");
  await screen.findByRole("alert");
  expect(screen.queryByText(/다른 코드/)).toBeNull();
  expect(useSendToNote.getState().parcel).toBeUndefined();
});

test("refreshing the picker never reselects an excluded instruction", async () => {
  const wire = await setup();
  wire.item.prompt = "";
  press("개발 기록");
  const select = await screen.findByLabelText("지시");
  expect(select).toHaveValue("none");
  fireEvent.change(select, { target: { value: "user" } });
  fireEvent.change(select, { target: { value: "none" } });
  press("목록 다시 읽기");
  await waitFor(() => expect(wire.requests("agents.outline")).toHaveLength(2));
  expect(await screen.findByLabelText("지시")).toHaveValue("none");
  press("미리보기");
  expect(await screen.findByLabelText("기록 미리보기")).not.toHaveTextContent("지시");
  expect(wire.requests("agents.timeline")).toHaveLength(0);
});

test("an automatic cut title stays out of a note when the instruction is excluded", async () => {
  const wire = await setup(true);
  const prefix = "fixture-only-text".repeat(4).slice(0, 59);
  wire.item.title = `${prefix}…`;
  wire.item.prompt = `${prefix} excluded instruction`;
  press("개발 기록");
  expect(await screen.findByLabelText("지시")).toHaveValue("none");
  press("미리보기");
  const preview = await screen.findByLabelText("기록 미리보기");
  expect(preview).not.toHaveTextContent(prefix);
  expect(preview).not.toHaveTextContent("excluded instruction");
  press("노트로 보내기");
  await waitFor(() => expect(useSendToNote.getState().parcel).toBeDefined());
  const parcel = useSendToNote.getState().parcel!;
  expect(parcel.text).not.toContain(prefix);
  expect(JSON.stringify(wire.requests("secrets.mask"))).not.toContain(prefix);
  expect(await parcel.sources).toEqual([{ kind: "task", id: "one", label: wire.item.title }]);
});

test.each([
  ["하위 작업의 회신", null],
  ["중단 직전의 일부 답변", "g1-t2"],
  ["실패 직전의 일부 답변", "g1-t3"],
] as const)("a closed row without a success receipt is not a final result · %s", async (text, turn) => {
  const wire = await setup();
  wire.item = chatTask("one", "idle");
  wire.answer = text;
  wire.turn = turn;
  press("개발 기록");
  const option = await screen.findByLabelText("최근 답변 포함");
  expect(option).not.toBeChecked();
  fireEvent.click(option);
  press("미리보기");
  const preview = await screen.findByLabelText("기록 미리보기");
  expect(preview).toHaveTextContent(text);
  expect(preview).toHaveTextContent("최근 답변 · 완료 여부 미확인");
  expect(preview).not.toHaveTextContent("최종 답변");
  expect(screen.getByRole("button", { name: "노트로 보내기" })).toBeDisabled();
  fireEvent.click(screen.getByLabelText("확인이 필요한 내용을 검토했습니다"));
  wire.change++;
  press("노트로 보내기");
  expect(await screen.findByRole("alert")).toHaveTextContent("바뀌었");
  expect(useSendToNote.getState().parcel).toBeUndefined();
});
