/**
 * The tools that the journeys of `chat.spec.ts` run with. A further tool is a further entry here and a profile in
 * `support.ts`: the journeys stay as they are.
 */
import { randomUUID } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { queue } from "./chatQueue";
import { answered, log, openChat, send } from "./chatScreen";
import { expect, type Stack } from "./support";

const SETTINGS = ["model", "effort", "permission"] as const;
type SettingKey = (typeof SETTINGS)[number];
type Settings = Partial<Record<SettingKey, string>>;

export type Received =
  | { what: "open" | "answer" | "interrupt" }
  /** Another value than the tool had. It stands before what it came with. */
  | { what: "setting"; key: SettingKey }
  /** A command is `/<name> <arguments>` whatever the tool writes for it. */
  | { what: "instruct" | "steer"; text: string; command: boolean };

export interface ChatTool {
  name: "synthetic" | "codex" | "claude" | "antigravity" | "opencode" | "pi" | "omp";
  /** As the start form names it. */
  profile: string;
  /** Whether it may take a text that begins with `/` for a command, so that the daemon does not send one. */
  slashText: boolean;
  images: boolean;
  /** The two commands it offers, in their order. */
  commands: typeof COMMANDS;
  /** Its settings, by their names on the screen. */
  settings: {
    /** Its own model, and another one. */
    first: string;
    second: string;
    /** Clearing the override asks the tool for its current model. */
    keepsCurrentModel?: boolean;
    refused: string;
    /** Whether it refuses `refused` with the instruction, or as soon as it is chosen. */
    refusedBy: "instruction" | "setting";
    /** A reasoning of the models that it refuses as soon as it is chosen. */
    refusedEffort?: string;
    /** The permission it opens with, and one that allows more. */
    narrow?: string;
    wide?: string;
    /** The button that confirms `wide`. Without it [권한 넓히기]. */
    button?: "권한 바꾸기";
  };
  /** What its cards say: the button that lets a command run, what is said after it, and the fields of `ask`. */
  card: typeof APPROVAL;
  /** Writes the script of the tool, before it is started. */
  prepare(stack: Stack, turnReady?: string): void;
  /** Refuses the open approval. What is reserved goes on after it. */
  refuse(page: Page): Promise<void>;
  /** What the tool was given, in the order it came. `folder`: only by the conversations in that work folder. */
  received(stack: Stack, folder?: string): Received[];
}

/** What the tools say they can do, beside what a text asks for. */
const described = (first: string, second: string) => [
  { name: first, description: "바뀐 코드를 살펴본다" },
  { name: second, description: "이름을 바꾼다" },
];
const COMMANDS = described("review", "rename");
/** Of the names these two really have. OpenCode's `review` needs a terminal and is not offered. */
const OPENCODE = described("report", "browser");
const ANTIGRAVITY = described("plan", "schedule");
/** Of omp, `jobs` is the one that ends background work: without it no such work can be ended. */
const OMP = described("jobs", "rename");

const APPROVAL = { allow: "이번만 허용", allowed: "허용함", question: /색/ };
/** Pi asks for no approval. One of its extensions does, with a yes or no question. */
const CONFIRM = { allow: "확인", allowed: "답함", question: /고르기/ };

const [FIRST, SECOND, REFUSED] = ["Alpha", "Beta", "Gamma"] as const;
/** The value that the fake tools refuse. */
const REFUSES = "refused";
const MODELS = [
  { value: "alpha", label: FIRST, isDefault: true },
  { value: "beta", label: SECOND, isDefault: false },
  { value: REFUSES, label: REFUSED, isDefault: false },
];
const SYNTHETIC_MODELS = MODELS.map((model) => ({ ...model, efforts: ["low", REFUSES] }));
const CODEX_MODELS = MODELS.map(({ value, label, isDefault }) => ({
  id: value,
  model: value,
  displayName: label,
  hidden: false,
  supportedReasoningEfforts: [{ reasoningEffort: "medium", description: "" }],
  defaultReasoningEffort: "medium",
  isDefault,
}));
/** This tool names a model by its value. The first one is its own. */
const CLAUDE_MODELS = ["opus", "sonnet", REFUSES] as const;
const RPC_SETTINGS = {
  first: "mock-a",
  second: "mock-b",
  keepsCurrentModel: true,
  refused: REFUSES,
  refusedBy: "setting",
} as const;
const RPC_MODELS = [RPC_SETTINGS.first, RPC_SETTINGS.second, REFUSES].map((id) => ({ provider: "mock", id }));

