import { deferredScreen } from "../../../ui/deferredScreen";

export const CodeEditor = deferredScreen("코드 편집기", async () => (await import("./CodeEditor")).CodeEditor);
