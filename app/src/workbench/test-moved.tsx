import { PAGES } from "../shell/pages";
import { KINDS } from "./kinds";
import { fakeKinds } from "./test-kinds";

/**
 * For one test the route of each section draws only a fake list, and the panes of runs and agent tasks are
 * fakes. The result takes it back.
 */
export function moveSections(...paths: string[]): () => void {
  const kinds = { ...KINDS };
  Object.assign(KINDS, { run: fakeKinds.run, agent: fakeKinds.agent });
  const old = paths.map((path) => [path, PAGES[path]] as const);
  for (const [path, page] of old) PAGES[path] = { ...page, component: () => <p>{`${path} 목록`}</p> };
  return () => {
    delete KINDS.run;
    delete KINDS.agent;
    Object.assign(KINDS, kinds);
    for (const [path, page] of old) PAGES[path] = page;
  };
}
