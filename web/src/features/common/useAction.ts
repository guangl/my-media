import { ConnectError } from "@connectrpc/connect";
import { useState } from "react";

type ActionResult = string | { error: string };
const failed = "请求失败，请检查服务连接";

export function useAction() {
  const [busy, setBusy] = useState(false);
  const [feedback, report] = useState<{ ok: boolean; text: string }>();
  async function run(action: () => Promise<ActionResult>) {
    setBusy(true);
    report(undefined);
    try {
      const result = await action();
      report(
        typeof result === "string"
          ? { ok: true, text: result }
          : { ok: false, text: result.error || failed },
      );
    } catch (e) {
      report({ ok: false, text: (e instanceof ConnectError && e.rawMessage) || failed });
    } finally {
      setBusy(false);
    }
  }
  return { run, busy, feedback };
}
