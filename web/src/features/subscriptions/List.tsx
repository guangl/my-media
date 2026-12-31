import { EmptyState } from "../ui/EmptyState";
import { memo, useCallback, useMemo, useState } from "react";
import { Button, Checkbox, Group, Select, UnstyledButton } from "@mantine/core";
import { ArrowLeft, CalendarDays, Check, RotateCcw } from "lucide-react";
import { SearchField } from "../ui/SearchField";
import type { Item, Snapshot } from "./model";
import { filterItems, displayTitle, subscriptionFraction, subscriptionProgress } from "./model";
import { Cover } from "./Cover";
import { subscriptionCover } from "./coverSource";
import { Weekly } from "./weekly/Weekly";
import { followedAnime } from "./weekly/schedule";

const dateFormat = new Intl.DateTimeFormat("zh-CN", { month: "numeric", day: "numeric" });

function options(all: string, values: string[]) {
  return [
    { value: "", label: all },
    ...Array.from(new Set(values)).map((label) => ({ label, value: label })),
  ];
}

// Selection changes only affect the button state. Keep the artwork, title and date stable.
export const RowContent = memo(function RowContent({
  item,
  selecting,
  summary = false,
}: {
  item: Item;
  selecting: boolean;
  summary?: boolean;
}) {
  const date = item.updated ? dateFormat.format(item.updated * 1000) : "";
  const preparation = summary ? undefined : item.preparation;
  const metadata = preparation?.metadata === "已获取" ? undefined : preparation?.metadata;
  const failed = item.status === "异常";
  const fraction = failed
    ? undefined
    : (item.downloadFraction ?? subscriptionFraction(item.progress));
  return (
    <>
      <Cover image={subscriptionCover(item)} kind={item.kind} />
      {selecting && (
        <span className="subCheck" aria-hidden>
          <Check size={15} />
        </span>
      )}
      <span className="subInfo">
        <span className="subMeta">
          {item.typeName}
          <span className="subState" data-state={item.status}>
            {item.downloadStatus ?? item.status}
          </span>
        </span>
        <strong>{item.kind === "movie" ? item.title : displayTitle(item.title)}</strong>
        {failed ? (
          <span className="subReason">{item.hint || "请在运行记录中查看失败原因。"}</span>
        ) : (
          <span className="subMeta">
            <span>
              {summary
                ? subscriptionProgress({ ...item, hint: undefined })
                : subscriptionProgress(item)}
            </span>
            {date && <span>{date} 更新</span>}
          </span>
        )}
        {fraction !== undefined && (
          <span className="subTrack" aria-hidden>
            <span style={{ width: fraction * 100 + "%" }} />
          </span>
        )}
        {(metadata || preparation?.subtitles) && (
          <span className="subMeta" style={{ display: "grid" }}>
            {metadata && <span>资料 · {metadata}</span>}
            {preparation?.subtitles && (
              <span>
                字幕
                {(item.kind === "anime" || item.kind === "series") && preparation.episode
                  ? " · 第 " + preparation.episode + " 集"
                  : ""}{" "}
                · {preparation.subtitles}
              </span>
            )}
          </span>
        )}
      </span>
    </>
  );
});

const SubscriptionRow = memo(function SubscriptionRow({
  item,
  selected,
  activate,
}: {
  item: Item;
  selected?: boolean;
  activate: (id: string) => void;
}) {
  return (
    <UnstyledButton
      type="button"
      className="subRow"
      data-kind={item.kind}
      data-state={item.status}
      aria-pressed={selected}
      onClick={() => activate(item.id)}
    >
      <RowContent item={item} selecting={selected !== undefined} />
    </UnstyledButton>
  );
});

export type SubscriptionView = "list" | "batch" | "weekly";

