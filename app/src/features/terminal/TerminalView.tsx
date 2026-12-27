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
import { terminalFont } from "./font";
import { guardIme } from "./ime";
import { preserveInitialHistory } from "./initial-history";
import { type InputToken, trackInputToken } from "./inputToken";
import { type LinkState, TerminalLink } from "./link";
import { TerminalSearch } from "./TerminalSearch";
import s from "./TerminalView.module.css";
import { attachTerminalActions } from "./terminalActions";
import { terminalTheme } from "./theme";
import { ownWriter } from "./writer";

interface Grid {
  id: string;
  size: { cols: number; rows: number };
}

const FONT = '"Cascadia Mono", "D2Coding", monospace';
const UNSENT = "조합 중인 글자를 보내지 못했습니다. 입력 내용을 다시 확인해 주세요";
const TRANSFORM_ITEMS = [
  { label: "변환 도구로 보내기", onSelect: (text: string) => void sendToTransforms(text, "terminal") },
];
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
  // A hint for the renderer only. Fit the current pane before every real attachment.
  const grid = useKeptRef<Grid | undefined>("terminal.grid", undefined);
  const title = useRef(id);
  const [quote, pick] = useState<{ id: string; title: string; raw: string }>();
  const host = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<ViewState>("connecting");
  const writer = useRef<ReturnType<typeof ownWriter>>(undefined);
  const [searching, setSearching] = useState(false);
  const searchRef = useRef<SearchAddon | undefined>(undefined);
  const termRef = useRef<Terminal | undefined>(undefined);
  const openedRef = useRef(false);
  const callbacks = useRef({ onBell, onTitle, autoFocus, focusRequest, mayFocus });
  callbacks.current = { onBell, onTitle, autoFocus, focusRequest, mayFocus };
  // Scaled previews always use the upstream grid, even if readOnly was omitted.
  const preview = readOnly || scale !== undefined;
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    title.current = id;
    let disposed = false;
    let opened = false;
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
      disableStdin: preview,
      cursorBlink: !preview,
      screenReaderMode: !preview,
      linkHandler: { activate: (_event, uri) => external(uri) },
    });
    const fit = new FitAddon();
    const initialHistory = preserveInitialHistory(term);
    const search = new SearchAddon();
    term.loadAddon(fit);
    term.loadAddon(search);
    term.loadAddon(new Unicode11Addon());
    term.unicode.activeVersion = "11";
    term.loadAddon(new WebLinksAddon((_event, uri) => external(uri)));
    termRef.current = term;
    searchRef.current = search;
    const fitView = () => {
      if (!disposed && opened && !preview) fit.fit();
    };
    let ime: ReturnType<typeof guardIme>;
    let token: InputToken | undefined;
    const link = new TerminalLink(client, {
      id,
      readOnly: preview,
      sink: {
        write: (bytes, done) =>
          term.write(bytes, () => {
            initialHistory.written();
            done();
          }),
        reset: () => {
          term.reset();
          initialHistory.reset();
        },
        resize: (cols, rows) => term.resize(cols, rows),
      },
      onState: (next, recovering) => {
        ime?.attached(next === "live");
        if (next === "ended") {
          writer.current?.dispose();
          writer.current = undefined;
        }
        if (!disposed) setState(recovering ? "recovering" : next);
      },
      onInputDropped: (reason) => warn(reason === "composition" ? UNSENT : "연결이 끊겨 입력을 보내지 못했습니다"),
    });
    const subscriptions = [
      initialHistory,
      term.onData((data) => {
        if (disposed || preview) return;
        if (ime) ime.input(data);
        else link.input(data);
      }),
      term.onBinary((data) => {
        if (!disposed && !preview) link.input(Uint8Array.from(data, (char) => char.charCodeAt(0)));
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
      search: () => setSearching(true),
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
      openedRef.current = false;
      searchRef.current = undefined;
      term.dispose();
    };
    // Give bundled fonts a short head start, then remain usable on a stalled fetch.
    void font.ready
      .then(() => {
        if (disposed) return;
        term.open(el);
        if (term.textarea) token = trackInputToken(term.textarea, () => link.inputTarget);
        if (!preview) ime = guardIme(term, el, link);
        opened = true;
        openedRef.current = true;
        loadRenderer(term, subscriptions, () => disposed);
        fitView();
        if (preview) return void link.open(term.cols, term.rows);
        const start = () => {
          term.options.disableStdin = false;
          openedRef.current = true;
          void link.open(term.cols, term.rows);
          const { autoFocus, focusRequest, mayFocus } = callbacks.current;
          if ((autoFocus || focusRequest !== undefined) && (mayFocus?.() ?? true)) term.focus();
        };
        writer.current = ownWriter(id, !mainWindow(), {
          open: start,
          suspend: async () => {
            if (!disposed) {
              term.options.disableStdin = true;
              openedRef.current = false;
              ime?.attached(false);
            }
            await link.suspend();
          },
          elsewhere: () => {
            openedRef.current = false;
            term.options.disableStdin = true;
            setSearching(false);
            setState("elsewhere");
          },
          failed: () => setState("lost"),
        });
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
  }, [client, id, preview, grid]);
  useEffect(() => {
    // Only an explicit selection should take focus from search or other controls.
    if (focusRequest !== undefined && openedRef.current && !preview && (callbacks.current.mayFocus?.() ?? true))
      termRef.current?.focus();
  }, [focusRequest, preview]);
  const validScale = scale !== undefined && Number.isFinite(scale) && scale > 0 ? scale : undefined;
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
        <div
          className={s.viewport}
          style={
            validScale
              ? {
                  transform: `scale(${validScale})`,
                  transformOrigin: "0 0",
                  width: `${100 / validScale}%`,
                  height: `${100 / validScale}%`,
                }
              : undefined
          }
        >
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
        <Connection state={state} onClose={onClose} take={() => writer.current?.take()} />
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

type ViewState = LinkState | "recovering" | "elsewhere";
function Connection({ state, onClose, take }: { state: ViewState; onClose?: () => void; take(): void }) {
  if (state === "live") return null;
  return (
    <div className={s.overlay} role="status">
      {state === "connecting" && "연결 중"}
      {state === "recovering" && "다시 연결 중 · 입력 전송 안 됨"}
      {state === "lost" && "연결 끊김 · 입력 전송 안 됨"}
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
