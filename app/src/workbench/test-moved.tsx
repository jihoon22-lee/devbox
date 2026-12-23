import { PAGES } from "../shell/pages";
import { KINDS } from "./kinds";
import { MOVED } from "./moved";
import { fakeKinds } from "./test-kinds";

/**
 * Makes the sections count as moved for one test: their route draws only a list, and the panes of runs and
 * agent tasks are fakes. The result takes it back.
 */
export function moveSections(...paths: string[]): () => void {
  const kinds = { ...KINDS };
  Object.assign(KINDS, { run: fakeKinds.run, agent: fakeKinds.agent });
  const old = paths.map((path) => [path, PAGES[path]] as const);
  // A section that has moved for real stays so afterwards.
  const added = paths.filter((path) => !MOVED.has(path));
  for (const [path, page] of old) {
    (MOVED as Set<string>).add(path);
    PAGES[path] = { ...page, component: () => <p>{`${path} 목록`}</p> };
  }
  return () => {
    delete KINDS.run;
    delete KINDS.agent;
    Object.assign(KINDS, kinds);
    for (const [path, page] of old) {
      if (added.includes(path)) (MOVED as Set<string>).delete(path);
      PAGES[path] = page;
    }
  };
}