const press = (within: Locator, name: string) => within.getByRole("button", { name, exact: true }).click();
const refuse = (page: Page) => press(log(page), "거절");
/** For a tool whose answer ends with a refusal: its one button says so, and a stop holds what is reserved. */
async function refuseAndStop(page: Page) {
  await press(log(page), "거절하고 중단");
  await press(queue(page), "계속");
}

/** The lines a tool wrote down. The last one may still be on its way. */
function linesOf<Line extends { folder?: string }>(path: string, folder: string | undefined): Line[] {
  if (!existsSync(path)) return [];
  const lines: Line[] = readFileSync(path, "utf8")
    .split("\n")
    .slice(0, -1)
    .map((line) => JSON.parse(line));
  return folder === undefined ? lines : lines.filter((line) => line.folder === folder);
}

interface SyntheticLine {
  folder?: string;
  open?: { settings: Settings };
  command?: {
    type: string;
    content?: { type: string; text?: string; name?: string; args?: string };
    settings?: Settings;
    key?: SettingKey;
    value?: string;
  };
}

/** Of one conversation: this tool is told all its settings with each instruction. */
function synthetic(lines: SyntheticLine[]): Received[] {
  let held: Settings = {};
  const told = (next: Settings): Received[] => {
    const changed = SETTINGS.filter((key) => next[key] !== held[key]);
    held = next;
    return changed.map((key) => ({ what: "setting", key }));
  };
  return lines.flatMap(({ open, command }): Received[] => {
    if (open) return [...told(open.settings), { what: "open" }];
    if (command?.type === "answer" || command?.type === "interrupt") return [{ what: command.type }];
    if (command?.type === "set") return told({ ...held, [command.key!]: command.value });
    if (command?.type !== "instruct" && command?.type !== "steer") return [];
    const { type, text, name, args } = command.content!;
    const asked = type === "command";
    return [
      ...told(command.settings ?? held),
      { what: command.type, text: asked ? `/${name} ${args}`.trimEnd() : text!, command: asked },
    ];
  });
}

interface CodexLine {
  folder?: string;
  line?: {
    method?: string;
    result?: object;
    params?: { input?: { type: string; text?: string }[]; model?: string; effort?: string; approvalPolicy?: unknown };
  };
}

function codex({ line }: CodexLine): Received[] {
  // Without a method it is an answer to what Codex asked.
  if (line?.result) return [{ what: "answer" }];
  switch (line?.method) {
    case "thread/start":
    case "thread/resume":
      return [{ what: "open" }];
    case "turn/interrupt":
      return [{ what: "interrupt" }];
    case "turn/start":
    case "turn/steer": {
      const input = line.params!.input!;
      const said = input.find(({ type }) => type === "text")!.text!;
      // A command is a skill: its name is written `$<name>`.
      const command = input.some(({ type }) => type === "skill");
      const what = line.method === "turn/start" ? "instruct" : "steer";
      const { model, effort, approvalPolicy } = line.params!;
      // Codex is told only what changes.
      const told = { model, effort, permission: approvalPolicy };
      return [
        ...SETTINGS.filter((key) => told[key] !== undefined).map((key) => ({ what: "setting" as const, key })),
        { what, text: command ? said.replace(/^\$/, "/") : said, command },
      ];
    }
  }
  return [];
}

interface ClaudeLine {
  pid: number;
  folder?: string;
  start?: { args: string[] };
  line?: {
    type: string;
    priority?: "later" | "next";
    message?: { content: { text: string }[] };
    request?: {
      subtype: string;
      hooks?: object | null;
      model?: string;
      mode?: string;
      settings?: { effortLevel?: string | null };
    };
    response?: { response?: { behavior?: string } };
  };
}

