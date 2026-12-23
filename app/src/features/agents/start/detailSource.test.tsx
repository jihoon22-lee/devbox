import { act, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { activeSource } from "../../../shell/startSource";
import { TooltipProvider } from "../../../ui";
import { ProjectDataProvider } from "../../projects/ProjectData";
import { ProjectWire } from "../../projects/test-wire";
import { AgentDataProvider } from "../AgentData";
import { AgentDetail } from "../detail/AgentDetail";
import { useAgentsData } from "../hooks";
import { task } from "../test-fixtures";

vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => <div /> }));

function Detail() {
  const data = useAgentsData();
  return <AgentDetail id="w" data={data} />;
}

test.each(["merged", "discarded", "pullRequest"] as const)(
  "a %s work folder task offers no folder to start from",
  async (closedHow) => {
    const wire = new ProjectWire({ trustNotRequired: true });
    render(
      <RpcProvider client={wire.client}>
        <TooltipProvider>
          <AgentDataProvider>
            <ProjectDataProvider>
              <Detail />
            </ProjectDataProvider>
          </AgentDataProvider>
        </TooltipProvider>
      </RpcProvider>,
    );
    await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
    await act(async () => wire.reply("agents.get", { ...task("w", "closed"), closedHow }));
    await screen.findByRole("article", { name: "에이전트 작업 상세" });
    expect(activeSource()).toBeUndefined();
  },
);
