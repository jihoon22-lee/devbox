import { webcrypto } from "node:crypto";
import type { QueryClient } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider, useRpcSession } from "../../rpc/RpcProvider";
import { PaneContext } from "../../workbench/pane";
import { ProjectWire } from "../projects/test-wire";
import { useSettingsUi } from "./open";
import { SecretsSettings } from "./SecretsSettings";
import { SettingsPage } from "./SettingsPage";

beforeEach(() => vi.stubGlobal("crypto", webcrypto));
afterEach(() => vi.unstubAllGlobals());

// A click can finish before Web Crypto returns. Control that ordering without a timer.
function holdDigest() {
  let release!: () => void;
  let finish!: () => void;
  const finished = new Promise<void>((resolve) => {
    finish = resolve;
  });
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  vi.stubGlobal("crypto", {
    randomUUID: () => webcrypto.randomUUID(),
    subtle: {
      async digest(...args: Parameters<typeof webcrypto.subtle.digest>) {
        await gate;
        const digest = await webcrypto.subtle.digest(...args);
        finish();
        return digest;
      },
    },
  });
  return () => {
    release();
    return finished;
  };
}

test("settings exposes the secrets settings tab", () => {
  useSettingsUi.getState().setTab("general");
  render(<SettingsPage />);
  expect(screen.getByRole("tab", { name: "비밀" })).toBeInTheDocument();
});

const opened = { locked: false, keyMismatch: false };
const names = [
  { name: "TOKEN", hasValue: true },
  { name: "MISSING", hasValue: false },
];

