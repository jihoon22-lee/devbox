import { afterEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { useToasts } from "../../ui";
import { useNotifications } from "../notifications/store";
import { renameNote } from "./renameStatus";
import { NotesWire } from "./test-wire";

afterEach(() => {
  for (const toast of useToasts.getState().items) useToasts.getState().dismiss(toast.id);
  useNotifications.getState().clear();
});

test.each([
  {
    code: "notes.link_scan_incomplete",
    title: "링크를 모두 확인하지 못해 노트를 옮기거나 이름을 바꾸지 않았습니다.",
    body: "파일과 폴더의 읽기 권한, 노트 수(최대 20,000개)를 확인한 뒤 다시 시도해 주세요.",
  },
  {
    code: "internal",
    title: "예상하지 못한 문제가 생겼습니다.",
    body: "진단 ID를 복사해 두면 원인을 찾을 수 있습니다.",
  },
  { code: "notes.invalid_input", title: "노트 요청 입력값을 확인해 주세요.", body: undefined },
  { code: "notes.busy", title: "노트 링크를 고치는 중입니다.", body: "잠시 뒤 다시 시도해 주세요." },
] as const)("a rename refused with $code keeps the note and explains why", async ({ code, title, body }) => {
  const wire = new NotesWire();
  const path = "private/old.md";
  const newPath = "archive/new.md";
  wire.handlers["notes.rename"] = () => {
    throw new RpcError(code, { path: "private/reference.md" });
  };
  wire.client.start();
  try {
    await vi.waitFor(() => expect(wire.client.state).toBe("ready"));
    expect(await renameNote(wire.client, path, newPath)).toBe("kept");
    expect(wire.requests("notes.rename")).toEqual([{ path, newPath, rewriteLinks: true }]);
    expect(wire.requests("notes.rename_status")).toEqual([]);
    const [toast] = useToasts.getState().items;
    expect(useToasts.getState().items).toHaveLength(1);
    expect(toast?.tone).toBe("danger");
    expect(toast?.title).toBe(title);
    expect(toast?.body).toBe(body);
    expect(useNotifications.getState().items).toMatchObject([{ kind: "error", title, body: body ?? "" }]);
    expect(wire.client.state).toBe("ready");
  } finally {
    wire.client.stop();
  }
});

test("a rename that moved the note takes its favourite along", async () => {
  localStorage.setItem(
    "devbox.notes",
    JSON.stringify({ version: 1, vaults: { "/v": { favorites: ["a.md"], recent: [] } } }),
  );
  const wire = new NotesWire();
  wire.handlers["notes.rename"] = () => ({ opId: "1" });
  wire.handlers["notes.rename_status"] = () => ({ state: "done", failed: [], truncated: false, reason: null });
  wire.handlers["system.info"] = () => ({ notesVaultReal: "/v" });
  wire.client.start();
  try {
    await vi.waitFor(() => expect(wire.client.state).toBe("ready"));
    expect(await renameNote(wire.client, "a.md", "b.md")).toBe("moved");
    await vi.waitFor(() =>
      expect(JSON.parse(localStorage.getItem("devbox.notes")!).vaults["/v"].favorites).toEqual(["b.md"]),
    );
  } finally {
    wire.client.stop();
    localStorage.clear();
  }
});
