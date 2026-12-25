import type { Check, ToolCheck, UnknownReason } from "../../../rpc/gen/rpc";

export interface ToolCard {
  id: string;
  name: string;
  group: "dev" | "agent";
  rows: Check[];
  ids: string[];
}

const DEV: Record<string, string> = {
  git: "Git",
  gh: "GitHub CLI",
  node: "Node.js",
  pnpm: "pnpm",
  rust: "Rust",
  tmux: "tmux",
  docker: "Docker",
};
/** In the order of the daemon's `AgentTool::ALL`. */
const AGENTS: Record<string, string> = {
  claude: "Claude Code",
  codex: "Codex",
  opencode: "opencode",
  pi: "pi",
  agy: "Antigravity",
};
const ORDER = Object.keys({ ...DEV, ...AGENTS });
const rank = (name: string) => (ORDER.includes(name) ? ORDER.indexOf(name) : ORDER.length);

export const toolName = (card: ToolCard) => card.id.slice("tool.".length);
export const knownTool = (name: string) => name in DEV || name in AGENTS;

/** A `tool.*` row that says where its tool is makes a card; its `auth.*` and `hook.*` rows join it. */
export function toolCards(checks: Check[]): { cards: ToolCard[]; other: Check[] } {
  const cards = checks
    .filter((check) => check.tool && check.id.startsWith("tool."))
    .map((check): ToolCard => {
      const name = check.id.slice("tool.".length);
      const rows = [check.id, `auth.${name}`, `hook.${name}`].flatMap(
        (id) => checks.find((row) => row.id === id) ?? [],
      );
      return {
        id: check.id,
        name: DEV[name] ?? AGENTS[name] ?? name,
        group: name in DEV ? "dev" : "agent",
        rows,
        ids: rows.map((row) => row.id),
      };
    })
    .sort((a, b) => rank(toolName(a)) - rank(toolName(b)));
  const taken = new Set(cards.flatMap((card) => card.ids));
  return { cards, other: checks.filter((check) => !taken.has(check.id)) };
}

/** The executable Devbox starts the tool from. */
export function runningPath(tool: ToolCheck): string | undefined {
  const place = tool.runs && tool[tool.runs];
  return place?.state === "found" ? place.path : undefined;
}

export const UNKNOWN_TEXT: Record<UnknownReason, string> = {
  shellNoAnswer: "대화형 셸이 5초 안에 답하지 않았습니다. ~/.bashrc에서 오래 걸리는 줄이 있는지 확인해 주세요.",
  versionNoAnswer: "찾았지만 버전을 확인하지 못했습니다.",
  notChecked: "점검이 끝나지 않았습니다. 다시 점검해 주세요.",
};