async function setup(key = opened) {
  const wire = new ProjectWire();
  let cache!: QueryClient;
  function Probe() {
    cache = useRpcSession().qc;
    return null;
  }
  const view = render(
    <RpcProvider client={wire.client}>
      <Probe />
      <SecretsSettings />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("secrets.status")).toHaveLength(1));
  await act(async () => {
    wire.reply("secrets.status", key);
    wire.reply("secrets.list", names);
  });
  await screen.findByText("TOKEN · 이 PC에 값 있음");
  return { wire, view, cache };
}
test("secret values clear on dispatch even on error and never enter lists or query caches", async () => {
  const { wire, cache } = await setup();
  expect(screen.getByText("MISSING · 이 PC에 값 없음")).toBeInTheDocument();
  expect(wire.requests("secrets.export_key")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "TOKEN 값 입력" }));
  const input = screen.getByLabelText("비밀 값");
  expect(input).toHaveAttribute("type", "password");
  fireEvent.change(input, { target: { value: "owned-secret-only" } });
  const release = holdDigest();
  await userEvent.dblClick(screen.getByRole("button", { name: "값 저장" }));
  expect(input).toHaveValue("");
  expect(wire.requests("secrets.set")).toHaveLength(0);
  release();
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(1));
  expect(wire.request("secrets.set").params).toEqual({ name: "TOKEN", value: "owned-secret-only" });
  expect(wire.request("secrets.set").clientRequestId).toEqual(expect.any(String));
  await act(async () => wire.fail("secrets.set"));
  expect(input).toHaveValue("");
  expect(within(screen.getByRole("list", { name: "비밀 이름 목록" })).queryByText("owned-secret-only")).toBeNull();
  expect(
    JSON.stringify(
      cache
        .getQueryCache()
        .getAll()
        .map((q) => q.state.data),
    ),
  ).not.toContain("owned-secret-only");
  expect(cache.getMutationCache().getAll()).toHaveLength(0);
});
test("explicit recovery export stays outside caches and closing or unmounting clears the view", async () => {
  const { wire, cache, view } = await setup();
  expect(wire.requests("secrets.export_key")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "복구 문자열 보기" }));
  expect(wire.requests("secrets.export_key")).toHaveLength(1);
  await act(async () => wire.reply("secrets.export_key", { recovery: "OWND-RECV" }));
  expect(await screen.findByText("OWND-RECV")).toBeInTheDocument();
  expect(
    JSON.stringify(
      cache
        .getQueryCache()
        .getAll()
        .map((q) => q.state.data),
    ),
  ).not.toContain("OWND-RECV");
  await userEvent.click(screen.getByRole("button", { name: "복구 문자열 닫기" }));
  expect(screen.queryByText("OWND-RECV")).toBeNull();
  view.unmount();
});
test("mismatch offers password recovery and confirmed reset while ordinary value writes are blocked", async () => {
  const { wire } = await setup({ locked: true, keyMismatch: true });
  expect(screen.getByText(/비밀 키가 다릅니다/)).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "값 저장" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "복구 문자열 보기" })).toBeDisabled();
  await userEvent.click(screen.getByRole("button", { name: "복구 문자열 입력" }));
  const recovery = screen.getByLabelText("복구 문자열");
  expect(recovery).toHaveAttribute("type", "password");
  fireEvent.change(recovery, { target: { value: "OWND-RECV" } });
  const release = holdDigest();
  await userEvent.click(screen.getByRole("button", { name: "키 복구" }));
  expect(recovery).toHaveValue("");
  expect(wire.requests("secrets.import_key")).toHaveLength(0);
  release();
  await waitFor(() => expect(wire.requests("secrets.import_key")).toHaveLength(1));
  expect(wire.request("secrets.import_key").params).toEqual({ recovery: "OWND-RECV" });
  await act(async () => wire.fail("secrets.import_key"));
  expect(recovery).toHaveValue("");
  await userEvent.click(screen.getByRole("button", { name: "비밀 다시 입력" }));
  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).getByText(/모든 비밀 값을 삭제/)).toBeInTheDocument();
  expect(within(dialog).getByRole("button", { name: "취소" })).toHaveFocus();
  expect(wire.requests("secrets.reset")).toHaveLength(0);
  await userEvent.click(within(dialog).getByRole("button", { name: "취소" }));
  expect(wire.requests("secrets.reset")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "비밀 다시 입력" }));
  const releaseReset = holdDigest();
  await userEvent.dblClick(screen.getByRole("button", { name: "모든 값 초기화" }));
  expect(wire.requests("secrets.reset")).toHaveLength(0);
  releaseReset();
  await waitFor(() => expect(wire.requests("secrets.reset")).toHaveLength(1));
  expect(wire.request("secrets.reset").params).toEqual({});
  await act(async () => wire.reply("secrets.reset", { rev: "2" }));
  expect(await screen.findByText(/초기화했습니다/)).toBeInTheDocument();
  expect(wire.requests("secrets.status").length).toBeGreaterThan(1);
});
test("delete always confirms the selected name and refreshes only after success", async () => {
  const { wire } = await setup();
  await userEvent.click(screen.getByRole("button", { name: "TOKEN 삭제" }));
  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).getByText(/TOKEN의 이 PC 값을 삭제/)).toBeInTheDocument();
  expect(wire.requests("secrets.delete")).toHaveLength(0);
  const release = holdDigest();
  await userEvent.dblClick(within(dialog).getByRole("button", { name: "삭제" }));
  expect(wire.requests("secrets.delete")).toHaveLength(0);
  release();
  await waitFor(() => expect(wire.requests("secrets.delete")).toHaveLength(1));
  expect(wire.request("secrets.delete").params).toEqual({ name: "TOKEN" });
  await act(async () => wire.reply("secrets.delete", { rev: "3" }));
  expect(await screen.findByText("이 PC의 값을 삭제했습니다")).toBeInTheDocument();
  expect(wire.requests("secrets.list").length).toBeGreaterThan(1);
});
test("locked state remains visible without exposing native key metadata", async () => {
  const { wire } = await setup({ locked: true, keyMismatch: false });
  expect(screen.getByText("키 상태: 잠김")).toBeInTheDocument();
  expect(wire.requests("secrets.key_status")).toHaveLength(0);
  expect(screen.queryByText(/키 ID|봉인 blob/)).toBeNull();
});
test("metadata query errors expose a retry without requesting recovery material", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <SecretsSettings />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("secrets.status")).toHaveLength(1));
  await act(async () => {
    wire.fail("secrets.status");
    wire.reply("secrets.list", []);
  });
  expect(await screen.findByRole("alert")).toHaveTextContent("비밀 정보를 불러오지 못했습니다");
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  expect(wire.requests("secrets.status")).toHaveLength(2);
  expect(wire.requests("secrets.export_key")).toHaveLength(0);
  await act(async () => {
    wire.reply("secrets.status", { locked: false, keyMismatch: false });
    wire.reply("secrets.list", []);
  });
  expect(await screen.findByText("키 상태: 열림")).toBeInTheDocument();
});

