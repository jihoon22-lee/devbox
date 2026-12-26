import type { UnavailableOwner } from "../../rpc/gen/rpc";
import { Banner, Button } from "../../ui";
import { type OwnerProject, ownerKey, unreadText } from "./overview";
import { projectOf } from "./owner";

/** The projects whose definitions could not be read, and why. */
export function UnreadOwners({
  unread,
  projects,
  onRetry,
}: {
  unread: UnavailableOwner[];
  projects: readonly OwnerProject[];
  onRetry: () => void;
}) {
  if (!unread.length) return null;
  return (
    <Banner
      tone="warn"
      actions={
        <Button size="sm" onClick={onRetry}>
          다시 시도
        </Button>
      }
    >
      <strong>읽지 못한 프로젝트 {unread.length}곳</strong>
      {unread.map((item) => (
        <div key={ownerKey(item.owner)}>
          {unreadText(item, projects.find((project) => project.id === projectOf(item.owner))?.name)}
        </div>
      ))}
    </Banner>
  );
}
