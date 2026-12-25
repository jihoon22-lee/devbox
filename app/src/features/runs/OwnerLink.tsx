import { Button } from "../../ui";
import { useContextMenu } from "../../workbench/ContextMenu";
import { openItems } from "../../workbench/menus";
import { openTarget } from "../../workbench/open";
import { targetKey } from "../../workbench/target";
import type { PortOwner } from "./portOwner";

/**
 * One menu for the owner names of one table. Its ID is the target's key, not the row: the rows change
 * every 3 seconds, and an open menu stays about what it was opened on.
 */
export function useOwnerMenu() {
  return useContextMenu((key) => {
    const at = key.indexOf(":");
    return openItems({ kind: key.slice(0, at) as PortOwner["kind"], id: key.slice(at + 1) });
  });
}

/** Keep the keyboard on the table without offering a replacement target under a held key. */
export const focusTableOnRemoval = (element: HTMLElement | null) => () => {
  if (element?.contains(document.activeElement)) element.closest("table")?.focus();
};

/** The name of a row's run or container. It opens the ID the row shows, without reading anything first. */
export function OwnerLink({
  owner: { kind, id, label },
  subject,
  menu,
}: {
  owner: PortOwner;
  /** What the row is, such as `포트 3000`. */
  subject: string;
  menu: ReturnType<typeof useOwnerMenu>;
}) {
  const target = { kind, id };
  const key = targetKey(target);
  return (
    <Button
      key={key}
      ref={focusTableOnRemoval}
      size="sm"
      variant="ghost"
      aria-label={`${subject} · ${label} ${kind === "run" ? "실행" : "컨테이너"} 열기`}
      onClick={() => void openTarget(target)}
      onContextMenu={(event) => menu.onContextMenu(key, event)}
      onKeyDown={(event) => menu.onKeyDown(key, event)}
    >
      {label}
    </Button>
  );
}
