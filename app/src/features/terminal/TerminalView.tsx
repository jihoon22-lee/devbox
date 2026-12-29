import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal } from "@xterm/xterm";
import { useEffect, useRef, useState } from "react";
import { useRpc } from "../../rpc/RpcProvider";
import { openExternal } from "../../shell/external";
import { mainWindow } from "../../shell/mainWindow";
import { pageVisible } from "../../shell/visibility";
import { Button, useToasts } from "../../ui";
import { useKeptRef } from "../../workbench/kept";
import { QuoteDialog } from "../agents/quotes/QuoteDialog";
import { storedFontSize, usePreferences } from "../settings/preferences";
import { sendToTransforms } from "../tools/transforms/handoff";
import { SelectionMenu } from "../tools/transforms/SelectionMenu";
import { writerFocus } from "./focus";
import { terminalFont } from "./font";
import { guardIme } from "./ime";
import { terminalSink } from "./initial-history";
import { type InputToken, trackInputToken } from "./inputToken";
import { type LinkState, TerminalLink } from "./link";
import { TerminalSearch } from "./TerminalSearch";
import s from "./TerminalView.module.css";
import { attachTerminalActions } from "./terminalActions";
import { terminalTheme } from "./theme";
import { ownWriter } from "./writer";

/** A renderer hint only. Fit the current pane before every real attachment. */
interface Grid {
  id: string;
  size: { cols: number; rows: number };
}

