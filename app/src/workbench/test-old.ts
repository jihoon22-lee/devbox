import type { Tabs } from "../features/source/editor/tabs";

/**
 * What 1.0.5 wrote to `devbox.terminalLayout`, taken from its own store before that store was removed.
 * 1.0.5 had no "all" layout; the second one is for an app that had it already.
 */
export const OLD_LAYOUT =
  '{"state":{"byProject":{"none":{"tabs":[{"id":"00000000-0000-4000-8000-000000000001","root":{"kind":"leaf","session":"shared"}},{"id":"00000000-0000-4000-8000-000000000002","root":{"kind":"leaf","session":"loose"}}],"active":"00000000-0000-4000-8000-000000000002"},"project:p1":{"active":"00000000-0000-4000-8000-000000000003","tabs":[{"id":"00000000-0000-4000-8000-000000000003","root":{"kind":"split","dir":"row","ratio":0.5,"a":{"kind":"leaf","session":"shared"},"b":{"kind":"leaf","session":"api"}}}]},"project:p2":{"tabs":[{"id":"00000000-0000-4000-8000-000000000004","root":{"kind":"leaf","session":"web"}},{"id":"00000000-0000-4000-8000-000000000005","root":{"kind":"leaf","session":"shared"}}],"active":"00000000-0000-4000-8000-000000000005"}}},"version":0}';
export const OLD_LAYOUT_WITH_ALL =
  '{"state":{"byProject":{"none":{"tabs":[{"id":"00000000-0000-4000-8000-000000000001","root":{"kind":"leaf","session":"shared"}},{"id":"00000000-0000-4000-8000-000000000002","root":{"kind":"leaf","session":"loose"}}],"active":"00000000-0000-4000-8000-000000000002"},"project:p1":{"active":"00000000-0000-4000-8000-000000000003","tabs":[{"id":"00000000-0000-4000-8000-000000000003","root":{"kind":"split","dir":"row","ratio":0.5,"a":{"kind":"leaf","session":"shared"},"b":{"kind":"leaf","session":"api"}}}]},"project:p2":{"tabs":[{"id":"00000000-0000-4000-8000-000000000004","root":{"kind":"leaf","session":"web"}},{"id":"00000000-0000-4000-8000-000000000005","root":{"kind":"leaf","session":"shared"}}],"active":"00000000-0000-4000-8000-000000000005"},"all":{"tabs":[{"id":"00000000-0000-4000-8000-000000000006","root":{"kind":"leaf","session":"everything"}},{"id":"00000000-0000-4000-8000-000000000007","root":{"kind":"leaf","session":"shared"}},{"id":"00000000-0000-4000-8000-000000000008","root":{"kind":"leaf","session":"loose"}}],"active":"00000000-0000-4000-8000-000000000006"}}},"version":0}';
/** What 1.0.5 wrote to `devbox.workspace.v1.files.p1` with three kept files of p1, the last one active. */
export const OLD_FILES = {
  group: 0,
  tabs: [
    { path: "a.ts", group: 0, pinned: true, active: false },
    { path: "b.ts", group: 0, pinned: true, active: false },
    { path: "c.ts", group: 0, pinned: true, active: true },
  ],
} as const;
/** Its two editor groups: three files on the left, two on the right; the left one has the focus. */
export const OLD_TABS = (): Tabs =>
  JSON.parse(
    String.raw`{"tabs":[{"id":"[\"project:p\",\"l1\"]","key":{"root":"project:p","path":"l1"},"pinned":true,"group":0},{"id":"[\"project:p\",\"l2\"]","key":{"root":"project:p","path":"l2"},"pinned":true,"group":0},{"id":"[\"project:p\",\"r1\"]","key":{"root":"project:p","path":"r1"},"pinned":true,"group":1},{"id":"[\"project:p\",\"r2\"]","key":{"root":"project:p","path":"r2"},"pinned":true,"group":1},{"id":"[\"project:p\",\"l3\"]","key":{"root":"project:p","path":"l3"},"pinned":false,"group":0}],"active":["[\"project:p\",\"l3\"]","[\"project:p\",\"r2\"]"],"group":0}`,
  );
/** The same, after the right group was given the focus. */
export const OLD_TABS_RIGHT = (): Tabs =>
  JSON.parse(
    String.raw`{"tabs":[{"id":"[\"project:p\",\"l1\"]","key":{"root":"project:p","path":"l1"},"pinned":true,"group":0},{"id":"[\"project:p\",\"l2\"]","key":{"root":"project:p","path":"l2"},"pinned":true,"group":0},{"id":"[\"project:p\",\"r1\"]","key":{"root":"project:p","path":"r1"},"pinned":true,"group":1},{"id":"[\"project:p\",\"r2\"]","key":{"root":"project:p","path":"r2"},"pinned":true,"group":1},{"id":"[\"project:p\",\"l3\"]","key":{"root":"project:p","path":"l3"},"pinned":false,"group":0}],"active":["[\"project:p\",\"l3\"]","[\"project:p\",\"r2\"]"],"group":1}`,
  );
/** One group with two files. */
export const OLD_TABS_ONE = (): Tabs =>
  JSON.parse(
    String.raw`{"tabs":[{"id":"[\"project:p\",\"a\"]","key":{"root":"project:p","path":"a"},"pinned":true,"group":0},{"id":"[\"project:p\",\"b\"]","key":{"root":"project:p","path":"b"},"pinned":true,"group":0}],"active":["[\"project:p\",\"b\"]",null],"group":0}`,
  );
