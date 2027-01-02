import { emitTo, listen } from "@tauri-apps/api/event";
import { askForRequest } from "../features/agents/chat/requested";
import { agentCursor, useAgentsUi } from "../features/agents/ui";
import { useDocuments } from "../features/documents/store";
import { SETTINGS_TABS, type SettingsTab } from "../features/settings/open";
import { openNewTerminal } from "../features/terminal/newTerminal";
import { hasToolInput } from "../features/tools/transforms/frame/toolState";
import {
  type HandoffSource,
  MAX_HANDOFF_BYTES,
  registerTransformsNavigation,
  sendToTransforms,
  useTransformHandoff,
} from "../features/tools/transforms/handoff";
import { useToasts } from "../ui/Toast";
import { AGENT_ID, applyLink, readLink } from "../workbench/links";
import { interrupted } from "../workbench/open";
import { useCommands } from "./commands";
import { OPEN_POPUP } from "./keymap";
import { SECTIONS } from "./sections";
import { parseStartSource, type StartSource } from "./startSource";

const eventName = "devbox://open-main";
// Only open a view or dialog. Creation, launch, clipboard and send commands stay with the user in main.
// Two requests carry the folder shown in the popout, which only the popout knows: a new terminal, which
// carries no command and which main checks and creates in its own scope, and the new agent form, which
// main only opens.
const views = [
  "palette",
  "projects.open",
  "agents.new",
  "agents.nextWaiting",
  "agents.history",
  "source.quickOpen",
] as const;
const allowed = new Set<string>([
  ...views,
  ...SECTIONS.map(({ path }) => `go.${path}`),
  ...SETTINGS_TABS.map((tab) => `settings.tab.${tab}`),
]);
type Request =
  | (typeof views)[number]
  | `go.${string}`
  | `settings.tab.${SettingsTab}`
  | { agent: string; request?: number; view?: never }
  | { agent: string; view: "changes"; request?: never }
  | { run: string }
  | { newTerminal: StartSource | null }
  | { newAgent: StartSource | null }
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
  title: string;
  confirmLabel: string;
  label: string;
  answer(approved: boolean): void;
}

interface Action {
  label: string;
  /** Whether running it now would throw away something typed. */
  loses(): boolean;
  run(): void;
  /** Of the question before a move that loses typed input. */
  title?: string;
  confirmLabel?: string;
  /** Runs instead of `run` when the user answered that question. */
  approved?(): void;
  addsBehind?: boolean;
}

/** A field of a pane that does not stay when its tab is hidden (a secret), with something in it. */
const unkeptInput = () =>
  Array.from(document.querySelectorAll<HTMLInputElement>("[data-unkept]")).some((field) => field.value !== "");

/** A connection or a collection run that switching its pane to another tool would end. */
const liveWork = () => !!document.querySelector("[data-live]");

/** `look`: as asked for in the main window itself. The next one may take its tab, and it leads to the request. */
function agentRequest(
  id: string,
  label: string,
  look = false,
  position?: number | null,
  changes = false,
): Action | undefined {
  const link = readLink("/agents", { id });
  if (!link) return;
  const open = (outside: boolean) => {
    if (!applyLink(link, { outside })) return;
    if (changes) useAgentsUi.getState().setDetailTab(id, "changes");
    if (look && position !== null) askForRequest(id, position);
  };
  return {
    label,
    loses: unkeptInput,
    run: () => open(!look || interrupted()),
    // The user's own answer: the dialog that asked is still closing and must not count as in front.
    approved: () => open(false),
    // Only adds a tab while something is in front, so it need not wait for that or ask.
    addsBehind: true,
  };
}

