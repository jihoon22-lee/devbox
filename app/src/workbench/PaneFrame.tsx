import { Ellipsis, SquareDashed, X } from "lucide-react";
import {
  type CSSProperties,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useInterestItems } from "../features/pins/Interests";
import { popupOpen } from "../shell/keymap";
import { SectionBoundary } from "../shell/SectionBoundary";
import { Menu } from "../ui";
import { focusActiveTab, useContextMenu } from "./ContextMenu";
import { beginDrag } from "./drag";
import { composing } from "./input";
import { CannotOpen, type PaneKind, type PaneKinds } from "./kinds";
import type { Label } from "./labels";
import { focusPane } from "./layout";
import { paneMenu } from "./menus";
import { closeTargets, requestFocus } from "./open";
import { PaneContext } from "./pane";
import { changeLayout, useWorkbench } from "./store";
import type { Target } from "./target";
import s from "./workbench.module.css";

/** The newest focus request a pane has acted on. A pane drawn again later does not act on it twice. */
let taken = 0;
/** Set when a pane leaves the screen with the focus inside. The body reads and clears it. */
export const departed = { focused: false };

const FOCUSABLE =
  'input:not([disabled]), textarea:not([disabled]), select:not([disabled]), button:not([disabled]), a[href], [tabindex]:not([tabindex="-1"]), [contenteditable="true"]';

/** Its own child ahead of the content, so that its effect runs before the screen's. */
function FocusTaker({ version, frame }: { version?: number; frame: RefObject<HTMLElement | null> }) {
  useEffect(() => {
    if (version === undefined || version <= taken) return;
    taken = version;
    // The user's action is done by now: a palette or a menu that opened the pane is gone or closing.
    if (popupOpen() || composing()) useWorkbench.setState({ focus: undefined });
    else frame.current?.focus({ preventScroll: true });
  }, [version, frame]);
  return null;
}

/** The head's own menu button. Its items follow the layout while it is open. */
function MenuButton({ paneKey, title, kinds }: { paneKey: string; title: string; kinds: PaneKinds }) {
  const interest = useInterestItems();
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  useWorkbench((state) => (open ? state.layout : undefined));
  return (
    <Menu
      open={open}
      onOpenChange={setOpen}
      items={open ? paneMenu(paneKey, kinds, interest) : []}
      // Back to the button. It goes with its pane, and then the active tab takes the focus.
      onCloseFocus={() => (button.current ? button.current.focus({ preventScroll: true }) : focusActiveTab())}
      trigger={
        <button ref={button} type="button" className={s.menu} aria-label={`${title} 칸 메뉴`}>
          <Ellipsis size={12} aria-hidden="true" />
        </button>
      }
    />
  );
}

/** Calls `render` inside the boundary, which then catches what it throws. */
function Content({ kind, target }: { kind: PaneKind<Target["kind"]>; target: Target }) {
  return kind.render(target);
}

export function PaneFrame({
  paneKey,
  id,
  target,
  kinds,
  label,
  active,
  header,
  style,
}: {
  paneKey: string;
  id: number;
  target: Target;
  kinds: PaneKinds;
  label: Label;
  active: boolean;
  header: boolean;
  style: CSSProperties;
}) {
  const frame = useRef<HTMLElement>(null);
  const [old] = useState(() => taken);
  const version = useWorkbench((state) => (state.focus?.key === paneKey ? state.focus.version : undefined));
  const focusRequest = version !== undefined && version > old ? version : undefined;
  const kind = kinds[target.kind] as PaneKind<Target["kind"]> | undefined;
  // What the screen gets stays the same while the pane's own values do: a divider that moves
  // must not draw a shell, an editor or a long log again.
  const close = useCallback(() => void closeTargets([paneKey]), [paneKey]);
  const holdsFocus = useCallback(() => {
    const { focus } = useWorkbench.getState();
    // On the frame itself: a user who went on to a field inside the pane stays there.
    return (
      focus?.key === paneKey &&
      focus.version > old &&
      document.activeElement === frame.current &&
      !popupOpen() &&
      !composing()
    );
  }, [paneKey, old]);
  const info = useMemo(
    () => ({ id, key: paneKey, active, focusRequest, holdsFocus }),
    [id, paneKey, active, focusRequest, holdsFocus],
  );
  const content = useMemo(
    () => (kind ? <Content kind={kind} target={target} /> : <CannotOpen onClose={close} />),
    [kind, target, close],
  );
  const interest = useInterestItems();
  const menu = useContextMenu((key) => paneMenu(key, kinds, interest));
  useLayoutEffect(() => {
    const node = frame.current;
    return () => {
      if (node?.contains(document.activeElement)) departed.focused = true;
    };
  }, []);

  return (
    <section
      ref={frame}
      className={s.pane}
      style={style}
      aria-label={label.project ? `${label.title} · ${label.project}` : label.title}
      aria-current={active ? "true" : undefined}
      tabIndex={-1}
      data-pane-target={paneKey}
      data-active={active || undefined}
      onFocus={(event) => {
        // React also brings here the focus of a dialog or menu that the screen put elsewhere.
        if (!event.currentTarget.contains(event.target)) return;
        const { focus, cycle } = useWorkbench.getState();
        if (focus && focus.key !== paneKey) useWorkbench.setState({ focus: undefined });
        // The focus that follows a step through the recent tabs is part of it: their order stays.
        changeLayout((layout) => focusPane(layout, paneKey, !!cycle));
      }}
      onKeyDown={(event) => {
        const head = event.currentTarget.querySelector(":scope > header");
        if (event.target === event.currentTarget && head && menu.onKeyDown(paneKey, event, head)) return;
        if (event.key !== "Enter" || event.target !== event.currentTarget) return;
        event.preventDefault();
        const { ownsFocus } = kind ?? {};
        if (typeof ownsFocus === "function" ? ownsFocus(target) : ownsFocus) requestFocus(paneKey);
        else event.currentTarget.querySelector<HTMLElement>(`.${s.content} :is(${FOCUSABLE})`)?.focus();
      }}
    >
      <FocusTaker version={focusRequest} frame={frame} />
      {header && (
        <header
          className={s.header}
          // The events of an open menu come here too, though it is not inside the head on screen.
          onContextMenu={(event) => {
            if (event.currentTarget.contains(event.target as Node)) menu.onContextMenu(paneKey, event);
          }}
          onKeyDown={(event) => {
            if (event.currentTarget.contains(event.target as Node)) menu.onKeyDown(paneKey, event);
          }}
          onPointerDown={(event) => {
            const pressed = event.target as Element;
            if (event.currentTarget.contains(pressed) && !pressed.closest("button"))
              beginDrag(event, { pane: paneKey });
          }}
        >
          <span className={s.icon} aria-hidden="true">
            {kind?.icon ?? <SquareDashed size={14} />}
          </span>
          <span className={s.title}>{label.title}</span>
          {label.project && <span className={s.project}>{label.project}</span>}
          <MenuButton paneKey={paneKey} title={label.title} kinds={kinds} />
          <button
            type="button"
            className={s.close}
            aria-label={`${label.title} 칸 닫기`}
            // The press must not take the focus from the pane the user is in.
            onMouseDown={(event) => event.preventDefault()}
            onClick={close}
          >
            <X size={12} aria-hidden="true" />
          </button>
        </header>
      )}
      {menu.element}
      <div key={target.kind} className={s.content}>
        <SectionBoundary resetKey={paneKey} onClose={close}>
          <PaneContext.Provider value={info}>{content}</PaneContext.Provider>
        </SectionBoundary>
      </div>
    </section>
  );
}
