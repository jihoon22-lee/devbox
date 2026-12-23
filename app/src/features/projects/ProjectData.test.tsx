import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { NotesWire } from "../notes/test-wire";
import { bindSourceWorkspace, recordPosition, useSource } from "../source/store";
import { ProjectDataProvider, useProjectData } from "./ProjectData";
import { scopeOf, useCurrentProject } from "./store";
import { ProjectWire, projects } from "./test-wire";
import { readWorkspace, writeWorkspace } from "./workspace";

afterEach(() => {
  cleanup();
  useCurrentProject.getState().set(undefined);
  localStorage.clear();
});

test("another window removing a project prevents late saves but retains the unsaved editor buffer", async () => {
  function Revision() {
    const list = useProjectData();
    return <span>{list.isError ? "failed" : list.data?.rev}</span>;
  }
  const key = { root: "project:a", path: "editor.md" };
  const wire = new NotesWire();
  wire.handlers["projects.list"] = () => ({ rev: "1", items: projects });
  wire.docs.write(key, "initial");
  const disconnect = useDocuments.getState().connect(wire.docs, { journal: memoryJournal() });
  const unbind = bindSourceWorkspace();
  try {
    useCurrentProject.getState().set("a");
    render(
      <RpcProvider client={wire.client}>
        <ProjectDataProvider>
          <Revision />
        </ProjectDataProvider>
      </RpcProvider>,
    );
    await screen.findByText("1");
    await useSource.getState().open(key, { pinned: true });
    await useDocuments.getState().settled();
    useDocuments.getState().edit(key, "unsaved");
    writeWorkspace("a", "run", { runId: "old" });
    writeWorkspace("b", "panels", { listWidth: 303 });
    wire.handlers["projects.list"] = () => {
      throw new Error("temporary");
    };
    act(() => wire.emit("projects.changed", { rev: "2" }));
    await screen.findByText("failed");
    expect(readWorkspace("a", "run")).toEqual({ runId: "old" });
    expect(useCurrentProject.getState().id).toBe("a");

    recordPosition(key, { head: 2 });
    localStorage.removeItem("devbox.workspace.v1.files.a");
    wire.handlers["projects.list"] = () => ({ rev: "3", items: [projects[1]] });
    act(() => wire.emit("projects.changed", { rev: "3" }, "3"));
    await screen.findByText("3");
    await waitFor(() => expect(useCurrentProject.getState().id).toBeUndefined());
    window.dispatchEvent(new Event("pagehide"));
    writeWorkspace("a", "panels", { listWidth: 415 });
    for (const part of ["files", "panels", "run"])
      expect(localStorage.getItem("devbox.workspace.v1." + part + ".a")).toBeNull();
    expect(readWorkspace("b", "panels")).toEqual({ listWidth: 303 });
    expect(useDocuments.getState().find(key)).toMatchObject({ state: "Dirty", text: "unsaved" });
    expect(wire.docs.count("documents.save")).toBe(0);
  } finally {
    unbind();
    disconnect();
  }
});

test("ProjectDataProvider clears a stale persisted project ID absent from projects.list", async () => {
  useCurrentProject.setState({ id: "deleted-project" });
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>{null}</ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  await waitFor(() => expect(useCurrentProject.getState().id).toBeUndefined());
});

test("a chosen project stays through loading, failure and reconnect until a successful list lacks it", async () => {
  useCurrentProject.getState().set("a");
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>{null}</ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests()).toHaveLength(1));
  expect(useCurrentProject.getState().id).toBe("a");
  await act(async () => wire.fail("projects.list"));
  expect(useCurrentProject.getState().id).toBe("a");
  await act(async () => wire.close());
  expect(wire.client.state).not.toBe("ready");
  expect(useCurrentProject.getState().id).toBe("a");
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(useCurrentProject.getState().id).toBe("a");
  const sub = wire.sent.findLast((message) => message.type === "subscribe")!;
  const before = wire.requests().length;
  await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests().length).toBeGreaterThan(before));
  await act(async () => wire.reply("projects.list", { rev: "2", items: [projects[1]] }));
  await waitFor(() => expect(scopeOf(useCurrentProject.getState())).toEqual({ kind: "all" }));
});

test("a successful list leaves unlinked alone", async () => {
  useCurrentProject.getState().showUnlinked();
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>{null}</ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests()).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  expect(scopeOf(useCurrentProject.getState())).toEqual({ kind: "unlinked" });
});
