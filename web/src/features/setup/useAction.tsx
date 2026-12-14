import { useState } from "react";
import { ConnectError } from "@connectrpc/connect";

export function useAction() {
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  async function run(action: () => Promise<string>) {
    setBusy(true);
    setNote("");
    try {
      setNote(await action());
    } catch (e) {
      setNote(e instanceof ConnectError ? e.rawMessage : "请求失败，请检查服务连接");
    } finally {
      setBusy(false);
    }
  }
  return { run, busy, feedback: note && <p role="status">{note}</p> };
}