/** Of one conversation: this tool is told a setting on its command line, or with a line of its own. */
function claude(lines: ClaudeLine[]): Received[] {
  let held: Settings = {};
  const told = (next: Partial<Record<SettingKey, string | null>>): Received[] =>
    SETTINGS.filter((key) => key in next).flatMap((key) => {
      const value = next[key] === "default" ? undefined : (next[key] ?? undefined);
      if (value === held[key]) return [];
      held = { ...held, [key]: value };
      return [{ what: "setting", key }];
    });
  const openedWith = new Map<number, string[]>();
  const option = (pid: number, name: string) =>
    openedWith
      .get(pid)
      ?.find((word) => word.startsWith(`${name}=`))
      ?.slice(name.length + 1);
  return lines.flatMap(({ pid, start, line }): Received[] => {
    if (start) openedWith.set(pid, start.args);
    const request = line?.request;
    // Only the first `initialize` of a process names hooks.
    if (request?.hooks) {
      const settings = {
        model: option(pid, "--model"),
        effort: option(pid, "--effort"),
        permission: option(pid, "--permission-mode"),
      };
      return [...told(settings), { what: "open" }];
    }
    switch (request?.subtype) {
      case "interrupt":
        return [{ what: "interrupt" }];
      case "set_model":
        return told({ model: request.model });
      case "set_permission_mode":
        return told({ permission: request.mode });
      case "apply_flag_settings":
        // It carries other settings of the tool too.
        return "effortLevel" in request.settings! ? told({ effort: request.settings.effortLevel }) : [];
    }
    if (line?.type === "control_response") return line.response?.response?.behavior ? [{ what: "answer" }] : [];
    if (line?.type !== "user") return [];
    const text = line.message!.content.find((part) => part.text !== undefined)!.text;
    // Not an instruction: Devbox compacts the context with it.
    if (text === "/compact") return [];
    // A text that begins with `/` is never sent as one.
    return [{ what: line.priority === "next" ? "steer" : "instruct", text, command: text.startsWith("/") }];
  });
}

interface AcpLine {
  folder?: string;
  arguments?: string[];
  opencode?: { OPENCODE_CONFIG_PROJECT_DISABLE?: string; OPENCODE_CONFIG_CONTENT?: string };
  line?: { method?: string; result?: object; params?: { configId?: string; prompt?: { text: string }[] } };
}

const writeWords = (folder: string, commands: typeof COMMANDS, models?: typeof RPC_MODELS) =>
  writeFileSync(join(folder, "fake.json"), JSON.stringify({ words: true, commands, models }));

/** OpenCode and Antigravity. What goes into an answer of Antigravity is a prompt like any other. */
function acp({ arguments: args, opencode, line }: AcpLine): Received[] {
  // OpenCode receives the chosen permission in the environment of the reopened process.
  if (
    args?.at(-1) === "acp" &&
    opencode?.OPENCODE_CONFIG_PROJECT_DISABLE === "1" &&
    opencode.OPENCODE_CONFIG_CONTENT?.includes('"effect":"ask"')
  )
    return [{ what: "setting", key: "permission" }];
  // Without a method it is an answer to what the tool asked.
  if (line?.result) return [{ what: "answer" }];
  switch (line?.method) {
    case "session/new":
    case "session/resume":
      return [{ what: "open" }];
    case "session/cancel":
      return [{ what: "interrupt" }];
    case "session/set_config_option": {
      const key = line.params?.configId;
      if (key === "mode") return [{ what: "setting", key: "permission" }];
      if (key === "model") return [{ what: "setting", key }];
      if (key === "effort" || key === "thought_level") return [{ what: "setting", key: "effort" }];
      return [];
    }
    case "session/prompt":
    case "_session/steering": {
      const text = line.params!.prompt!.flatMap((part) => part.text ?? []).join("\n");
      // Not an instruction: Devbox compacts the context with it.
      if (text === "/compact") return [];
      const what = line.method === "session/prompt" ? "instruct" : "steer";
      // A text that begins with `/` is never sent as one.
      return [{ what, text, command: text.startsWith("/") }];
    }
  }
  return [];
}

interface RpcLine {
  folder?: string;
  args?: string[];
  type?: string;
  message?: string;
  streamingBehavior?: "steer";
}

/** Pi and omp. */
function rpc({ args, type, message, streamingBehavior }: RpcLine): Received[] {
  if (args) {
    // omp receives a wider permission only when it reopens.
    const mode = args.lastIndexOf("--approval-mode");
    if (mode >= 0 && args[mode + 1] === "yolo") return [{ what: "setting", key: "permission" }, { what: "open" }];
    return [{ what: "open" }];
  }
  switch (type) {
    case "set_model":
      return [{ what: "setting", key: "model" }];
    case "set_thinking_level":
      return [{ what: "setting", key: "effort" }];
    case "extension_ui_response":
      return [{ what: "answer" }];
    case "abort":
    case "abort_and_restore_queue":
      return [{ what: "interrupt" }];
    case "prompt": {
      const text = message!;
      // Not an instruction: Devbox ends background work of omp with it.
      if (text.startsWith("/jobs kill ")) return [];
      // A text that begins with `/` is never sent as one.
      return [{ what: streamingBehavior ? "steer" : "instruct", text, command: text.startsWith("/") }];
    }
  }
  return [];
}

