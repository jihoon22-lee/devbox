// Settled and in-flight font loads can cross pane lifetimes. A waiter must
// not keep a disposed terminal alive if the browser never finishes loading.
type Listeners = Set<() => void>;
const fonts = new WeakMap<FontFaceSet, Map<number, Listeners | "ready">>();

function listen(set: FontFaceSet, size: number, done: () => void) {
  const loaded = fonts.get(set) ?? new Map<number, Listeners | "ready">();
  const existing = loaded.get(size);
  if (existing === "ready") {
    done();
    return;
  }
  const waiting = existing ?? new Set<() => void>();
  waiting.add(done);
  if (!existing) {
    fonts.set(set, loaded);
    loaded.set(size, waiting);
    const finish = (ok: boolean) => {
      if (loaded.get(size) === waiting) {
        if (ok) loaded.set(size, "ready");
        else loaded.delete(size);
      }
      for (const complete of waiting) complete();
      waiting.clear();
    };
    try {
      void set.load(`${size}px D2Coding`).then(
        () => finish(true),
        () => finish(false),
      );
    } catch {
      finish(false);
    }
  }
  return {
    dispose: () => waiting.delete(done),
    expire() {
      if (loaded.get(size) === waiting) loaded.delete(size);
    },
  };
}

export function terminalFont(set: FontFaceSet | undefined, size: number) {
  let waiter: ReturnType<typeof listen>;
  const loaded = new Promise<void>((resolve) => {
    if (set) waiter = listen(set, size, resolve);
    else resolve();
  });
  let timer: ReturnType<typeof setTimeout>;
  const deadline = new Promise<void>((resolve) => {
    timer = setTimeout(() => {
      waiter?.expire();
      resolve();
    }, 1500);
  });
  const ready = Promise.race([loaded, deadline]).finally(() => clearTimeout(timer));
  return {
    loaded,
    ready,
    dispose() {
      clearTimeout(timer);
      waiter?.dispose();
    },
  };
}
