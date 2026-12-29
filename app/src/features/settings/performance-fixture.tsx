import { cleanup, render, screen, within } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { ProjectWire } from "../projects/test-wire";
import { useSettingsUi } from "./open";
import { SettingsPage } from "./SettingsPage";

export const method = "system.performance";
export const sample = { cpuPercent: 136.25, rssBytes: 40 * 1024 * 1024, sampleMs: 530 };
export const history = "runtime.summary";
export const region = (name: string) => within(screen.getByRole("region", { name }));
export function mount(wire = new ProjectWire()) {
  useSettingsUi.getState().setTab("performance");
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <SettingsPage />
      </ProjectDataProvider>
    </RpcProvider>,
  );
  return wire;
}

afterEach(() => {
  cleanup();
  useCurrentProject.getState().set(undefined);
  useSettingsUi.getState().setTab("general");
});
