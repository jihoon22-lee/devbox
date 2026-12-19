import { emitTo, listen } from "@tauri-apps/api/event";
import { useDocuments } from "../features/documents/store";
import { SETTINGS_TABS, type SettingsTab } from "../features/settings/open";
import {
  type HandoffSource,
  MAX_HANDOFF_BYTES,
  registerTransformsNavigation,
  sendToTransforms,
  useTransformHandoff,
} from "../features/tools/transforms/handoff";
import { useToasts } from "../ui/Toast";
import { useCommands } from "./commands";
import { SECTIONS } from "./sections";

const eventName = "devbox://open-main";
// Only open a view or dialog. Creation, launch, clipboard and send commands stay with the user in main.
const views = ["palette", "projects.open", "agents.new", "agents.nextWaiting", "source.quickOpen"] as const;
const allowed = new Set<string>([
  ...views,
  ...SECTIONS.map(({ path }) => `go.${path}`),
  ...SETTINGS_TABS.map((tab) => `settings.tab.${tab}`),
]);
type Request =
  | (typeof views)[number]
  | `go.${string}`
  | `settings.tab.${SettingsTab}`
  | { agent: string }
  | { text: string; source: HandoffSource };

function unavailable() {
  useToasts.getState().push({ tone: "warn", title: "주 창에 연결할 수 없습니다. 주 창에서 다시 시도하세요." });
}

export function openMain(request: Request) {
  if ("__TAURI_INTERNALS__" in window) {
    void emitTo("main", eventName, request).catch(unavailable);
    return;
  }
  // A grid can open an agent which opens a terminal. Follow only this same-origin opener chain.
  // A cancelled event is a synchronous acknowledgement by the main Shell.
  try {
    const seen = new Set<Window>([window]);
    const gateway = new URLSearchParams(location.search).get("gateway");
    let parent: Window | null = window.opener;
    while (parent && !parent.closed && !seen.has(parent) && parent.location.origin === location.origin) {
      seen.add(parent);
      if (new URLSearchParams(parent.location.search).get("gateway") !== gateway) break;
      if (!parent.name.startsWith("popout-") && !parent.location.pathname.startsWith("/popout/")) {
        if (!parent.dispatchEvent(new CustomEvent(eventName, { detail: request, cancelable: true }))) {
          parent.focus();
          return;
        }
        break;
      }
      parent = parent.opener;
    }
  } catch {
    // The opener may have closed or changed origins. Never fall back to the popout's router.
  }
  unavailable();
}

/** In a popout only selections can enter the tools handoff. Send the bounded text in memory once. */
export function forwardSelections() {
  return registerTransformsNavigation(() => {
    const { pending } = useTransformHandoff.getState();
    if (!pending) return;
    useTransformHandoff.setState({ pending: null });
    openMain({ text: pending.text, source: pending.source });
  });
}

export interface MainNavigationPrompt {
  selection: boolean;
  label: string;
  answer(approved: boolean): void;
}

function navigation(value: unknown, showAgent: (id: string) => void) {
  if (typeof value === "string" && allowed.has(value)) {
    const command = useCommands.getState().items.get(value);
    if (!command) return;
    return {
      kind: value === "palette" || value === "projects.open" ? "overlay" : "page",
      label: command.label,
      run: command.run,
    };
  }
  if (!value || typeof value !== "object") return;
  if ("agent" in value && typeof value.agent === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(value.agent)) {
    const id = value.agent;
    return { kind: "page", label: "에이전트 작업 열기", run: () => showAgent(id) };
  }
  if ("text" in value && "source" in value) {
    const { text, source } = value;
    if (
      typeof text === "string" &&
      text.length > 0 &&
      text.length <= MAX_HANDOFF_BYTES &&
      (source === "editor" || source === "terminal" || source === "log")
    )
      return { kind: "selection", label: "선택을 변환 도구로 보내기", run: () => void sendToTransforms(text, source) };
  }
}

export function receiveMainNavigation(
  showAgent: (id: string) => void,
  prompt: (request?: MainNavigationPrompt) => void,
) {
  let disposed = false;
  let pending: MainNavigationPrompt | undefined;
  // Tools and settings hold drafts even in controls that are not currently visible. Elsewhere
  // track only which mounted fields changed, never their values (e.g. a commit message).
  const edited = new WeakSet<EventTarget>();
  const mark = (event: Event) => {
    if (event.target) edited.add(event.target);
  };
  const mayReplaceInput = () =>
    /^\/(tools|settings)\/?$/.test(location.pathname) ||
    Array.from(document.querySelectorAll("main input, main textarea, main select")).some((field) => edited.has(field));
  const receive = (value: unknown) => {
    if (disposed || pending || useDocuments.getState().windowClosing) return;
    // gRPC and MCP also have permanent listboxes. Only popup lists block another dialog.
    if (
      document.querySelector(
        '[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"][data-state="open"]',
      )
    )
      return;
    const action = navigation(value, showAgent);
    if (!action) return;
    if (action.kind === "overlay" || !mayReplaceInput()) {
      action.run();
      return;
    }
    const entry = history.state?.__TSR_key;
    const request: MainNavigationPrompt = {
      selection: action.kind === "selection",
      label: action.label,
      answer(approved) {
        if (disposed || pending !== request) return;
        pending = undefined;
        prompt();
        if (approved && !useDocuments.getState().windowClosing && history.state?.__TSR_key === entry) action.run();
      },
    };
    pending = request;
    prompt(request);
  };
  document.addEventListener("input", mark, true);
  document.addEventListener("change", mark, true);
  let stop: (() => void) | undefined;
  if (!("__TAURI_INTERNALS__" in window)) {
    const onRequest = (event: Event) => {
      event.preventDefault();
      receive((event as CustomEvent<unknown>).detail);
    };
    window.addEventListener(eventName, onRequest);
    stop = () => window.removeEventListener(eventName, onRequest);
  } else {
    void listen<unknown>(eventName, ({ payload }) => receive(payload), { target: "main" })
      .then((off) => {
        if (disposed) off();
        else stop = off;
      })
      .catch(() => {
        if (!disposed) unavailable();
      });
  }
  return () => {
    disposed = true;
    document.removeEventListener("input", mark, true);
    document.removeEventListener("change", mark, true);
    stop?.();
  };
}
