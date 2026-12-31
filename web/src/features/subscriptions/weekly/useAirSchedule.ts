import { useEffect, useMemo, useState } from "react";
import { airSchedule } from "../model";

export function useAirSchedule() {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const id = setInterval(() => {
      const current = Date.now();
      setNow((last) => (Math.floor(last / 60000) === Math.floor(current / 60000) ? last : current));
    }, 15000);
    return () => clearInterval(id);
  }, []);
  return useMemo(() => airSchedule(now), [now]);
}
