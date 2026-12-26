import type { ComponentProps } from "react";
import { PassingButton } from "../chat/toComposer";
import { ignoreHeld } from "../chat/useHeadSaid";

/** A stop or a receipt can remove its own button before the next key is released. */
export function ChildButton(props: ComponentProps<typeof PassingButton>) {
  return <PassingButton {...props} onKeyDown={ignoreHeld} />;
}