test.each(["secrets.set", "secrets.import_key", "secrets.delete", "secrets.reset"] as const)(
  "%s reuses only the ambiguous request identity while keeping sensitive inputs empty",
  async (method) => {
    const { wire, cache } = await setup();
    const send = async () => {
      await waitFor(() => expect(screen.getByRole("button", { name: "복구 문자열 입력", hidden: true })).toBeEnabled());
      if (method === "secrets.set") {
        await userEvent.click(screen.getByRole("button", { name: "TOKEN 값 입력" }));
        fireEvent.change(screen.getByLabelText("비밀 값"), { target: { value: "owned-retry-value" } });
        await userEvent.click(screen.getByRole("button", { name: "값 저장" }));
        expect(screen.getByLabelText("비밀 값")).toHaveValue("");
      } else if (method === "secrets.import_key") {
        if (!screen.queryByLabelText("복구 문자열"))
          await userEvent.click(screen.getByRole("button", { name: "복구 문자열 입력" }));
        fireEvent.change(screen.getByLabelText("복구 문자열"), { target: { value: "OWND-RETR" } });
        await userEvent.click(screen.getByRole("button", { name: "키 복구" }));
        expect(screen.getByLabelText("복구 문자열")).toHaveValue("");
      } else {
        if (!screen.queryByRole("dialog"))
          await userEvent.click(
            screen.getByRole("button", { name: method === "secrets.reset" ? "비밀 다시 입력" : "TOKEN 삭제" }),
          );
        await userEvent.click(
          within(screen.getByRole("dialog")).getByRole("button", {
            name: method === "secrets.reset" ? "모든 값 초기화" : "삭제",
          }),
        );
      }
    };
    await send();
    await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
    const first = wire.request(method).clientRequestId;
    await act(async () =>
      wire.deliver({ type: "response", id: wire.request(method, -1).id, error: { code: "connection_lost" } }),
    );
    await send();
    await waitFor(() => expect(wire.requests(method)).toHaveLength(2));
    expect(wire.request(method, -1).clientRequestId).toBe(first);
    expect(wire.request(method, -1).type).toBe("lookup");
    await act(async () => wire.reply(method, { rev: "2" }));
    await send();
    await waitFor(() => expect(wire.requests(method)).toHaveLength(3));
    const afterSuccess = wire.request(method, -1).clientRequestId;
    expect(afterSuccess).not.toBe(first);
    await act(async () => wire.fail(method));
    await send();
    await waitFor(() => expect(wire.requests(method)).toHaveLength(4));
    expect(wire.request(method, -1).clientRequestId).not.toBe(afterSuccess);
    expect(cache.getMutationCache().getAll()).toHaveLength(0);
    expect(
      JSON.stringify(
        cache
          .getQueryCache()
          .getAll()
          .map((query) => query.state.data),
      ),
    ).not.toMatch(/owned-retry-value|OWND-RETR/);
    await act(async () => wire.reply(method, { rev: "3" }));
  },
);

function setupWithoutStatusPolling() {
  // Count only initial, reconnect and result checks, even if the five-second poll would fire.
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  return setup();
}

async function reconnectAfterLostSave(wire: ProjectWire) {
  // A closed transport raises connection_lost locally. Finish both reconnect reads
  // before the next save can trigger its own result_unknown recheck.
  await act(async () => wire.close());
  expect(screen.getByRole("button", { name: "값 저장" })).toBeDisabled();
  await act(async () => wire.connect());
  await waitFor(() => expect(screen.getByRole("button", { name: "값 저장" })).toBeEnabled());
  await waitFor(() => {
    expect(wire.requests("secrets.list")).toHaveLength(2);
    expect(wire.requests("secrets.status")).toHaveLength(2);
  });
  await act(async () => {
    wire.reply("secrets.list", names);
    wire.reply("secrets.status", opened);
  });
}

async function expectResultRecheck(wire: ProjectWire) {
  expect(await screen.findByText(/이전 요청의 결과를 확인하지 못했습니다/)).toBeInTheDocument();
  expect(wire.requests("secrets.set")).toHaveLength(1);
  expect(screen.getByLabelText("비밀 값")).toHaveValue("");
  expect(wire.requests("secrets.list")).toHaveLength(3);
  expect(wire.requests("secrets.status")).toHaveLength(3);
}

test.each(["input", "daemon"] as const)("only changed input starts a new intent after %s changes", async (change) => {
  const { wire } = await setupWithoutStatusPolling();
  await userEvent.click(screen.getByRole("button", { name: "TOKEN 값 입력" }));
  fireEvent.change(screen.getByLabelText("비밀 값"), { target: { value: "owned-first-value" } });
  await userEvent.click(screen.getByRole("button", { name: "값 저장" }));
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(1));
  const first = wire.request("secrets.set").clientRequestId;
  await reconnectAfterLostSave(wire);
  if (change === "daemon") wire.client.daemonId = "new-owned-daemon";
  fireEvent.change(screen.getByLabelText("비밀 값"), {
    target: { value: change === "input" ? "owned-second-value" : "owned-first-value" },
  });
  await userEvent.click(screen.getByRole("button", { name: "값 저장" }));
  if (change === "daemon") {
    await expectResultRecheck(wire);
    return;
  }
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(2));
  expect(wire.request("secrets.set", -1).clientRequestId).not.toBe(first);
  expect(screen.getByLabelText("비밀 값")).toHaveValue("");
  await act(async () => wire.reply("secrets.set", { rev: "2" }));
});

