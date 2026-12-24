import type { RpcClient } from "../../../rpc/client";
import { RpcError } from "../../../rpc/client";
import { task } from "../test-fixtures";
import type { StartDraft } from "./startDraft";
import { defaultPlace, startTarget, workFolderTask } from "./startPlace";

const all = { kind: "all" } as const;
const scopeA = { kind: "project", id: "a" } as const;
const answering = (answer: () => Promise<unknown>) => ({ call: vi.fn(answer) }) as unknown as RpcClient;
const silent = answering(async () => {
  throw new Error("nothing to ask");
});

test("without an active folder a chosen project starts in a work folder and everything else in a new folder", async () => {
  expect(await defaultPlace(silent, null, scopeA)).toEqual({ kind: "worktree", path: "", projectId: "a" });
  expect(await defaultPlace(silent, undefined, all)).toEqual({ kind: "managed", path: "", projectId: null });
  expect(await defaultPlace(silent, null, { kind: "unlinked" })).toEqual({
    kind: "managed",
    path: "",
    projectId: null,
  });
});

test("a folder or the shell's current folder is chosen as it is and linked to the scope's project", async () => {
  expect(await defaultPlace(silent, { kind: "folder", path: "/x" }, scopeA)).toEqual({
    kind: "directory",
    path: "/x",
    projectId: "a",
  });
  const client = answering(async () => ({ path: "/shell/here" }));
  expect(await defaultPlace(client, { kind: "terminal", id: "t1" }, all)).toEqual({
    kind: "directory",
    path: "/shell/here",
    projectId: null,
  });
  expect(client.call).toHaveBeenCalledWith("terminal.current_directory", { id: "t1" });
});

test.each([
  ["an error", async () => Promise.reject(new RpcError("terminal.not_found", { id: "t1" }))],
  ["an empty answer", async () => ({ path: "" })],
])("a shell whose folder cannot be told (%s) leaves the folder empty with the reason", async (_, answer) => {
  const place = await defaultPlace(answering(answer), { kind: "terminal", id: "t1" }, scopeA);
  expect(place).toMatchObject({ kind: "directory", path: "", projectId: "a" });
  expect(place.problem).toBeTruthy();
});

const draft: StartDraft = {
  requestId: "r",
  kind: "managed",
  path: "/x",
  projectId: "a",
  profile: null,
  prompt: "",
  title: "",
  baseBranch: " ",
  branch: null,
};

test("each place sends only what it uses", () => {
  expect(startTarget(draft)).toEqual({ kind: "managed", projectId: "a" });
  expect(startTarget({ ...draft, kind: "directory" })).toEqual({ kind: "directory", path: "/x", projectId: "a" });
  expect(startTarget({ ...draft, kind: "project" })).toEqual({ kind: "project", projectId: "a" });
  expect(startTarget({ ...draft, kind: "worktree" })).toEqual({
    kind: "worktree",
    projectId: "a",
    baseBranch: null,
    branch: null,
  });
  expect(startTarget({ ...draft, kind: "worktree", baseBranch: " dev ", branch: "my-fix" })).toMatchObject({
    baseBranch: "dev",
    branch: "my-fix",
  });
});

test("only an open work folder task that holds the folder by name is found", () => {
  const open = { ...task("w"), workdir: "/w/fix" };
  expect(workFolderTask([open], "/w/fix")?.id).toBe("w");
  expect(workFolderTask([open], "/w/fix/src")?.id).toBe("w");
  expect(workFolderTask([open], "/w/fix-2")).toBeUndefined();
  expect(workFolderTask([open], "")).toBeUndefined();
  expect(workFolderTask([{ ...open, state: "closed" }], "/w/fix")).toBeUndefined();
  expect(workFolderTask([{ ...open, location: "directory" }], "/w/fix")).toBeUndefined();
});
