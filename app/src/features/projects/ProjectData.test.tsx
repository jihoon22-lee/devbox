import { act, cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectDataProvider } from "./ProjectData";
import { useCurrentProject } from "./store";
import { ProjectWire, projects } from "./test-wire";

afterEach(() => {
  cleanup();
  useCurrentProject.setState({ id: undefined });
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