export function List({
  backfill,
  busy,
  hasPeople,
  items,
  view,
  shows,
  setView,
  open,
  toggle,
}: {
  backfill?: () => void;
  busy: boolean;
  hasPeople: boolean;
  items: Item[];
  view: SubscriptionView;
  shows: Snapshot["shows"];
  setView: (view: SubscriptionView) => void;
  open: (id: string) => void;
  toggle: (keys: string[], enabled: boolean) => void;
}) {
  const selecting = view === "batch";
  const weekly = view === "weekly";
  const followed = useMemo(() => followedAnime(items, shows), [items, shows]);
  const [type, setType] = useState("");
  const [status, setStatus] = useState("");
  const [text, setText] = useState("");
  const [selected, setSelected] = useState(() => new Set<string>());
  const rows = useMemo(() => filterItems(items, text, type, status), [items, text, type, status]);
  const missing = items.filter((item) => item.enabled && item.status === "待补齐").length;
  const keys = selected.size ? rows.filter((r) => selected.has(r.id)).map((r) => r.id) : [];
  const types = useMemo(
    () =>
      options(
        "全部类型",
        items.map((r) => r.typeName),
      ),
    [items],
  );
  const states = useMemo(
    () =>
      options(
        "全部状态",
        items.map((r) => r.status),
      ),
    [items],
  );
  const select = useCallback((id: string) => {
    setSelected((current) => {
      const next = new Set(current);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  }, []);
  const heading = (
    <Group justify="space-between" mih={44} gap="xs">
      <Group gap="sm">
        <h2>{weekly ? "我的追番周历" : "作品订阅"}</h2>
        <span className="subCount" role="status">
          {weekly
            ? followed.length + " 部"
            : (text || type || status ? rows.length + " / " : "") + items.length + " 项"}
        </span>
      </Group>
      <Group gap="xs">
        {!selecting && (followed.length > 0 || weekly) && (
          <Button
            variant="default"
            leftSection={
              weekly ? <ArrowLeft size={16} aria-hidden /> : <CalendarDays size={16} aria-hidden />
            }
            onClick={() => setView(weekly ? "list" : "weekly")}
          >
            {weekly ? "返回列表" : "我的追番周历"}
          </Button>
        )}
        {backfill && view === "list" && missing > 0 && !text && !type && !status && (
          <Button variant="light" disabled={busy} onClick={backfill}>
            补齐全部（{missing}）
          </Button>
        )}
        {!weekly && (text || type || status) && (
          <Button
            variant="subtle"
            leftSection={<RotateCcw size={15} aria-hidden />}
            onClick={() => {
              setText("");
              setType("");
              setStatus("");
            }}
          >
            清除筛选
          </Button>
        )}
      </Group>
    </Group>
  );
  if (weekly)
    return (
      <div role="region" aria-label="我的追番周历">
        {heading}
        <Weekly followed={followed} shows={shows} open={open} />
      </div>
    );
  return (
    <div role="region" aria-label="作品订阅">
      {heading}
      <div className="subFilters">
        <SearchField
          aria-label="搜索订阅"
          placeholder="搜索订阅作品"
          autoComplete="off"
          spellCheck={false}
          value={text}
          onChange={setText}
        />
        <Select
          aria-label="媒体类型"
          value={type}
          data={types}
          onChange={(v) => setType(v || "")}
        />
        <Select
          aria-label="订阅状态"
          value={status}
          data={states}
          onChange={(v) => setStatus(v || "")}
        />
      </div>
      {selecting && (
        <Group py="sm">
          <Checkbox
            label={"已选择 " + keys.length + " 项"}
            checked={!!keys.length && keys.length === rows.length}
            indeterminate={keys.length > 0 && keys.length < rows.length}
            onChange={(e) =>
              setSelected(new Set(e.currentTarget.checked ? rows.map((x) => x.id) : []))
            }
          />
          {[true, false].map((enabled) => (
            <Button
              key={String(enabled)}
              variant="light"
              disabled={!keys.length}
              onClick={() => {
                toggle(keys, enabled);
                setSelected(new Set());
              }}
            >
              {enabled ? "启用" : "暂停"}
            </Button>
          ))}
          <Button
            variant="subtle"
            onClick={() => {
              setSelected(new Set());
              setView("list");
            }}
          >
            取消
          </Button>
        </Group>
      )}
      <div className="subGrid">
        {rows.map((r) => (
          <SubscriptionRow
            key={r.id}
            item={r}
            selected={selecting ? selected.has(r.id) : undefined}
            activate={selecting ? select : open}
          />
        ))}
      </div>
      {!rows.length && (
        <EmptyState>
          {items.length ? "没有符合条件的订阅" : hasPeople ? "暂无作品订阅" : "暂无订阅"}
        </EmptyState>
      )}
    </div>
  );
}
