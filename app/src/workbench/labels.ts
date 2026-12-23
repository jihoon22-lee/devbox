import { type Tab, targetsIn } from "./layout";
import { type Target, targetKey } from "./target";

/** `mark` is the accessible name of a dot, such as "터미널 벨". */
export interface Label {
  title: string;
  project?: string;
  folder?: string;
  mark?: string;
}

const PAGES = {
  "agents-grid": "에이전트 격자",
  system: "시스템 상태",
  tools: "도구",
  search: "통합 검색",
  settings: "설정",
};

/** The name of a kind, until the task that moves it here names each target. */
function labelOf(target: Target): Label {
  switch (target.kind) {
    case "page":
      return { title: PAGES[target.name] };
    case "document":
      return { title: target.root === "vault" ? "노트" : "파일" };
    default:
      return {
        title: {
          terminal: "터미널",
          agent: "에이전트 작업",
          run: "실행",
          container: "컨테이너",
          folder: "폴더",
          source: "Git 도구",
          empty: "첫 화면",
          unknown: "열 수 없는 탭",
        }[target.kind],
      };
  }
}

export function useLabels(targets: Target[]): Map<string, Label> {
  return new Map(targets.map((target) => [targetKey(target), labelOf(target)]));
}

/** Titles of a row of tabs: equal ones get their project, and then their folder. */
export function tabNames(labels: Label[]): string[] {
  let names = labels.map((label) => label.title);
  for (const field of ["project", "folder"] as const) {
    const count = new Map<string, number>();
    for (const name of names) count.set(name, (count.get(name) ?? 0) + 1);
    names = names.map((name, index) => {
      const more = labels[index]![field];
      return more && count.get(name)! > 1 ? `${name} · ${more}` : name;
    });
  }
  return names;
}

/** What the row of tabs calls each tab: its first pane, and how many more it has. */
export function tabTitles(tabs: Tab[], labels: Map<string, Label>): string[] {
  const targets = tabs.map((tab) => targetsIn(tab.root));
  const names = tabNames(targets.map((panes) => labels.get(targetKey(panes[0]!))!));
  return names.map((name, index) => (targets[index]!.length > 1 ? `${name} +${targets[index]!.length - 1}` : name));
}
