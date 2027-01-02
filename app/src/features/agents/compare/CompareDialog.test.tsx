import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { shelf } from "../context/shelf";
import { StartWire } from "../start/start-wire";
import { chatTask } from "../test-fixtures";
import { useAgentsUi } from "../ui";
import { CompareButton } from "./CompareButton";
import { file, item, proof, revision } from "./comparison-fixture";

beforeAll(async () => {
  await import("./CompareDialog");
}, 30000);
const changed = {
  left: "a",
  right: "b",
  sameRepository: true,
  sameBase: true,
  sharedWorktree: false,
  paths: ["src/build.ts", "other"],
  overlappingPaths: ["src/build.ts"],
  conflictedPaths: ["src/build.ts"],
};
const peers = ["a", "b", "c", "d", "e"].map((id) => ({ ...chatTask(id), title: "비교 작업 " + id }));
const button = (name: string) => screen.getByRole("button", { name });
const press = (name: string) => fireEvent.click(button(name));
afterEach(() => {
  cleanup();
  useAgentsUi.getState().setCreating(false);
});
async function setup() {
  const wire = new StartWire({});
  const a = proof("a", "unit");
  const b = proof("b", "lint", 1);
  wire.answers["agents.list"] = () => ({ result: { items: peers, rev: "1" } });
  wire.answers["agents.compare"] = ({ ids }) => ({
    result: {
      items: (ids as string[]).map((id) => (id === "b" ? item(id, { files: [file({ conflicted: true })] }) : item(id))),
      overlaps: (ids as string[]).length > 1 ? [changed] : [],
    },
  });
  wire.answers["agents.get"] = ({ id }) => ({ result: peers.find((peer) => id === peer.id) });
  wire.answers["agents.usage"] = ({ id }) => ({
    result: {
      tokens: id === "a" ? { input: 24, output: 3, cacheRead: 0, cacheWrite: 0, reportedCostNanoUsd: 2500000 } : null,
      truncated: false,
    },
  });
  wire.answers["agents.conversation"] = ({ id }) => ({
    result: { id, generation: 1, tool: "claude", reported: { model: "test-model" } },
  });
  wire.answers["agents.outline"] = ({ id }) => ({
    result: { rows: [{ kind: "answer", position: 4, label: "요약 " + id, atMs: 3 }] },
  });
  wire.answers["agents.criteria"] = ({ id }) => ({
    result: { id, items: [{ status: "passed", label: "확인 완료", source: { kind: "manual", checked: true } }] },
  });
  wire.answers["agents.timeline"] = ({ id }) => ({
    result: {
      items: [{ position: 4, open: false, turn: "t1", body: { kind: "answer", text: "요약 " + id, questions: [] } }],
    },
  });
  wire.answers["runtime.runs"] = ({ agentId }) => ({ result: { items: [agentId === "a" ? a.run : b.run] } });
  wire.answers["runtime.evidence"] = ({ runId }) => ({ result: runId === a.run.id ? a : b });
  wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
  render(
    <RpcProvider client={wire.client}>
      <CompareButton ids={["a"]} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("agents.compare")).toHaveLength(0);
  press("결과 비교");
  await screen.findByRole("checkbox", { name: /비교 작업 b/ });
  return wire;
}
const select = (id: string) => fireEvent.click(screen.getByRole("checkbox", { name: new RegExp("비교 작업 " + id) }));

