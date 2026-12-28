import { useState } from "react";
import type { ReactNode } from "react";

type Feedback = { text: string; kind: "info" | "success" | "error" | "warning" };

export type HarvestActions = {
  run: (fn: () => Promise<void>) => Promise<void>;
  busy: boolean;
  setNotice: (message: string, kind?: Feedback["kind"]) => void;
};
export type HistoryActions = {
  run: HarvestActions["run"];
  busy: boolean;
  change: (action: string, args: object) => Promise<void>;
  exportIds: (ids: string[]) => Promise<void>;
  exports: ReactNode;
  corrections: ReactNode;
};

export function useHarvestActions() {
  const [notice, report] = useState<Feedback>();
  function setNotice(text: string, kind: Feedback["kind"] = "info") {
    report(text ? { text, kind } : undefined);
  }
  const [busy, setBusy] = useState(false);
  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setNotice("");
    try {
      await fn();
    } catch (e) {
      setNotice(e instanceof Error ? e.message : "请求失败", "error");
    } finally {
      setBusy(false);
    }
  };
  return { busy, notice, setNotice, run };
}
