import { EmptyState } from "../ui/EmptyState";
import { memo, useCallback, useMemo, useState } from "react";
import { ActionIcon, Button, Checkbox, Group, Select, UnstyledButton } from "@mantine/core";
import { ArrowLeft, CalendarDays, Check, Pin, RotateCcw } from "lucide-react";
import { Notice } from "../ui/Notice";
import { usePins } from "./pins/usePins";
import { updatedAt, watchlist, watchlistOrders, workTitle } from "./watchlist/model";
import type { WatchlistOrder } from "./watchlist/model";
import { SearchField } from "../ui/SearchField";
import type { Item, Snapshot } from "./model";
import { subscriptionFraction, subscriptionNotices, subscriptionProgress } from "./model";
import { Cover } from "./Cover";
import { subscriptionCover } from "./coverSource";
import { Weekly } from "./weekly/Weekly";
import { followedAnime } from "./weekly/schedule";

import "./watchlist/filters.css";

const attentionHint = "仅显示已启用且状态为「异常」或「待补齐」的作品";
const dateFormat = new Intl.DateTimeFormat("zh-CN", { month: "numeric", day: "numeric" });

function options(all: string, values: string[], selected: string) {
  // Keep a filter visible when the last matching row changes during a refresh.
  const labels = new Set(values);
  if (selected) labels.add(selected);
  return [{ value: "", label: all }, ...Array.from(labels, (label) => ({ label, value: label }))];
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
  const updated = updatedAt(item);
  const date = updated ? dateFormat.format(updated) : "";
  const preparation = summary ? undefined : item.preparation;
  const metadata = preparation?.metadata === "已获取" ? undefined : preparation?.metadata;
  const failed = item.status === "异常";
  const progress =
    failed && item.progress === "—"
      ? undefined
      : subscriptionProgress(summary ? { ...item, hint: undefined } : item);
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
        <strong>{workTitle(item)}</strong>
        {(progress || date) && (
          <span className="subMeta">
            {progress && <span>{progress}</span>}
            {date && <span>{date} 更新</span>}
          </span>
        )}
        {subscriptionNotices(item).map((message, index) => (
          <span className="subReason" key={index}>
            {message}
          </span>
        ))}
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
  pinned,
  togglePin,
  activate,
}: {
  item: Item;
  selected?: boolean;
  pinned: boolean;
  togglePin: (id: string) => void;
  activate: (id: string) => void;
}) {
  return (
    <div className="subCard">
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
      {selected === undefined && (
        <ActionIcon
          className="subPin"
          variant="transparent"
          type="button"
          size={44}
          aria-label={(pinned ? "取消置顶 " : "置顶 ") + workTitle(item)}
          title={pinned ? "取消置顶" : "在此浏览器置顶"}
          data-pinned={pinned}
          onClick={() => togglePin(item.id)}
        >
          <Pin size={17} fill={pinned ? "currentColor" : "none"} aria-hidden />
        </ActionIcon>
      )}
    </div>
  );
});

export type SubscriptionView = "list" | "batch" | "weekly";

export function List({
  attention,
  setAttention,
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
  attention: boolean;
  setAttention: (value: boolean) => void;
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
  const [order, setOrder] = useState<WatchlistOrder>("默认排序");
  const [selected, setSelected] = useState(() => new Set<string>());
  const { pinned, togglePin, saveFailed } = usePins(items);
  const [onlyPinned, setOnlyPinned] = useState(false);
  const { rows, attentionCount } = useMemo(
    () => watchlist(items, { text, type, status, attention, order, pinned, onlyPinned }),
    [items, text, type, status, attention, order, pinned, onlyPinned],
  );
  const filtered = !!(text || type || status || attention || onlyPinned);
  const missing = items.filter((item) => item.enabled && item.status === "待补齐").length;
  const keys = selected.size ? rows.filter((r) => selected.has(r.id)).map((r) => r.id) : [];
  const types = useMemo(
    () =>
      options(
        "全部类型",
        items.map((r) => r.typeName),
        type,
      ),
    [items, type],
  );
  const states = useMemo(
    () =>
      options(
        "全部状态",
        items.map((r) => r.status),
        status,
      ),
    [items, status],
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
            : (filtered ? rows.length + " / " : "") + items.length + " 项"}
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
        {backfill && view === "list" && missing > 0 && !filtered && (
          <Button variant="light" disabled={busy} onClick={backfill}>
            补齐全部（{missing}）
          </Button>
        )}
        {!weekly && filtered && (
          <Button
            variant="subtle"
            leftSection={<RotateCcw size={15} aria-hidden />}
            onClick={() => {
              setText("");
              setType("");
              setStatus("");
              setAttention(false);
              setOnlyPinned(false);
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
      {attention && <span className="subCount watchlistHint">{attentionHint}</span>}
      <div className="subFilters watchlistFilters">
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
        <Select<WatchlistOrder>
          className="subscriptionOrder"
          aria-label="订阅排序"
          allowDeselect={false}
          data={watchlistOrders}
          value={order}
          onChange={(next) => next && setOrder(next)}
        />
        <Button
          variant={attention ? "filled" : "default"}
          aria-pressed={attention}
          aria-description={attentionHint}
          title={attentionHint}
          disabled={!attention && !attentionCount}
          onClick={() => setAttention(!attention)}
        >
          需要关注 {attentionCount}
        </Button>
        <Button
          variant={onlyPinned ? "light" : "default"}
          leftSection={<Pin size={16} aria-hidden />}
          aria-pressed={onlyPinned}
          onClick={() => setOnlyPinned(!onlyPinned)}
        >
          只看置顶
        </Button>
      </div>
      {saveFailed && (
        <Notice kind="warning">浏览器未能保存置顶更改，离开本页后更改可能丢失。</Notice>
      )}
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
            pinned={pinned.has(r.id)}
            togglePin={togglePin}
            selected={selecting ? selected.has(r.id) : undefined}
            activate={selecting ? select : open}
          />
        ))}
      </div>
      {!rows.length && (
        <EmptyState>
          {onlyPinned && items.length && !items.some((r) => pinned.has(r.id))
            ? "还没有置顶作品。返回全部订阅后，可点击卡片上的图钉置顶。"
            : attention && !onlyPinned && !text && !type && !status
              ? "暂无需要关注的订阅"
              : items.length
                ? "没有符合条件的订阅"
                : hasPeople
                  ? "暂无作品订阅"
                  : "暂无订阅"}
        </EmptyState>
      )}
    </div>
  );
}
