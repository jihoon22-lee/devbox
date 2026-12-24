/**
 * The tools that the journeys of `chat.spec.ts` run with. A further tool is a further entry here and a profile in
 * `support.ts`: the journeys stay as they are.
 */
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Stack } from "./support";

export type Received =
  | { what: "open" | "answer" | "interrupt" }
  /** A command is `/<name> <arguments>` whatever the tool writes for it. */
  | { what: "instruct" | "steer"; text: string; command: boolean };

export interface ChatTool {
  name: "synthetic" | "codex";
  /** As the start form names it. */
  profile: string;
  /** Whether it may take a text that begins with `/` for a command, so that the daemon does not send one. */
  slashText: boolean;
  /** Writes the script of the tool, before it is started. */
  prepare(stack: Stack): void;
  /** What the tool was given, in the order it came. `folder`: only by the conversations in that work folder. */
  received(stack: Stack, folder?: string): Received[];
}

/** What the tools say they can do, beside what a text asks for. */
const COMMANDS = [
  { name: "review", description: "바뀐 코드를 살펴본다" },
  { name: "rename", description: "이름을 바꾼다" },
];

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
  open?: object;
  command?: { type: string; content?: { type: string; text?: string; name?: string; args?: string } };
}

function synthetic({ open, command }: SyntheticLine): Received[] {
  if (open) return [{ what: "open" }];
  if (command?.type === "answer" || command?.type === "interrupt") return [{ what: command.type }];
  if (command?.type !== "instruct" && command?.type !== "steer") return [];
  const { type, text, name, args } = command.content!;
  const asked = type === "command";
  return [{ what: command.type, text: asked ? `/${name} ${args}`.trimEnd() : text!, command: asked }];
}

interface CodexLine {
  folder?: string;
  line?: {
    method?: string;
    result?: object;
    params?: { input?: { type: string; text?: string }[] };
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
      return [{ what, text: command ? said.replace(/^\$/, "/") : said, command }];
    }
  }
  return [];
}

export const CHAT_TOOLS: ChatTool[] = [
  {
    name: "synthetic",
    profile: "Chat Fake",
    slashText: true,
    prepare: (stack) => writeFileSync(stack.chatScript, JSON.stringify([{ on: "words", commands: COMMANDS }])),
    received: (stack, folder) =>
      linesOf<SyntheticLine>(`${stack.chatScript}.received.jsonl`, folder).flatMap(synthetic),
  },
  {
    name: "codex",
    profile: "Codex Fake",
    slashText: false,
    prepare: (stack) => writeFileSync(join(stack.codexHome, "fake.json"), JSON.stringify({ skills: COMMANDS })),
    received: (stack, folder) =>
      linesOf<CodexLine>(join(stack.codexHome, "fake-received.jsonl"), folder).flatMap(codex),
  },
];

/** The instructions among what was received, in their order. */
export const instructions = (received: Received[]) =>
  received.flatMap((each) => (each.what === "instruct" ? [each.text] : []));
