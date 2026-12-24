import { render } from "@testing-library/react";
import { useEffect } from "react";
import { RpcProvider, useRpcSession } from "../../rpc/RpcProvider";
import { ToastHost, TooltipProvider } from "../../ui";
import { Area } from "../../workbench/Area";
import { followDocuments } from "../../workbench/documents";
import { watchInput } from "../../workbench/input";
import { KINDS, type PaneKinds } from "../../workbench/kinds";
import { AgentDataProvider } from "../agents/AgentData";
import { DocumentCloseDialog } from "../documents/DocumentCloseDialog";
import { memoryJournal, type OfflineJournal } from "../documents/offlineJournal";
import { NotesRoute } from "./NotesRoute";
import { NotesSession } from "./session";
import type { NotesWire } from "./test-wire";

// jsdom has no layout: what CodeMirror asks of a range.
Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

const kinds: PaneKinds = {
  ...KINDS,
  terminal: { icon: <i />, render: () => <textarea aria-label="셸 입력" data-keyscope="terminal" /> },
};

/** What the main window does for the body, as `Shell` does it. */
function Follow() {
  const { client } = useRpcSession();
  useEffect(() => followDocuments(client), [client]);
  useEffect(() => watchInput(window), []);
  return null;
}

/** The notes list beside the body, with the document session of the main window. */
export function showNotes(wire: NotesWire, journal: OfflineJournal = memoryJournal()) {
  return render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <Follow />
        <NotesSession journal={journal} windowId="main" />
        <NotesRoute />
        {/* The first screen lists the tasks. */}
        <AgentDataProvider>
          <Area kinds={kinds} />
        </AgentDataProvider>
        <DocumentCloseDialog />
        <ToastHost />
      </RpcProvider>
    </TooltipProvider>,
  );
}
