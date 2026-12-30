import { deferredScreen } from "../../ui/deferredScreen";

export const TerminalView = deferredScreen("터미널", async () => (await import("./TerminalView")).TerminalView);
