import { useLayoutEffect, useState } from "react";
import type { MediaIdentity } from "../../api/localMedia";
import { progressSession } from "./progress";
import type { Checkpoint, SyncStatus } from "./progress";

export function useProgress(item: MediaIdentity, initial: Checkpoint) {
  const [status, setStatus] = useState<SyncStatus>(initial.offline ? "offline" : "online");
  const [session] = useState(() => progressSession(item, initial, setStatus));
  useLayoutEffect(() => {
    const visibility = () => {
      if (document.hidden) void session.flush();
      else void session.refresh();
    };
    window.addEventListener("pagehide", session.flush);
    window.addEventListener("focus", session.refresh);
    window.addEventListener("online", session.refresh);
    document.addEventListener("visibilitychange", visibility);
    return () => {
      window.removeEventListener("pagehide", session.flush);
      window.removeEventListener("focus", session.refresh);
      window.removeEventListener("online", session.refresh);
      document.removeEventListener("visibilitychange", visibility);
      void session.flush();
    };
  }, [session]);
  return { status, report: session.report };
}
