import { Component, createContext, lazy, type ReactNode, Suspense, useContext, useMemo, useState } from "react";
import { Button, Dialog } from "../../../ui";
import { composing } from "../../../workbench/input";
import type { DraftTarget } from "./draft";
import s from "./Surface.module.css";
import { surfaceSource } from "./source";

const Panel = lazy(() => import("./SurfacePanel").then(({ SurfacePanel }) => ({ default: SurfacePanel })));
interface Selection {
  raw: string;
  target?: DraftTarget;
}
const Presenter = createContext<((show: Selection) => void) | undefined>(undefined);

// A missing lazy chunk after an update must not unmount the surrounding conversation.
class Boundary extends Component<{ children: ReactNode; raw: string; close: () => void }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <Dialog
        title="구조화된 결과"
        open
        onOpenChange={(open) => {
          if (!open) this.props.close();
        }}
        footer={<Button onClick={this.props.close}>닫기</Button>}
      >
        <div className={s.stack}>
          <p role="status">결과 화면을 열 수 없어 원문으로 표시합니다.</p>
          <pre>{this.props.raw}</pre>
        </div>
      </Dialog>
    );
  }
}

// The dialog is a sibling of the virtual list and selection menu. Scrolling away its source
// row neither loses the current edits nor forwards keys from the dialog to the log.
export function SurfaceHost({ children, writable = false }: { children: ReactNode; writable?: boolean }) {
  const [active, set] = useState<Selection>();
  const close = () => set(undefined);
  return (
    <>
      <Presenter.Provider value={set}>{children}</Presenter.Provider>
      {active && (
        <Boundary raw={active.raw} close={close}>
          <Suspense fallback={<span role="status">결과 확인 중…</span>}>
            <Panel raw={active.raw} source={active.target} writable={writable} close={close} />
          </Suspense>
        </Boundary>
      )}
    </>
  );
}

export function SurfaceButton({ text, destination }: { text: string; destination?: () => DraftTarget | undefined }) {
  const raw = useMemo(() => surfaceSource(text), [text]);
  const open = useContext(Presenter);
  if (!raw || !open) return null;
  return (
    <div className={s.open}>
      <Button
        size="sm"
        onClick={() => {
          if (!composing()) open({ raw, target: destination?.() });
        }}
      >
        구조화된 결과 열기
      </Button>
    </div>
  );
}
