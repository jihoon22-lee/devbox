import type { DocKey } from "../../../rpc/gen/rpc";
import type { FilePosition } from "./position";

/** The two editor groups 1.0.5 saved. Only read now, to import them. */
export type Group = 0 | 1;
export interface CodeTab {
  id: string;
  key: DocKey;
  pinned: boolean;
  view?: FilePosition;
  group: Group;
}
export interface Tabs {
  tabs: CodeTab[];
  active: [string | undefined, string | undefined];
  group: Group;
}
export const emptyTabs = (): Tabs => ({ tabs: [], active: [undefined, undefined], group: 0 });
