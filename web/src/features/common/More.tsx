import { Button } from "@mantine/core";
import { useEffect, useRef } from "react";

export function More({ load, busy, failed }: { load: () => void; busy: boolean; failed: boolean }) {
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = end.current;
    if (!node || busy || failed) return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry?.isIntersecting) load();
      },
      { rootMargin: "220px" },
    );
    observer.observe(node);
    return () => observer.disconnect();
  }, [busy, failed, load]);
  return (
    <div ref={end} className="loadMore">
      {failed ? (
        <Button type="button" variant="subtle" onClick={load}>
          加载失败，点击重试
        </Button>
      ) : busy ? (
        <span role="status">加载中…</span>
      ) : null}
    </div>
  );
}
