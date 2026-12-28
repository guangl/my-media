import { lazy, Suspense, useState } from "react";
import { ScrollText } from "lucide-react";

const Events = lazy(() => import("./Events").then(({ Events }) => ({ default: Events })));

export function EventLog() {
  // Keep the filters after the first expansion, but stop polling when collapsed.
  const [open, setOpen] = useState<boolean>();
  return (
    <details className="inventory" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>
        <ScrollText size={20} aria-hidden />
        运行日志
      </summary>
      {open !== undefined && (
        <Suspense fallback={<p role="status">正在加载日志…</p>}>
          <Events open={open} />
        </Suspense>
      )}
    </details>
  );
}