export const CHAT_TOOLS: ChatTool[] = [
  {
    name: "synthetic",
    profile: "Chat Fake",
    images: false,
    slashText: true,
    commands: COMMANDS,
    card: APPROVAL,
    settings: {
      first: FIRST,
      second: SECOND,
      refused: REFUSED,
      refusedBy: "instruction",
      refusedEffort: REFUSES,
      narrow: "읽기만",
      wide: "모두 허용",
    },
    prepare: (stack) =>
      writeFileSync(stack.chatScript, JSON.stringify([{ on: "words", commands: COMMANDS, models: SYNTHETIC_MODELS }])),
    refuse,
    received: (stack, folder) => synthetic(linesOf<SyntheticLine>(`${stack.chatScript}.received.jsonl`, folder)),
  },
  {
    name: "codex",
    profile: "Codex Fake",
    images: true,
    slashText: false,
    commands: COMMANDS,
    card: APPROVAL,
    settings: {
      first: FIRST,
      second: SECOND,
      refused: REFUSED,
      refusedBy: "instruction",
      narrow: "폴더 안에서 쓰기",
      wide: "모두 허용",
    },
    prepare: (stack) =>
      writeFileSync(join(stack.codexHome, "fake.json"), JSON.stringify({ skills: COMMANDS, models: CODEX_MODELS })),
    refuse,
    received: (stack, folder) =>
      linesOf<CodexLine>(join(stack.codexHome, "fake-received.jsonl"), folder).flatMap(codex),
  },
  {
    name: "claude",
    profile: "Claude Fake",
    images: true,
    slashText: true,
    commands: COMMANDS,
    card: APPROVAL,
    settings: {
      first: CLAUDE_MODELS[0],
      second: CLAUDE_MODELS[1],
      refused: REFUSES,
      refusedBy: "setting",
      narrow: "실행 전에 묻기",
      wide: "파일 수정 허용",
    },
    prepare: (stack, turnReady) =>
      writeFileSync(
        join(stack.claudeHome, "fake.json"),
        JSON.stringify({ words: true, commands: COMMANDS, models: CLAUDE_MODELS, turnReady }),
      ),
    refuse,
    received: (stack, folder) => claude(linesOf<ClaudeLine>(join(stack.claudeHome, "fake-received.jsonl"), folder)),
  },
  {
    name: "antigravity",
    profile: "Antigravity Fake",
    images: true,
    slashText: true,
    commands: ANTIGRAVITY,
    card: APPROVAL,
    settings: {
      first: "Gemini 4 Neon",
      second: "Gemini 4 Carbon",
      refused: REFUSES,
      refusedBy: "setting",
      narrow: "실행 전에 묻기",
      wide: "폴더 안 수정은 묻지 않기",
    },
    prepare: (stack) => writeWords(stack.antigravityHome, ANTIGRAVITY),
    refuse: refuseAndStop,
    received: (stack, folder) => linesOf<AcpLine>(join(stack.antigravityHome, "received.jsonl"), folder).flatMap(acp),
  },
  {
    name: "opencode",
    profile: "OpenCode Fake",
    images: true,
    slashText: true,
    commands: OPENCODE,
    card: APPROVAL,
    settings: {
      first: "Mock / Mock One",
      second: "Mock / Mock Two",
      refused: REFUSES,
      refusedBy: "setting",
      narrow: "도구 설정대로",
      wide: "실행 전에 묻기",
      button: "권한 바꾸기",
    },
    prepare: (stack) => writeWords(stack.opencodeHome, OPENCODE),
    refuse: refuseAndStop,
    received: (stack, folder) => linesOf<AcpLine>(join(stack.opencodeHome, "received.jsonl"), folder).flatMap(acp),
  },
  {
    name: "pi",
    profile: "Pi Fake",
    images: true,
    slashText: true,
    commands: COMMANDS,
    card: CONFIRM,
    settings: RPC_SETTINGS,
    prepare: (stack) => writeWords(stack.piHome, COMMANDS, RPC_MODELS),
    refuse,
    received: (stack, folder) => linesOf<RpcLine>(join(stack.piHome, "fake-received.jsonl"), folder).flatMap(rpc),
  },
  {
    name: "omp",
    profile: "Omp Fake",
    images: true,
    slashText: true,
    commands: OMP,
    card: APPROVAL,
    settings: { ...RPC_SETTINGS, narrow: "실행 전에 묻기", wide: "묻지 않고 실행" },
    prepare: (stack) => writeWords(stack.ompHome, OMP, RPC_MODELS),
    refuse,
    received: (stack, folder) => linesOf<RpcLine>(join(stack.ompHome, "fake-received.jsonl"), folder).flatMap(rpc),
  },
];

