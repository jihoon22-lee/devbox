import { startup } from "./startup";
import "pretendard/dist/web/variable/pretendardvariable-dynamic-subset.css";
import "./ui/tokens.css";
import "./ui/global.css";
import "./styles/fonts.css";
import "@xterm/xterm/css/xterm.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { StrictMode } from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { refuseFileDrops } from "./shell/fileDrop";

refuseFileDrops(window);
const root = createRoot(document.getElementById("root") as HTMLElement);
const app = (
  <StrictMode>
    <App startup={startup} />
  </StrictMode>
);
// Start quit and tray listeners and adopt the gate in this task. Their replies stay async.
if ("__TAURI_INTERNALS__" in window && getCurrentWindow().label === "main") flushSync(() => root.render(app));
else root.render(app);
