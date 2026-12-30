import { type ComponentType, useEffect, useState, useSyncExternalStore } from "react";
import { Button } from "./Button";
import { ErrorState } from "./ErrorState";

/** Share one on-demand import and its retry state across open panes. */
export function deferredLoad<T extends object>(load: () => Promise<T>) {
  type State = { value?: T; retry?: () => void };
  let state: State = {};
  let loading = false;
  const listeners = new Set<() => void>();
  const subscribe = (update: () => void) => {
    listeners.add(update);
    return () => listeners.delete(update);
  };
  const snapshot = () => state;
  const publish = (next: State) => {
    state = next;
    for (const update of listeners) update();
  };
  function start() {
    if (loading || state.value) return;
    loading = true;
    if (state.retry) publish({});
    void load().then(
      (value) => {
        loading = false;
        publish({ value });
      },
      () => {
        loading = false;
        publish({ retry: start });
      },
    );
  }
  return function useLoad(active: boolean) {
    const current = useSyncExternalStore(subscribe, snapshot);
    useEffect(() => {
      if (active && !current.value && !current.retry) start();
    }, [active, current]);
    return current;
  };
}

/** A returning pane mounts synchronously with its current props, and an import
 * finishing after a tab switch mounts nothing. */
export function deferredScreen<P extends object>(
  name: string,
  load: () => Promise<ComponentType<P>>,
  needed?: (props: P) => boolean,
) {
  const useLoad = deferredLoad(load);
  // A grid uses one subscription and one retry outside its inert previews.
  function useScreen(active: boolean) {
    const { value: View, retry } = useLoad(active);
    return { View, retry };
  }
  function DeferredScreen(props: P) {
    const active = needed?.(props) ?? true;
    const { View, retry } = useScreen(active);
    // Keep an opened dialog's draft, but never start it after the user left.
    const [opened, setOpened] = useState(!needed || (active && !!View));
    if (View && active && !opened) setOpened(true);
    if (View && (active || opened)) return <View {...props} />;
    if (!active) return null;
    if (retry)
      return (
        <ErrorState title={`${name} 화면을 불러오지 못했습니다`} action={<Button onClick={retry}>다시 시도</Button>} />
      );
    return <p role="status">{name} 화면을 여는 중…</p>;
  }
  return Object.assign(DeferredScreen, { useScreen });
}
