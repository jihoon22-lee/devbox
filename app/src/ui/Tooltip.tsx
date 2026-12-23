import * as T from "@radix-ui/react-tooltip";
import { type ReactNode, useState } from "react";
import s from "./Tooltip.module.css";

/** Without content the child stays the same element, and nothing is shown or said to describe it. */
export function Tooltip({ content, children }: { content?: ReactNode; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <T.Root delayDuration={400} open={open && content !== undefined} onOpenChange={setOpen}>
      <T.Trigger asChild>{children}</T.Trigger>
      <T.Portal>
        <T.Content side="right" sideOffset={6} className={s.content}>
          {content}
        </T.Content>
      </T.Portal>
    </T.Root>
  );
}
export const TooltipProvider = T.Provider;