const FONT = '"Cascadia Mono", "D2Coding", monospace';
const UNSENT = "조합 중인 글자를 보내지 못했습니다. 입력 내용을 다시 확인해 주세요";
const TRANSFORM_ITEMS = [
  { label: "변환 도구로 보내기", onSelect: (text: string) => void sendToTransforms(text, "terminal") },
];
// The writer may outlive its pane while a handoff waits for the daemon.
function onInputUnconfirmed() {
  useToasts.getState().push({ tone: "warn", title: "마지막 입력의 전달 여부를 확인하지 못했습니다" });
}
export interface TerminalViewProps {
  id: string;
  readOnly?: boolean;
  scale?: number;
  onBell?: () => void;
  onTitle?: (title: string) => void;
  onClose?: () => void;
  autoFocus?: boolean;
  focusRequest?: number;
  /** Asked before the focus is taken when the screen was not ready at once. */
  mayFocus?: () => boolean;
}
export function TerminalView({
  id,
  readOnly = false,
  scale,
  onBell,
  onTitle,
  onClose,
  autoFocus,
  focusRequest,
  mayFocus,
}: TerminalViewProps) {
  const client = useRpc();
  const grid = useKeptRef<Grid | undefined>("terminal.grid", undefined);
  const title = useRef(id);
  const [quote, pick] = useState<{ id: string; title: string; raw: string }>();
  const host = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<ViewState>("connecting");
  const writer = useRef<ReturnType<typeof ownWriter>>(undefined);
  const [searching, setSearching] = useState(false);
  const searchRef = useRef<SearchAddon | undefined>(undefined);
  const termRef = useRef<Terminal | undefined>(undefined);
  const [focus] = useState(writerFocus);
  const callbacks = useRef({ onBell, onTitle, mayFocus });
  callbacks.current = { onBell, onTitle, mayFocus };
  // Scaled previews always use the upstream grid, even if readOnly was omitted.
  const preview = readOnly || scale !== undefined;
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    title.current = id;
    let disposed = false;
    let opened = false;
    let hasWriter = false;
    el.toggleAttribute("inert", !preview);
    setState("connecting");
    setSearching(false);
    const warn = (title: string) => {
      if (!disposed) useToasts.getState().push({ tone: "warn", title });
    };
    const external = (uri: string) => {
      void openExternal(uri).catch(() => warn("링크를 열지 못했습니다"));
    };
    const term = new Terminal({
      ...(!preview && grid.current?.id === id ? grid.current.size : undefined),
      fontFamily: FONT,
      fontSize: storedFontSize(),
      allowProposedApi: true,
      scrollback: 10_000,
      theme: terminalTheme(),
      minimumContrastRatio: 4.5,
      disableStdin: true,
      cursorBlink: !preview,
      screenReaderMode: !preview,
      linkHandler: { activate: (_event, uri) => external(uri) },
    });
    const fit = new FitAddon();
    const sink = terminalSink(term);
    term.loadAddon(fit);
    term.loadAddon(new Unicode11Addon());
    term.unicode.activeVersion = "11";
    term.loadAddon(new WebLinksAddon((_event, uri) => external(uri)));
    termRef.current = term;
    const fitView = () => {
      if (!disposed && opened && !preview) fit.fit();
    };
    let ime: ReturnType<typeof guardIme>;
    let token: InputToken | undefined;
    const relinquish = () => {
      hasWriter = false;
      term.options.disableStdin = true;
      focus.suspend();
      ime?.attached(false);
      el.toggleAttribute("inert", true);
      setSearching(false);
    };
    const link = new TerminalLink(client, {
      id,
      readOnly: preview,
      sink,
      onState: (next, recovering) => {
        if (disposed) return;
        // Keep a suspended writer silent until old parser replies have drained.
        if (next === "live" && !preview) term.options.disableStdin = false;
        if (next === "ended") {
          if (!preview) relinquish();
          writer.current?.dispose();
          writer.current = undefined;
        } else ime?.attached(next === "live");
        setState(recovering ? "recovering" : next);
      },
      onInputDropped: (reason) => warn(reason === "composition" ? UNSENT : "연결이 끊겨 입력을 보내지 못했습니다"),
      onInputUnconfirmed,
    });
    const subscriptions = [
      sink,
      term.onData((data) => {
        if (disposed || !hasWriter) return;
        if (ime) ime.input(data, sink.writing);
        else link.input(data);
      }),
      term.onBinary((data) => {
        if (!disposed && hasWriter) link.input(Uint8Array.from(data, (char) => char.charCodeAt(0)));
      }),
      term.onResize(({ cols, rows }) => {
        if (disposed || preview) return;
        grid.current = { id, size: { cols, rows } };
        link.resize(cols, rows);
      }),
      term.onBell(() => {
        if (!disposed) callbacks.current.onBell?.();
      }),
      term.onTitleChange((next) => {
        if (!disposed) {
          title.current = next || id;
          callbacks.current.onTitle?.(next);
        }
      }),
    ];
    const pasteTarget = () =>
      !disposed &&
      !preview &&
      opened &&
      pageVisible() &&
      document.hasFocus() &&
      term.textarea === document.activeElement
        ? token?.current()
        : undefined;
    // xterm consumes native paste synchronously. Block it before it reads clipboardData.
    const guardPaste = (event: ClipboardEvent) => {
      if (pasteTarget()) return;
      event.preventDefault();
      event.stopPropagation();
      if (!preview) warn("터미널에 붙여넣을 수 없습니다");
    };
    el.addEventListener("paste", guardPaste, true);
    const warnPendingPaste = attachTerminalActions(term, {
      isDisposed: () => disposed,
      preview,
      pasteTarget,
      extendedKeys: () => link.extendedKeys,
      warn,
      fitView,
      search: () => {
        if (!preview && !hasWriter) return;
        if (!searchRef.current) {
          const search = new SearchAddon();
          term.loadAddon(search);
          searchRef.current = search;
        }
        setSearching(true);
      },
    });
    const updateFont = () => {
      if (disposed) return;
      term.options.fontSize = usePreferences.getState().terminalFont;
      fitView();
    };
    window.addEventListener("devbox-terminal-font", updateFont);
    const resize = new ResizeObserver(fitView);
    resize.observe(el);
    const theme = new MutationObserver(() => {
      if (disposed) return;
      term.options.theme = terminalTheme();
      fitView();
    });
    theme.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "class", "style"] });
    const font = terminalFont(el.ownerDocument.fonts, term.options.fontSize ?? storedFontSize());
    const cleanup = () => {
      if (disposed) return;
      warnPendingPaste();
      if (ime?.dispose()) warn(UNSENT);
      disposed = true;
      font.dispose();
      window.removeEventListener("devbox-terminal-font", updateFont);
      el.removeEventListener("paste", guardPaste, true);
      resize.disconnect();
      theme.disconnect();
      token?.dispose();
      link.dispose();
      writer.current?.dispose();
      writer.current = undefined;
      for (const subscription of subscriptions) subscription.dispose();
      termRef.current = undefined;
      focus.suspend();
      focus.cancel();
      searchRef.current = undefined;
      term.dispose();
    };
    void font.ready
      .then(() => {
        if (disposed) return;
        // Request the lock while xterm opens. The fallback grants it synchronously.
        let initialRequest = true;
        const start = () => {
          if (disposed || !opened || (!preview && !hasWriter)) return;
          // xterm remeasures accessible rows when stdin changes. Start the fitted request first.
          void link.open(term.cols, term.rows);
          if (disposed || !hasWriter) return;
          // Only the first direct grant enables IME drop warnings before live, still before focus.
          if (initialRequest) term.options.disableStdin = false;
          // A queued focus request runs synchronously, before React removes the overlay.
          el.removeAttribute("inert");
          focus.open(term);
        };
        if (!preview) {
          writer.current = ownWriter(id, !mainWindow(), {
            open: () => {
              hasWriter = true;
              start();
            },
            suspend: () => {
              // An ended session already gave up input before releasing its lock.
              if (!disposed && hasWriter) {
                relinquish();
                setState("handoff");
              }
              return link.suspend();
            },
            elsewhere: () => {
              initialRequest = false;
              setState("elsewhere");
            },
            failed: () => setState("lost"),
          });
        }
        term.open(el);
        if (term.textarea) token = trackInputToken(term.textarea, () => link.inputTarget);
        if (!preview) ime = guardIme(term, el, link, () => warn(UNSENT));
        loadRenderer(term, subscriptions, () => disposed);
        if (!preview) fit.fit();
        opened = true;
        start();
      })
      .catch(() => {
        if (disposed) return;
        setState("lost");
        warn("터미널 화면을 준비하지 못했습니다");
        cleanup();
      });
    void font.loaded
      .then(() => {
        if (disposed || !opened) return;
        // Reset the font option to remeasure cells after a delayed font load.
        term.options.fontFamily = "monospace";
        term.options.fontFamily = FONT;
        fitView();
      })
      .catch(() => warn("터미널 글꼴을 적용하지 못했습니다"));
    return cleanup;
  }, [client, id, preview, grid, focus]);
  useEffect(() => {
    if (!preview && (autoFocus || focusRequest !== undefined))
      focus.request(() => callbacks.current.mayFocus?.() ?? true);
    return focus.cancel;
  }, [autoFocus, focusRequest, preview, focus]);
  const take = () => {
    // The button itself holds focus, so the frame's earlier request does not apply.
    focus.request();
    writer.current?.take();
  };
  return (
    <>
      <SelectionMenu
        className={s.wrap}
        dataKeyscope="terminal"
        label="터미널 선택 작업"
        getSelection={() => (termRef.current?.hasSelection() ? termRef.current.getSelection() : "")}
        items={[
          ...TRANSFORM_ITEMS,
          ...(mainWindow()
            ? [{ label: "대화에 인용", onSelect: (raw: string) => pick({ id, title: title.current, raw }) }]
            : []),
        ]}
      >
        <div className={s.viewport} style={viewportStyle(scale)}>
          <div ref={host} className={s.term} />
        </div>
        {searching && (
          <TerminalSearch
            addon={searchRef.current}
            onClose={() => {
              setSearching(false);
              if (!preview) termRef.current?.focus();
            }}
          />
        )}
        <Connection state={state} onClose={onClose} take={take} />
      </SelectionMenu>
      {quote?.id === id && (
        <QuoteDialog
          source={{ kind: "terminal", title: quote.title }}
          raw={quote.raw}
          onClose={() => pick(undefined)}
        />
      )}
    </>
  );
}

