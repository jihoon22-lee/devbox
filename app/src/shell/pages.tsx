import { PopoutAgentGrid } from "../features/agents/AgentGrid";
import { AgentsRoute, agentsSearch } from "../features/agents/AgentsRoute";
import { PopoutAgent } from "../features/agents/detail/AgentDetail";
import { CaptureWindow } from "../features/capture/CaptureWindow";
import { NotesRoute, notesSearch } from "../features/notes/NotesRoute";
import { PopoutNote } from "../features/notes/PopoutNote";
import { runsSearch } from "../features/runs/search";
import { sourceSearch } from "../features/source/editor/location";
import { PopoutCode } from "../features/source/PopoutCode";
import { SourceRoute } from "../features/source/SourceRoute";
import { PopoutTerminal } from "../features/terminal/PopoutTerminal";
import { TerminalRoute } from "../features/terminal/TerminalRoute";
import { toolsSearch } from "../features/tools/search";
import { ToolsRoute } from "../features/tools/ToolsRoute";
import { deferredScreen } from "../ui/deferredScreen";
import type { RouterParts } from "./router";

const RunsRoute = deferredScreen("실행 목록", async () => (await import("../features/runs/RunsRoute")).RunsRoute);

/** The route table of the main window's sections and of the popouts. */
export const PAGES: RouterParts["pages"] = {
  "/source": { component: SourceRoute, validateSearch: sourceSearch },
  "/terminal": { component: TerminalRoute },
  "/runs": { component: () => <RunsRoute />, validateSearch: runsSearch },
  "/agents": { component: AgentsRoute, validateSearch: agentsSearch },
  "/tools": { component: ToolsRoute, validateSearch: toolsSearch },
  "/notes": { component: NotesRoute, validateSearch: notesSearch },
};

export const POPOUTS: RouterParts["popouts"] = [
  { path: "/popout/terminal/$id", component: PopoutTerminal },
  { path: "/popout/agent/$id", component: PopoutAgent },
  { path: "/popout/agents-grid", component: PopoutAgentGrid },
  { path: "/popout/note/$key", component: PopoutNote },
  { path: "/popout/capture", component: CaptureWindow },
  { path: "/popout/code/$key", component: PopoutCode },
];
