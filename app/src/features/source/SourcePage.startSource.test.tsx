import { createMemoryHistory, Outlet, RouterProvider } from "@tanstack/react-router";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, expect, test } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { activeSource } from "../../shell/startSource";
import { memoryJournal } from "../documents/offlineJournal";
import { NotesSession } from "../notes/session";
import { NotesWire } from "../notes/test-wire";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { sourceSearch } from "./editor/location";
import { SourceRoute } from "./SourcePage";

beforeAll(() => {
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
});
afterEach(() => {
  cleanup();
  localStorage.clear();
});

test("the folder of the file in the active editor tab is where a new shell starts", async () => {
  const key = { root: "project:p", path: "src/deep/c.ts" };
  const wire = new NotesWire();
  wire.docs.write(key, "gamma");
  wire.handlers["files.stat"] = () => ({ key, kind: "file", readOnly: null, rev: { size: 5 } });
  wire.handlers["files.tree"] = () => ({ entries: [], nextCursor: null });
  wire.handlers["projects.list"] = () => ({
    rev: "1",
    items: [{ id: "p", name: "owned", path: "/owned/project", favorite: false, addedMs: 0 }],
  });
  useCurrentProject.setState({ id: "p" });
  const router = buildRouter(
    {
      frame: () => <Outlet />,
      pages: { "/source": { component: SourceRoute, validateSearch: sourceSearch } },
      settings: () => null,
      popouts: [],
    },
    createMemoryHistory({ initialEntries: ["/source?root=project%3Ap&path=src%2Fdeep%2Fc.ts"] }),
  );
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <NotesSession journal={memoryJournal()} />
        <RouterProvider router={router} />
      </ProjectDataProvider>
    </RpcProvider>,
  );
  await screen.findByRole("article", { name: "파일 src/deep/c.ts" });
  await waitFor(() => expect(activeSource()).toEqual({ kind: "folder", path: "/owned/project/src/deep" }));
  fireEvent.click(screen.getByRole("button", { name: "src/deep/c.ts 닫기" }));
  await waitFor(() => expect(activeSource()).toBeUndefined());
});