function viewportStyle(scale?: number) {
  if (scale === undefined || !Number.isFinite(scale) || scale <= 0) return;
  return {
    transform: `scale(${scale})`,
    transformOrigin: "0 0",
    width: `${100 / scale}%`,
    height: `${100 / scale}%`,
  };
}

type ViewState = LinkState | "recovering" | "handoff" | "elsewhere";
function Connection({ state, onClose, take }: { state: ViewState; onClose?: () => void; take(): void }) {
  if (state === "live") return null;
  return (
    <div className={s.overlay} role="status">
      {state === "connecting" && "연결 중"}
      {state === "recovering" && "다시 연결 중 · 입력 전송 안 됨"}
      {state === "lost" && "연결 끊김 · 입력 전송 안 됨"}
      {state === "handoff" && "다른 창으로 넘기는 중 · 입력 전송 안 됨"}
      {state === "elsewhere" && (
        <>
          다른 창에서 사용 중입니다
          <Button size="sm" onClick={take}>
            여기서 보기
          </Button>
        </>
      )}
      {state === "ended" && (
        <>
          터미널이 끝났습니다
          {onClose && (
            <Button size="sm" onClick={onClose}>
              닫기
            </Button>
          )}
        </>
      )}
    </div>
  );
}

function loadRenderer(term: Terminal, subscriptions: Array<{ dispose(): void }>, disposed: () => boolean) {
  if (new URLSearchParams(location.search).get("renderer") !== "dom") {
    let webgl: WebglAddon | undefined;
    try {
      webgl = new WebglAddon();
      const addon = webgl;
      subscriptions.push(
        addon.onContextLoss(() => {
          if (!disposed()) addon.dispose();
        }),
      );
      term.loadAddon(addon);
    } catch {
      webgl?.dispose(); /* xterm 6 retains its default DOM renderer. */
    }
  }
}