/** `listEdited`: whether the list on the left holds typing, which another list would throw away. */
function navigation(value: unknown, showAgents: () => void, listEdited: () => boolean): Action | undefined {
  if (typeof value === "string" && allowed.has(value)) {
    const command = useCommands.getState().items.get(value);
    if (!command) return;
    // It opens a task, so it is treated as a request for that task.
    if (value === "agents.nextWaiting") {
      const id = agentCursor.next?.();
      return id ? agentRequest(id, command.label, true, agentCursor.position?.(id)) : undefined;
    }
    const opensTab = value === "agents.history" || value.startsWith("settings.tab.");
    // The other views only put a window over the screen.
    const loses = value.startsWith("go.") ? listEdited : opensTab ? unkeptInput : () => false;
    return { label: command.label, loses, run: command.run };
  }
  if (!value || typeof value !== "object") return;
  if ("run" in value && typeof value.run === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(value.run)) {
    const link = readLink("/runs", { runId: value.run });
    if (!link) return;
    return {
      label: "실행 로그 열기",
      loses: unkeptInput,
      run: () => applyLink(link, { outside: true }),
      approved: () => applyLink(link),
      addsBehind: true,
    };
  }
  if ("agent" in value && typeof value.agent === "string" && AGENT_ID.test(value.agent)) {
    if ("view" in value) {
      return value.view === "changes" && !("request" in value)
        ? agentRequest(value.agent, "변경 검토", false, undefined, true)
        : undefined;
    }
    const row = "request" in value ? value.request : undefined;
    const position = typeof row === "number" && Number.isSafeInteger(row) && row > 0 ? row : undefined;
    return agentRequest(value.agent, "에이전트 작업 열기", position !== undefined, position);
  }
  if ("newTerminal" in value) {
    const source = parseStartSource(value.newTerminal);
    if (source === undefined) return;
    return {
      label: "새 터미널",
      loses: unkeptInput,
      title: "분리 창에서 요청한 새 터미널을 열까요?",
      confirmLabel: "새 터미널 열기",
      run: () => void openNewTerminal({ source }),
    };
  }
  if ("newAgent" in value) {
    const source = parseStartSource(value.newAgent);
    if (source === undefined) return;
    return {
      label: "새 에이전트 작업",
      loses: () => false,
      run: () => {
        useAgentsUi.getState().setCreating(true, undefined, source);
        // The form opens over the screen: a list being typed in stays.
        if (!listEdited()) showAgents();
      },
    };
  }
  if ("text" in value && "source" in value) {
    const { text, source } = value;
    if (
      typeof text === "string" &&
      text.length > 0 &&
      text.length <= MAX_HANDOFF_BYTES &&
      (source === "editor" || source === "terminal" || source === "log")
    )
      return {
        label: "선택을 변환 도구로 보내기",
        title: "분리 창에서 선택한 내용을 열까요?",
        confirmLabel: "변환 도구에서 열기",
        // The text replaces what a converter holds, also one in a hidden tab, and the tool on screen.
        loses: () => hasToolInput() || unkeptInput() || liveWork(),
        run: () => void sendToTransforms(text, source),
      };
  }
}

export function receiveMainNavigation(showAgents: () => void, prompt: (request?: MainNavigationPrompt) => void) {
  let disposed = false;
  let pending: MainNavigationPrompt | undefined;
  // Panes keep what was typed in them. A list does not: track only which of its fields changed, never
  // their values (e.g. a stash message).
  const edited = new WeakSet<EventTarget>();
  const mark = (event: Event) => {
    if (event.target) edited.add(event.target);
  };
  // A search field is not input: there is nothing in it to lose.
  const list = '[data-region="list"]';
  const fields = `${list} input:not([type="search"]), ${list} textarea, ${list} select`;
  const listEdited = () => Array.from(document.querySelectorAll(fields)).some((field) => edited.has(field));
  const receive = (value: unknown) => {
    if (disposed || pending || useDocuments.getState().windowClosing) return;
    const action = navigation(value, showAgents, listEdited);
    if (!action) return;
    // A composition counts too for a link: the question below would take the focus from it.
    const covered = action.addsBehind ? interrupted() : !!document.querySelector(OPEN_POPUP);
    if (covered && !action.addsBehind) return;
    if (covered || !action.loses()) {
      action.run();
      return;
    }
    const entry = history.state?.__TSR_key;
    const request: MainNavigationPrompt = {
      title: action.title ?? "분리 창에서 요청한 화면을 열까요?",
      confirmLabel: action.confirmLabel ?? "화면 열기",
      label: action.label,
      answer(approved) {
        if (disposed || pending !== request) return;
        pending = undefined;
        prompt();
        if (approved && !useDocuments.getState().windowClosing && history.state?.__TSR_key === entry)
          (action.approved ?? action.run)();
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
