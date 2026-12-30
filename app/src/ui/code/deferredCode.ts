import { deferredScreen } from "../deferredScreen";

export const CodeView = deferredScreen("코드 미리보기", async () => (await import("./CodeView")).CodeView);
