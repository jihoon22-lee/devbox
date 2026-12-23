import { showEverything } from "../terminal/scope";
import s from "./Projects.module.css";
import { type Scope, useCurrentProject } from "./store";

/** The switcher's first two rows, in order. */
export const scopeChoices = (scope: Scope) => [
  {
    name: "전체",
    description: "모든 프로젝트와 미연결",
    current: scope.kind === "all",
    choose: showEverything,
  },
  {
    name: "미연결",
    description: "프로젝트에 연결하지 않은 것",
    current: scope.kind === "unlinked",
    choose: () => useCurrentProject.getState().showUnlinked(),
  },
];

/** One of the two switcher rows that are not a project. It stays whatever the project list says. */
export function ScopeRow({
  name,
  description,
  current,
  rowId,
  selected,
  pending,
  pick,
  activate,
}: {
  name: string;
  description: string;
  current: boolean;
  rowId: string;
  selected: boolean;
  pending: boolean;
  pick: () => void;
  activate: () => void;
}) {
  return (
    <div
      id={rowId}
      className={s.row}
      role="row"
      aria-selected={selected}
      // Movement only: a dialog opening under a resting pointer must not take over what Enter does.
      onMouseMove={selected ? undefined : activate}
    >
      <div role="gridcell" id={`${rowId}-0`} data-active={selected} className={s.nameCell}>
        <button type="button" tabIndex={-1} className={s.pick} disabled={pending} onClick={pick}>
          <span>{name}</span>
          {current && <span className={s.current}>현재</span>}
          <span className={s.path}>{description}</span>
        </button>
      </div>
    </div>
  );
}
