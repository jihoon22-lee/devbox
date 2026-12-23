import { SquareDashed, X } from "lucide-react";
import {
  type CSSProperties,
  type ReactNode,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { popupOpen } from "../shell/keymap";
import { SectionBoundary } from "../shell/SectionBoundary";
import { composing } from "./input";
import { CannotOpen, type PaneKind, type PaneKinds } from "./kinds";
import type { Label } from "./labels";
import { focusPane } from "./layout";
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

function Content({ render }: { render: () => ReactNode }) {
  return render();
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
  const close = () => void closeTargets([paneKey]);
  const holdsFocus = () => {
    const { focus } = useWorkbench.getState();
    return (
      focus?.key === paneKey &&
      focus.version > old &&
      !!frame.current?.contains(document.activeElement) &&
      !popupOpen() &&
      !composing()
    );
  };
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
      onFocus={() => {
        const { focus } = useWorkbench.getState();
        if (focus && focus.key !== paneKey) useWorkbench.setState({ focus: undefined });
        changeLayout((layout) => focusPane(layout, paneKey));
      }}
      onKeyDown={(event) => {
        if (event.key !== "Enter" || event.target !== event.currentTarget) return;
        event.preventDefault();
        if (kind?.ownsFocus) requestFocus(paneKey);
        else event.currentTarget.querySelector<HTMLElement>(`.${s.content} :is(${FOCUSABLE})`)?.focus();
      }}
    >
      <FocusTaker version={focusRequest} frame={frame} />
      {header && (
        <header className={s.header}>
          <span className={s.icon} aria-hidden="true">
            {kind?.icon ?? <SquareDashed size={14} />}
          </span>
          <span className={s.title}>{label.title}</span>
          {label.project && <span className={s.project}>{label.project}</span>}
          <button type="button" className={s.close} aria-label={`${label.title} 칸 닫기`} onClick={close}>
            <X size={12} aria-hidden="true" />
          </button>
        </header>
      )}
      <div key={target.kind} className={s.content}>
        <SectionBoundary resetKey={paneKey} onClose={close}>
          <PaneContext.Provider value={{ id, key: paneKey, active, focusRequest, holdsFocus }}>
            {kind ? <Content render={() => kind.render(target)} /> : <CannotOpen onClose={close} />}
          </PaneContext.Provider>
        </SectionBoundary>
      </div>
    </section>
  );
}
