import { createContext, useContext } from "react";

export interface PaneInfo {
  id?: number;
  key?: string;
  active: boolean;
  focusRequest?: number;
  /** Whether a screen that became ready may still move the focus inside its pane. */
  holdsFocus(): boolean;
}

/** Outside a pane (popouts, screens not moved yet) the screen is on its own. */
export const PaneContext = createContext<PaneInfo>({ active: true, holdsFocus: () => true });
export const usePane = () => useContext(PaneContext);
