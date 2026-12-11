import { useEffect, useState } from "react";

import { usePreferences } from "../../settings/preferences";

/** UI 배율을 적용한 창 너비가 `width` 미만인지(요청·응답을 위아래로 놓는 기준, 07b 1100px). */
export function useNarrow(width: number): boolean {
  const scale = usePreferences((state) => state.uiScale);
  const [viewport, setViewport] = useState(() => window.innerWidth);
  useEffect(() => {
    const update = () => setViewport(window.innerWidth);
    update();
    window.addEventListener("resize", update);
    return () => window.removeEventListener("resize", update);
  }, []);
  return viewport / scale < width;
}
