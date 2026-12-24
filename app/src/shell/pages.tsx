import { PopoutAgentGrid } from "../features/agents/AgentGrid";
import { AgentsRoute, agentsSearch } from "../features/agents/AgentsRoute";
import { PopoutAgent } from "../features/agents/detail/AgentDetail";
import { CaptureWindow } from "../features/capture/CaptureWindow";
import { NotesRoute, notesSearch } from "../features/notes/NotesRoute";
import { PopoutNote } from "../features/notes/PopoutNote";
import { RunsRoute } from "../features/runs/RunsRoute";
import { runsSearch } from "../features/runs/search";
import { SearchRoute } from "../features/search/SearchPage";
import { SettingsRoute } from "../features/settings/SettingsPage";
import { sourceSearch } from "../features/source/editor/location";
import { PopoutCode } from "../features/source/PopoutCode";
import { SourceRoute } from "../features/source/SourceRoute";
import { PopoutTerminal } from "../features/terminal/PopoutTerminal";
import { TerminalRoute } from "../features/terminal/TerminalRoute";
import { toolsSearch } from "../features/tools/search";
import { ToolsRoute } from "../features/tools/ToolsRoute";
import type { RouterParts } from "./router";

export { SettingsRoute };

/** The route table of the main window's sections and of the popouts. */
export const PAGES: RouterParts["pages"] = {
  "/source": { component: SourceRoute, validateSearch: sourceSearch },
  "/terminal": { component: TerminalRoute },
  "/runs": { component: RunsRoute, validateSearch: runsSearch },
  "/agents": { component: AgentsRoute, validateSearch: agentsSearch },
  "/tools": { component: ToolsRoute, validateSearch: toolsSearch },
  "/search": { component: SearchRoute },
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
