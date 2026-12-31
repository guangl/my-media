import { useCallback, useEffect, useState } from "react";
import type { Item } from "../model";
import { pinsKey, readPins, togglePinnedId, writePins } from "./model";

export function usePins(items: Item[]) {
  const [pinned, setPinned] = useState(readPins);
  const [saveFailed, setSaveFailed] = useState(false);
  useEffect(() => {
    function sync(event: StorageEvent) {
      if (event.key === null || event.key === pinsKey) {
        setPinned(readPins());
        setSaveFailed(false);
      }
    }
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, []);
  const togglePin = useCallback(
    (id: string) => {
      const next = togglePinnedId(items, pinned, id);
      setPinned(next);
      setSaveFailed(!writePins(next));
    },
    [items, pinned],
  );
  return { pinned, togglePin, saveFailed };
}
