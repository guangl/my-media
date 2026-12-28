import { FilterChips } from "../ui/FilterChips";
import { labels } from "./model";
import type { Kind } from "./model";

export function MediaTypes({
  kinds,
  value,
  busy,
  choose,
}: {
  kinds: Kind[];
  value: Kind;
  busy: boolean;
  choose: (kind: Kind) => void;
}) {
  return (
    <FilterChips
      label="订阅类型"
      value={value}
      options={kinds.map((kind) => ({ value: kind, label: labels[kind] }))}
      disabled={busy}
      onChange={choose}
    />
  );
}
