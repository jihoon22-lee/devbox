import * as T from "@radix-ui/react-tooltip";
import type { ReactNode } from "react";
import s from "./Tooltip.module.css";

export function Tooltip({ content, children }: { content: ReactNode; children: ReactNode }) {
  return (
    <T.Root delayDuration={400}>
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
