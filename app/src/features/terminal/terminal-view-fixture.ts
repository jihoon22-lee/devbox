import { vi } from "vitest";

export const mock = {
  terms: [] as any[],
  links: [] as any[],
  fits: [] as any[],
  searches: [] as any[],
  webgl: [] as any[],
  callbacks: [] as (() => void)[],
  client: {
    call: vi.fn(async () => ({ path: "/daemon/says" })),
    // ShellScreen mounts AgentDataProvider, which watches deletions even with no agent pane.
    subscribe: vi.fn(() => vi.fn()),
    state: "ready",
    welcomeCount: 0,
  },
  create: vi.fn(async () => ({ id: "s2" })),
  openError: false,
  webglError: false,
};
vi.mock("../../rpc/RpcProvider", () => ({
  useRpc: () => mock.client,
  useRpcSession: () => ({ client: mock.client, state: "ready", generation: 0 }),
}));
vi.mock("../../rpc/query", () => ({
  useRpcMutation: () => ({ isPending: false }),
  useRpcQuery: () => ({ data: { items: [] } }),
  useTopicInvalidation: () => {},
  confirmPolicy: () => "always",
}));
vi.mock("./useSessions", async (importOriginal) => {
  const items = ["s1", "s2", "s3"].map((id) => ({
    id,
    projectId: null,
    title: id,
    cwd: "/fixture",
    command: "bash",
    alive: true,
    kind: "shell",
    createdMs: 1,
  }));
  return {
    ...(await importOriginal<typeof import("./useSessions")>()),
    useSessionItems: () => items,
    useSessions: () => ({ data: { rev: "1", items }, dataUpdatedAt: 1, items, isError: false, isFetching: false }),
    useCreateSession: () => mock.create,
  };
});
vi.mock("./link", () => ({
  TerminalLink: class {
    open = vi.fn(async () => this.options.onState("live"));
    suspend = vi.fn(async () => {});
    extendedKeys = true;
    input = vi.fn();
    resize = vi.fn();
    dispose = vi.fn();
    constructor(
      public client: unknown,
      public options: any,
    ) {
      mock.links.push(this);
    }
  },
}));
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    unicode = { activeVersion: "" };
    options: any;
    events: Record<string, Function> = {};
    oscCodes: number[] = [];
    parser = {
      registerCsiHandler: (_: unknown, cb: Function) => {
        this.events.csi = cb;
        return { dispose: vi.fn() };
      },
      registerOscHandler: (code: number) => {
        this.oscCodes.push(code);
        return { dispose: vi.fn() };
      },
    };
    open = vi.fn(() => {
      if (mock.openError) throw new Error("open failed");
    });
    dispose = vi.fn();
    focus = vi.fn();
    write = vi.fn();
    reset = vi.fn();
    paste = vi.fn();
    input = vi.fn((data: string) => this.events.data?.(data));
    resize = vi.fn((c: number, r: number) => {
      this.cols = c;
      this.rows = r;
    });
    hasSelection = () => true;
    getSelection = () => "selection";
    loadAddon = vi.fn();
    attachCustomKeyEventHandler = (cb: Function) => {
      this.events.key = cb;
    };
    constructor(options: any) {
      this.options = options;
      mock.terms.push(this);
    }
    onData = (cb: Function) => this.listen("data", cb);
    onKey = (cb: Function) => this.listen("key-data", cb);
    onBinary = (cb: Function) => this.listen("binary", cb);
    onResize = (cb: Function) => this.listen("resize", cb);
    onBell = (cb: Function) => this.listen("bell", cb);
    onTitleChange = (cb: Function) => this.listen("title", cb);
    listen(name: string, cb: Function) {
      this.events[name] = cb;
      return { dispose: vi.fn() };
    }
  },
}));
vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    fit = vi.fn();
    constructor() {
      mock.fits.push(this);
    }
  },
}));
vi.mock("@xterm/addon-search", () => ({
  SearchAddon: class {
    findNext = vi.fn();
    findPrevious = vi.fn();
    clearDecorations = vi.fn();
    constructor() {
      mock.searches.push(this);
    }
  },
}));
vi.mock("@xterm/addon-unicode11", () => ({ Unicode11Addon: class {} }));
vi.mock("@xterm/addon-web-links", () => ({ WebLinksAddon: class {} }));
vi.mock("@xterm/addon-webgl", () => ({
  WebglAddon: class {
    dispose = vi.fn();
    onContextLoss = (cb: () => void) => {
      mock.callbacks.push(cb);
      return { dispose: vi.fn() };
    };
    constructor() {
      if (mock.webglError) throw new Error("no WebGL");
      mock.webgl.push(this);
    }
  },
}));
