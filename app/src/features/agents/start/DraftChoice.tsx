import { type ReactNode, useState } from "react";
import { Button, Dialog } from "../../../ui";
import { useAgentsUi } from "../ui";
import { useStartDraft } from "./startDraft";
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
    return { filled: draft, source: source ?? null, stored: useStartDraft.getState().draft };
  });
  const conflicts = !!asked.filled && !!asked.stored && (!!asked.filled.past || !!asked.stored.prompt.trim());
  const [choice, setChoice] = useState<"keep" | "replace">();
  if (conflicts && !choice)
    return (
      <Dialog
        open={open}
        onOpenChange={onOpenChange}
        title="쓰던 초안을 바꿀까요?"
        footer={
          <>
            <Button onClick={() => setChoice("keep")}>초안 열기</Button>
            <Button variant="danger" onClick={() => setChoice("replace")}>
              바꾸기
            </Button>
          </>
        }
      />
    );
  // A filled opener wins over a draft with no instruction, and over a written one only by [바꾸기].
  const stored = !asked.filled || choice === "keep" ? asked.stored : undefined;
  return children({ ...asked, stored }, choice === "replace");
}
