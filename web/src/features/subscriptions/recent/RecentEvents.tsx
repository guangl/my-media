import { eventTime } from "../history/records";
import type { Item, Snapshot } from "../model";

export function RecentEvents({
  item,
  events,
}: {
  item: Pick<Item, "title" | "kind">;
  events: Snapshot["events"];
}) {
  if (item.kind === "av" || !item.title.trim()) return null;
  // Subscription events have a display string but no subscription ID or season.
  const prefix = item.title + " · ";
  const matches = events.filter(({ text }) => text.startsWith(prefix));
  if (!matches.length) return null;
  return (
    <details className="subInfoDisclosure">
      <summary>
        同名运行记录<span>最近 {Math.min(matches.length, 5)} 条</span>
      </summary>
      <p>按完整标题匹配，可能包含同名作品或其他季。</p>
      {matches.slice(0, 5).map(({ at, text }, index) => (
        <p key={index}>
          <small>{eventTime(at)}</small>
          <br />
          {text.slice(prefix.length)}
        </p>
      ))}
    </details>
  );
}
