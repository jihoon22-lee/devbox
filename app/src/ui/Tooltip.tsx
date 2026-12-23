import * as T from "@radix-ui/react-tooltip";
import { type ReactNode, type SyntheticEvent, useState } from "react";
import s from "./Tooltip.module.css";

/** Without content the child stays the same element, and nothing is shown or said to describe it. */
export function Tooltip({ content, children }: { content?: ReactNode; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const empty = content === undefined;
  // Content can also go while the tooltip is open: it must not come back open with the content.
  if (empty && open) setOpen(false);
  // Radix skips its own handling of a prevented event: an empty tooltip does not count as one that opened,
  // which would take the delay from the next. The child's handlers run first.
  const skip = empty ? (event: SyntheticEvent) => event.preventDefault() : undefined;
  // Radix hears no closing of what is not shown, so an opening without content is not kept.
  return (
    <T.Root delayDuration={400} open={open && !empty} onOpenChange={(next) => setOpen(next && !empty)}>
      <T.Trigger asChild onPointerMove={skip} onFocus={skip}>
        {children}
      </T.Trigger>
      <T.Portal>
        <T.Content side="right" sideOffset={6} className={s.content}>
          {content}
        </T.Content>
      </T.Portal>
    </T.Root>
  );
}
export const TooltipProvider = T.Provider;
