import { useEffect, useRef } from "react";

/** False once the screen left. A kept value outlives it, so a late answer must ask before it writes. */
export function useAlive(): { readonly current: boolean } {
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  return alive;
}
