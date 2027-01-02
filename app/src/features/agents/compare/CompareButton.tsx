import { lazy, Suspense, useState } from "react";
import { Button } from "../../../ui";
import { composing } from "../../../workbench/input";

const CompareDialog = lazy(async () => ({ default: (await import("./CompareDialog")).CompareDialog }));

export function CompareButton({ ids, label = "결과 비교" }: { ids: string[]; label?: string }) {
  const [open, set] = useState(false);
  return (
    <>
      <Button
        size="sm"
        onClick={() => {
          if (!composing()) set(true);
        }}
      >
        {label}
      </Button>
      {open && (
        <Suspense fallback={<span role="status">비교 화면 여는 중…</span>}>
          <CompareDialog key={JSON.stringify(ids)} ids={ids} close={() => set(false)} />
        </Suspense>
      )}
    </>
  );
}
