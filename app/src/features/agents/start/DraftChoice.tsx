import { type ReactNode, useState } from "react";
import { Button, Dialog } from "../../../ui";
import { useAgentsUi } from "../ui";
import { startSnapshot } from "./startDraft";
import type { Opening } from "./useStartForm";

/** Decides what the form starts from: a written draft is not replaced without asking. */
export function DraftChoice({
  open,
  onOpenChange,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  children: (opening: Opening, replacing: boolean) => ReactNode;
}) {
  // Read once: from here on the form is the user's.
  const [asked] = useState(() => {
    const { draft, source } = useAgentsUi.getState();
    return { filled: draft, source: source ?? null, ...startSnapshot() };
  });
  const conflicts =
    !!asked.filled &&
    !!asked.stored &&
    (!!asked.filled.past ||
      !!asked.filled.handover ||
      !!asked.filled.context ||
      !!asked.stored.context ||
      !!asked.stored.prompt.trim());
  const [choice, setChoice] = useState<"keep" | "replace">();
  if (conflicts && !choice)
    return open ? (
      <DraftQuestion
        onClose={() => onOpenChange(false)}
        keep={() => setChoice("keep")}
        replace={() => setChoice("replace")}
      />
    ) : null;
  const stored = !asked.filled || choice === "keep" ? asked.stored : undefined;
  return children({ ...asked, stored }, choice === "replace");
}

export function DraftQuestion({ onClose, keep, replace }: { onClose(): void; keep(): void; replace(): void }) {
  return (
    <Dialog
      open
      onOpenChange={onClose}
      title="쓰던 초안을 바꿀까요?"
      footer={
        <>
          <Button onClick={keep}>초안 열기</Button>
          <Button variant="danger" onClick={replace}>
            바꾸기
          </Button>
        </>
      }
    />
  );
}
