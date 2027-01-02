import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { SemanticComparison } from "./SemanticComparison";

const left = { id: "a", path: "src/core.rs", expect: "first" };
const right = { ...left, id: "b", expect: "second" };
const workDigest = "1".repeat(64);
const definitionDigest = "2".repeat(64);
const referenceDigest = "ab".repeat(32);
const sample = (id: string, base = "shared") => ({
  id,
  path: left.path,
  workPath: "core.rs",
  workDigest,
  basePath: left.path,
  projectId: "p",
  base,
  reason: null,
  definition: true,
  references: true,
  limited: false,
  symbols: [
    {
      name: "parse",
      beforeName: "parse",
      container: "",
      beforeContainer: "",
      kind: 12,
      change: "changed",
      oldLine: 2,
      line: 5,
      definitions: [{ path: left.path, line: 5, digest: definitionDigest }],
      references: [{ path: "tests/parser.rs", line: 14, digest: referenceDigest }],
    },
  ],
});
async function setup(pair = true) {
  const wire = new ProjectWire();
  const open = vi.fn();
  const ui = (expect = left.expect) => (
    <RpcProvider client={wire.client}>
      <SemanticComparison left={{ ...left, expect }} right={pair ? right : undefined} onOpen={open} />
    </RpcProvider>
  );
  const view = render(ui());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("lsp.semantic")).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "심볼 비교" }));
  await waitFor(() => expect(wire.requests("lsp.semantic")).toHaveLength(1));
  return { wire, open, refresh: () => view.rerender(ui("next")) };
}

test("only a click compares each owned input, with exact shared symbols and real test references", async () => {
  const { wire, open } = await setup();
  expect(wire.request("lsp.semantic").params).toEqual(left);
  await act(async () => wire.reply("lsp.semantic", sample("a")));
  await waitFor(() => expect(wire.requests("lsp.semantic")).toHaveLength(2));
  expect(wire.request("lsp.semantic", 1).params).toEqual(right);
  await act(async () => wire.reply("lsp.semantic", sample("b")));
  expect(await screen.findByText(/같은 심볼 1개/)).toBeVisible();
  const hits = screen.getAllByRole("button", { name: /검사 후보.*tests\/parser.rs.*14/ });
  fireEvent.click(hits[1]!);
  expect(open).toHaveBeenCalledWith("b", "tests/parser.rs", 14, referenceDigest);
  fireEvent.click(screen.getAllByRole("button", { name: /작업 파일.*core\.rs.*5/ })[0]!);
  expect(open).toHaveBeenCalledWith("a", "core.rs", 5, workDigest);
  fireEvent.click(screen.getAllByRole("button", { name: /정의.*src\/core\.rs.*5/ })[1]!);
  expect(open).toHaveBeenCalledWith("b", "src/core.rs", 5, definitionDigest);
  expect(wire.requests("lsp.install")).toHaveLength(0);
  expect(wire.requests("runtime.start")).toHaveLength(0);
});

test("a missing or malformed file digest never enables navigation using the task fingerprint alone", async () => {
  const { wire, open } = await setup(false);
  const report = sample("a");
  await act(async () =>
    wire.reply("lsp.semantic", {
      ...report,
      workDigest: null,
      symbols: [
        {
          ...report.symbols[0],
          definitions: [{ path: "generated/model.ts", line: 5 }],
          references: [{ path: "tests/model.ts", line: 6, digest: "A".repeat(64) }],
        },
      ],
    }),
  );
  expect(await screen.findByText(/수정.*parse/)).toBeVisible();
  expect(screen.queryByRole("button", { name: /작업 파일|정의|검사 후보/ })).toBeNull();
  expect(open).not.toHaveBeenCalled();
});

test("different merge bases cannot create a shared symbol claim", async () => {
  const { wire } = await setup();
  await act(async () => wire.reply("lsp.semantic", sample("a")));
  await waitFor(() => expect(wire.requests("lsp.semantic")).toHaveLength(2));
  await act(async () => wire.reply("lsp.semantic", sample("b", "other")));
  expect(await screen.findByText(/비교 기준이 달라/)).toBeVisible();
  expect(screen.queryByText(/같은 심볼 1개/)).toBeNull();
});

test("a stale response cannot reopen a changed comparison or run another server", async () => {
  const { wire, refresh } = await setup(false);
  refresh();
  await act(async () => wire.reply("lsp.semantic", sample("a")));
  expect(screen.queryByText(/parse/)).toBeNull();
  expect(wire.requests("lsp.semantic")).toHaveLength(1);
});

test("an unavailable server leaves the existing file diff as the fallback", async () => {
  const { wire } = await setup(false);
  await act(async () => wire.reply("lsp.semantic", { ...sample("a"), reason: "missingServer", symbols: [] }));
  expect(await screen.findByText(/언어 서버가 설치되어 있지 않습니다.*파일 변경/)).toBeVisible();
  expect(wire.requests("lsp.install")).toHaveLength(0);
});

test("a changed or unowned report cannot link to another working tree", async () => {
  const { wire, open } = await setup(false);
  await act(async () => wire.reply("lsp.semantic", sample("elsewhere")));
  expect(await screen.findByText(/대상이 바뀌었/)).toBeVisible();
  expect(screen.queryByRole("button", { name: /검사 후보/ })).toBeNull();
  expect(open).not.toHaveBeenCalled();
});

test("an offline session drops earlier navigation and never retries a server automatically", async () => {
  const { wire } = await setup(false);
  await act(async () => wire.reply("lsp.semantic", sample("a")));
  await screen.findByRole("button", { name: /검사 후보/ });
  await act(async () => wire.close());
  expect(screen.queryByRole("button", { name: /검사 후보/ })).toBeNull();
  await act(async () => wire.connect());
  await waitFor(() => expect(screen.getByRole("button", { name: "심볼 비교" })).toBeEnabled());
  expect(wire.requests("lsp.semantic")).toHaveLength(1);
});

test("cancelling the first request discards late data and prevents the second server start", async () => {
  const { wire } = await setup();
  fireEvent.click(screen.getByRole("button", { name: "비교 취소" }));
  await act(async () => wire.reply("lsp.semantic", sample("a")));
  expect(wire.requests("lsp.semantic")).toHaveLength(1);
  expect(screen.queryByText(/parse/)).toBeNull();
  expect(screen.getByRole("button", { name: "심볼 비교" })).toBeEnabled();
});

test("rename and deletion share the original symbol, with no invented link for the deleted side", async () => {
  const { wire } = await setup();
  const first = sample("a");
  const second = sample("b");
  await act(async () =>
    wire.reply("lsp.semantic", {
      ...first,
      symbols: [{ ...first.symbols[0], name: "parseNew", change: "renamed" }],
    }),
  );
  await waitFor(() => expect(wire.requests("lsp.semantic")).toHaveLength(2));
  await act(async () =>
    wire.reply("lsp.semantic", {
      ...second,
      references: false,
      limited: true,
      symbols: [{ ...second.symbols[0], change: "removed", line: null, definitions: [], references: [] }],
    }),
  );
  expect(await screen.findByText(/같은 심볼 1개/)).toBeVisible();
  expect(screen.getByText(/이름 변경.*parse.*parseNew/)).toBeVisible();
  expect(screen.getByText(/참조 탐색 미지원/)).toBeVisible();
  expect(screen.getByText(/일부 심볼이나 위치만/)).toBeVisible();
  expect(screen.getAllByRole("button", { name: /작업 파일/ })).toHaveLength(1);
});