/** The instructions among what was received, in their order. */
export const instructions = (received: Received[]) =>
  received.flatMap((each) => (each.what === "instruct" ? [each.text] : []));

/** The same two read-only targets, confirmed at start or after the first turn. */
export async function beginDelegation(page: Page, stack: Stack, enable: "at start" | "in chat") {
  const targets = [
    { profile: "codex-fake", label: "Codex Fake", name: "검토", permission: "read-only" },
    { profile: "chat", label: "Chat Fake", name: "시험", permission: "narrow" },
  ];
  const parent = CHAT_TOOLS.find((tool) => tool.name === "claude")!;
  const folder = join(stack.home, "delegate");
  mkdirSync(folder);
  const turnReady = join(stack.claudeHome, "turn-ready");
  parent.prepare(stack, turnReady);
  writeFileSync(join(stack.codexHome, "fake.json"), JSON.stringify({ models: CODEX_MODELS, child: true }));
  writeFileSync(stack.chatScript, JSON.stringify([{ on: "words", child: true, models: SYNTHETIC_MODELS }]));
  const { id } = await stack.rpc("agents.start", {
    requestId: randomUUID(),
    target: { kind: "directory", path: folder, projectId: null },
    profile: "claude-fake",
    mode: "chat",
    title: "맡기는 대화",
    prompt: "시작 전",
    settings: { permission: "default" },
    delegation:
      enable === "at start"
        ? targets.map(({ name, profile, permission }) => ({
            name,
            profile,
            settings: { permission },
            place: { kind: "folder" as const, path: folder },
            shared: false,
            confirm: true,
            step: "reads" as const,
          }))
        : undefined,
  });
  const idle = () => expect.poll(async () => (await stack.rpc("agents.get", { id })).state).toBe("idle");
  const opens = () => parent.received(stack, folder).filter((event) => event.what === "open");
  await openChat(page, stack, id);
  await answered(page, "시작 전");
  if (enable === "in chat") {
    expect(opens()).toHaveLength(1);
    await page.getByRole("button", { name: "작업 위임: 꺼짐", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "작업 위임" });
    for (const { label, name } of targets) {
      await press(dialog, "대상 추가");
      const form = page.getByRole("dialog", { name: "대상 추가" });
      await form.getByRole("combobox", { name: "도구" }).click();
      await page.getByRole("option", { name: label, exact: true }).click();
      await form.getByRole("button", { name: /^권한 / }).click();
      await page.getByRole("menuitemradio", { name: "읽기만", exact: true }).click();
      await form.getByLabel("이름", { exact: true }).fill(name);
      await press(form, "확인");
    }
    await dialog.getByRole("checkbox", { name: "작업 위임 켜기" }).check();
    await press(dialog, "저장");
    await expect(dialog).toBeHidden({ timeout: 15_000 });
  }
  await expect(page.getByRole("button", { name: "작업 위임: 켜짐", exact: true })).toBeVisible();
  await expect.poll(async () => (await stack.rpc("agents.delegation", { id })).link).toBe("on");
  // Claude can connect the MCP server before it reads initialize on stdin.
  await idle();
  expect(opens()).toHaveLength(enable === "in chat" ? 2 : 1);
  await answered(page, "시작 전");
  return {
    id,
    // The MCP socket can overtake the turn notification on stdout.
    async delegate(window: Page, text: string) {
      await idle();
      rmSync(turnReady, { force: true });
      await send(window, text);
      await expect.poll(async () => (await stack.rpc("agents.conversation", { id })).turn?.id).toBeTruthy();
      writeFileSync(turnReady, "");
    },
    received: () => instructions(parent.received(stack, folder)),
    folder,
    idle,
  };
}