test("a real daemon reset clears secret inputs but retains the uncertain request fingerprint", async () => {
  const { wire } = await setup();
  wire.client.daemonId = "old";
  const save = async () => {
    await userEvent.click(screen.getByRole("button", { name: "TOKEN 값 입력" }));
    fireEvent.change(screen.getByLabelText("비밀 값"), { target: { value: "owned-secret" } });
    await userEvent.click(screen.getByRole("button", { name: "값 저장" }));
  };
  await save();
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(1));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("secrets.list").length).toBeGreaterThan(1));
  await act(async () => {
    wire.reply("secrets.status", { locked: false, keyMismatch: false });
    wire.reply("secrets.list", [{ name: "TOKEN", hasValue: true }]);
  });
  await screen.findByText("TOKEN · 이 PC에 값 있음");
  expect(screen.getByLabelText("비밀 값")).toHaveValue("");
  await save();
  await waitFor(() => expect(screen.getByRole("button", { name: "값 저장" })).toBeEnabled());
  expect(wire.requests("secrets.set")).toHaveLength(1);
  expect(await screen.findByText(/결과를 확인/)).toBeInTheDocument();
});

test("a reset during a pending fingerprint cannot send a secret to the next daemon", async () => {
  const { wire } = await setup();
  wire.client.daemonId = "old-daemon";
  await userEvent.click(screen.getByRole("button", { name: "TOKEN 값 입력" }));
  fireEvent.change(screen.getByLabelText("비밀 값"), { target: { value: "sensitive" } });
  const release = holdDigest();
  await userEvent.click(screen.getByRole("button", { name: "값 저장" }));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("secrets.list").length).toBeGreaterThan(1));
  await act(async () => release());
  expect(wire.requests("secrets.set")).toHaveLength(0);
});

test("an explicit new secret save needs a complete recheck and never reuses cached input", async () => {
  const { wire, cache } = await setupWithoutStatusPolling();
  const fresh = () => screen.queryByRole("button", { name: "새 요청으로 저장" });
  const fill = () => fireEvent.change(screen.getByLabelText("비밀 값"), { target: { value: "owned-confirm-only" } });
  const save = () => fireEvent.click(screen.getByRole("button", { name: "값 저장" }));
  fireEvent.click(screen.getByRole("button", { name: "MISSING 값 입력" }));
  fill();
  save();
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(1));
  const first = wire.request("secrets.set");
  await reconnectAfterLostSave(wire);
  wire.client.daemonId = "next";
  fill();
  save();
  await expectResultRecheck(wire);
  expect(fresh()).toBeNull();
  await act(async () => wire.reply("secrets.list", [{ name: "MISSING", hasValue: false }]));
  expect(fresh()).toBeNull();
  await act(async () => wire.reply("secrets.status", { locked: false, keyMismatch: false }));
  await waitFor(() => expect(fresh()).toBeDisabled());
  fill();
  await waitFor(() => expect(fresh()).toBeEnabled());
  expect(wire.requests("secrets.set")).toHaveLength(1);
  fireEvent.click(fresh()!);
  expect(screen.getByLabelText("비밀 값")).toHaveValue("");
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(2));
  const next = wire.request("secrets.set", -1);
  expect(next.type).toBe("request");
  expect(next.params).toEqual(first.params);
  expect(next.clientRequestId).not.toBe(first.clientRequestId);
  await act(async () => wire.reply("secrets.set", { rev: "5" }));
  expect(await screen.findByText("값을 저장했습니다")).toBeInTheDocument();
  expect(fresh()).toBeNull();
  expect(cache.getMutationCache().getAll()).toHaveLength(0);
  expect(
    JSON.stringify(
      cache
        .getQueryCache()
        .getAll()
        .map((q) => q.state.data),
    ),
  ).not.toContain("owned-confirm-only");
  expect(document.body).not.toHaveTextContent("owned-confirm-only");
});

