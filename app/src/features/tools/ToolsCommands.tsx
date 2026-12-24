/** 명령 팔레트: 새 API 요청·가져오기·컬렉션 실행. */
import { useEffect } from "react";
import { useCommands } from "../../shell/commands";
import { useToasts } from "../../ui";
import { useCurrentProject } from "../projects/store";
import { useApiClosing } from "./api/editLock";
import { useApiTabs } from "./api/store";
import { openTools } from "./toolsView";
import { claimTransformIntent, registerTransformsNavigation, sendToTransforms } from "./transforms/handoff";

export function ToolsCommands() {
  const register = useCommands((state) => state.register);
  useEffect(() => {
    let active = true;
    const unregisterNavigation = registerTransformsNavigation((search) => {
      // The handoff then drops the text and says so.
      if (!openTools(search)) throw new Error("tools pane refused");
    });
    const project = () => useCurrentProject.getState().id ?? undefined;
    const cleanups = [
      register({
        id: "tools.clipboard",
        label: "클립보드로 변환…",
        run: () => {
          if (!active) return;
          const ownsIntent = claimTransformIntent();
          void Promise.resolve()
            .then(() => {
              if (active && ownsIntent()) return navigator.clipboard.readText();
            })
            .then((text) => {
              if (active && ownsIntent() && text !== undefined) return sendToTransforms(text, "clipboard");
            })
            .catch(() => {
              if (active && ownsIntent())
                useToasts
                  .getState()
                  .push({ tone: "warn", title: "클립보드를 읽지 못했습니다. 접근 권한을 확인해 주세요." });
            });
        },
      }),
      register({
        id: "tools.api.new",
        label: "새 API 요청",
        run: () => {
          if (useApiClosing.getState()) return;
          const id = project();
          useApiTabs.getState().openNew(id ? { kind: "project", projectId: id } : { kind: "personal" });
          openTools({ view: "api" });
        },
      }),
      register({
        id: "tools.api.import",
        label: "API 요청 가져오기",
        run: () => void openTools({ view: "api", tool: "import" }),
      }),
      register({
        id: "tools.api.run",
        label: "API 컬렉션 실행",
        run: () => void openTools({ view: "api", tool: "runner", root: project() ?? "personal" }),
      }),
    ];
    return () => {
      active = false;
      unregisterNavigation();
      cleanups.forEach((cleanup) => cleanup());
    };
  }, [register]);
  return null;
}