test("comparison is on demand and the three overlap facts are separately labelled", async () => {
  const wire = await setup();
  select("b");
  expect(wire.requests("agents.compare")).toHaveLength(0);
  press("선택한 작업 비교");
  expect(await screen.findByText("검사 범위가 다릅니다.")).toBeVisible();
  expect(wire.request("agents.compare").params).toEqual({ ids: ["a", "b"] });
  expect(screen.getByText(/같은 파일 2개/)).toBeVisible();
  expect(screen.getByText(/같은 구간 1개/)).toBeVisible();
  expect(screen.getByText(/Git 충돌 1개/)).toBeVisible();
  expect(screen.getByText("요약 a")).toBeVisible();
  expect(screen.getByText("요약 b")).toBeVisible();
  expect(screen.getByText("USD 0.0025")).toBeVisible();
  expect(screen.getByText(/현재 코드에서 통과/)).toBeVisible();
  expect(screen.getByText(/미해결 실패 1건/)).toBeVisible();
  expect(screen.getAllByText(revision.slice(0, 12))).toHaveLength(2);
  expect(wire.requests("agents.timeline")).toHaveLength(0);
  expect(wire.requests("lsp.semantic")).toHaveLength(0);
  expect(wire.requests("agents.merge")).toHaveLength(0);
  select("c");
  select("d");
  expect(screen.getByRole("checkbox", { name: /비교 작업 e/ })).toBeDisabled();
  expect(screen.queryByText("요약 b")).toBeNull();
});
test("a handover reads only the explicitly chosen answer and opens the material chooser, preserving drafts", async () => {
  const wire = await setup();
  press("선택한 작업 비교");
  await screen.findByText("요약 a");
  press("비교 작업 a 답변 인계");
  await waitFor(() => expect(shelf(wire.client).getState().open).toBeDefined());
  const { items, open } = shelf(wire.client).getState();
  expect(items).toHaveLength(1);
  expect(items[0]?.source).toMatchObject({ task: "a", position: 4, excerpt: "요약 a" });
  expect(open).toMatchObject({ task: "a", selected: items[0]?.key });
  expect(wire.request("agents.timeline").params).toEqual({ id: "a", limit: 1, before: 5 });
  expect(wire.requests("agents.start")).toHaveLength(0);
  expect(wire.requests("agents.send")).toHaveLength(0);
});
test("a disconnected selection discards pending work and cannot initiate an export", async () => {
  const wire = await setup();
  delete wire.answers["agents.compare"];
  press("선택한 작업 비교");
  await waitFor(() => expect(wire.requests("agents.compare")).toHaveLength(1));
  await act(async () => wire.close());
  expect(button("선택한 작업 비교")).toBeDisabled();
  expect(screen.queryByRole("button", { name: /기여 기록/ })).toBeNull();
  expect(wire.requests("agents.get")).toHaveLength(0);
});

test.each([
  { open: true },
  { continuation: "more" },
  { position: 5 },
  { atMs: 6 },
  { body: { kind: "answer", text: "다른 답변", questions: [] } },
])("incomplete or changed answers do not enter the shelf %j", async (changes) => {
  const wire = await setup();
  wire.answers["agents.timeline"] = () => ({
    result: {
      items: [
        {
          position: 4,
          atMs: 3,
          open: false,
          turn: "t1",
          body: { kind: "answer", text: "요약 a", questions: [] },
          ...changes,
        },
      ],
    },
  });
  press("선택한 작업 비교");
  await screen.findByText("요약 a");
  press("비교 작업 a 답변 인계");
  expect(await screen.findByText(/답변을 전부 읽거나/)).toBeVisible();
  expect(shelf(wire.client).getState()).toEqual({ items: [] });
});
test("shared folders warn even if a comparison could not read the base", async () => {
  const wire = await setup();
  wire.answers["agents.compare"] = () => ({
    result: {
      items: [item("a"), item("b", { reason: "missingBase", baseOid: null, files: [] })],
      overlaps: [
        {
          ...changed,
          sharedWorktree: true,
          sameRepository: null,
          sameBase: null,
          paths: [],
          overlappingPaths: [],
          conflictedPaths: [],
        },
      ],
    },
  });
  select("b");
  press("선택한 작업 비교");
  expect(await screen.findByText(/두 작업이 같은 작업 폴더/)).toBeVisible();
  expect(screen.getByText(/구간 비교 생략/)).toBeVisible();
  expect(screen.queryByRole("button", { name: "비교 작업 b 기여 기록" })).toBeNull();
});

test("a hidden or unsupported entry is still counted but is not offered to the language server", async () => {
  const wire = await setup();
  const files = [
    file({ path: ".github/workflows/ci.yml" }),
    file({ path: "README.md" }),
    file({ path: "other-project/test.py", inWorkdir: false }),
    file({ path: "src/test.py" }),
  ];
  wire.answers["agents.compare"] = () => ({ result: { items: [item("a", { files })], overlaps: [] } });
  press("선택한 작업 비교");
  const picker = await screen.findByRole("combobox", { name: /분석할 파일/ });
  expect(picker).toHaveDisplayValue(/src\/test\.py/);
  expect(screen.getAllByRole("option")).toHaveLength(1);
  expect(screen.getAllByText(/README\.md/).length).toBeGreaterThan(0);
  expect(wire.requests("lsp.semantic")).toHaveLength(0);
});