test("a failed recheck never offers a new secret save, nor does a confirmed existing value", async () => {
  const { wire } = await setup();
  fireEvent.click(screen.getByRole("button", { name: "MISSING 값 입력" }));
  fireEvent.change(screen.getByLabelText("비밀 값"), { target: { value: "owned-unknown-value" } });
  fireEvent.click(screen.getByRole("button", { name: "값 저장" }));
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(1));
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("secrets.set").id, error: { code: "result_unknown" } }),
  );
  await waitFor(() => expect(wire.requests("secrets.list")).toHaveLength(2));
  await act(async () => {
    wire.reply("secrets.list", []);
    wire.fail("secrets.status");
  });
  fireEvent.click(await screen.findByRole("button", { name: "다시 시도" }));
  await act(async () => {
    wire.reply("secrets.list", [{ name: "MISSING", hasValue: true }]);
    wire.reply("secrets.status", { locked: false, keyMismatch: false });
  });
  await screen.findByText("MISSING · 이 PC에 값 있음");
  expect(screen.queryByRole("button", { name: "새 요청으로 저장" })).toBeNull();
  expect(wire.requests("secrets.set")).toHaveLength(1);
});

test.each(["new value", "reconnect", "changed input"])(
  "a pending fingerprint never sends a stale explicit save after %s",
  async (change) => {
    const { wire, cache } = await setup();
    const fill = (value: string) => fireEvent.change(screen.getByLabelText("비밀 값"), { target: { value } });
    fireEvent.click(screen.getByRole("button", { name: "MISSING 값 입력" }));
    fill("owned-value");
    fireEvent.click(screen.getByRole("button", { name: "값 저장" }));
    await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(1));
    await act(async () =>
      wire.deliver({ type: "response", id: wire.request("secrets.set").id, error: { code: "result_unknown" } }),
    );
    await waitFor(() => expect(wire.requests("secrets.list")).toHaveLength(2));
    await act(async () => {
      wire.reply("secrets.list", [{ name: "MISSING", hasValue: false }]);
      wire.reply("secrets.status", { locked: false, keyMismatch: false });
    });
    const fresh = await screen.findByRole("button", { name: "새 요청으로 저장" });
    const release = holdDigest();
    fill(change === "changed input" ? "different-fixture" : "owned-value");
    fireEvent.click(fresh);
    expect(screen.getByLabelText("비밀 값")).toHaveValue("");
    if (change === "new value") {
      act(() => {
        cache.setQueryData(["secrets.list", {}], [{ name: "MISSING", hasValue: true }]);
      });
    } else if (change === "reconnect") {
      await act(async () => wire.close());
      await act(async () => wire.connect());
      await waitFor(() => expect(wire.requests("secrets.list")).toHaveLength(3));
      await act(async () => {
        wire.reply("secrets.list", []);
        wire.reply("secrets.status", { locked: false, keyMismatch: false });
      });
    }
    await act(async () => release());
    await waitFor(() => expect(screen.getByRole("button", { name: "값 저장" })).toBeEnabled());
    expect(wire.requests("secrets.set")).toHaveLength(1);
    expect(cache.getMutationCache().getAll()).toHaveLength(0);
  },
);

test("a hidden pane keeps only the uncertain secret identity through a daemon restart", async () => {
  const wire = new ProjectWire();
  const info = { id: 9414, key: "page:9414", active: true, holdsFocus: () => true };
  const page = (shown: boolean) => (
    <RpcProvider client={wire.client}>
      {shown && (
        <PaneContext.Provider value={info}>
          <SecretsSettings />
        </PaneContext.Provider>
      )}
    </RpcProvider>
  );
  const read = async (times: number) => {
    await waitFor(() => expect(wire.requests("secrets.list")).toHaveLength(times));
    await act(async () => {
      wire.reply("secrets.list", []);
      wire.reply("secrets.status", { locked: false, keyMismatch: false });
    });
    await screen.findByLabelText("비밀 값");
  };
  const save = () => {
    fireEvent.change(screen.getByLabelText("비밀 값"), { target: { value: "owned-hidden" } });
    fireEvent.click(screen.getByRole("button", { name: "값 저장" }));
  };
  const view = render(page(true));
  await read(1);
  wire.client.daemonId = "previous";
  fireEvent.change(screen.getByLabelText("비밀 이름"), { target: { value: "MISSING" } });
  save();
  await waitFor(() => expect(wire.requests("secrets.set")).toHaveLength(1));
  view.rerender(page(false));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  view.rerender(page(true));
  await read(2);
  expect(screen.getByLabelText("비밀 값")).toHaveValue("");
  expect(screen.getByLabelText("비밀 이름")).toHaveValue("MISSING");
  save();
  await read(3);
  expect(await screen.findByRole("button", { name: "새 요청으로 저장" })).toBeDisabled();
  expect(wire.requests("secrets.set")).toHaveLength(1);
});
