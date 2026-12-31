import { EmptyState } from "../ui/EmptyState";
import { memo, useCallback, useMemo, useState } from "react";
import { Button, Checkbox, Group, Select, UnstyledButton } from "@mantine/core";
import { Check, RotateCcw } from "lucide-react";
import { SearchField } from "../ui/SearchField";
import type { Item } from "./model";
import { subscriptionFraction, subscriptionProgress } from "./model";
import { Cover } from "./Cover";
import { subscriptionCover } from "./coverSource";
import { updatedAt, watchlist, watchlistOrders, workTitle } from "./watchlist/model";
import type { WatchlistOrder } from "./watchlist/model";
import "./watchlist/filters.css";

const dateFormat = new Intl.DateTimeFormat("zh-CN", { month: "numeric", day: "numeric" });

const attentionHint = "仅显示已启用且状态为「异常」或「待补齐」的作品";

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
        <span className="subMeta">
          {failed ? (
            <span className="subReason">{item.hint || "请在运行记录中查看失败原因。"}</span>
          ) : (
            <span>
              {summary
                ? subscriptionProgress({ ...item, hint: undefined })
                : subscriptionProgress(item)}
            </span>
          )}
          {date && <span>{date} 更新</span>}
        </span>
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

export function List({
  attention,
  setAttention,
  backfill,
  busy,
  hasPeople,
  items,
  selecting,
  closeSelection,
  open,
  toggle,
}: {
  attention: boolean;
  setAttention: (value: boolean) => void;
  backfill?: () => void;
  busy: boolean;
  hasPeople: boolean;
  items: Item[];
  selecting: boolean;
  summary?: boolean;
  closeSelection: () => void;
  open: (id: string) => void;
  toggle: (keys: string[], enabled: boolean) => void;
}) {
  const [type, setType] = useState("");
  const [status, setStatus] = useState("");
  const [text, setText] = useState("");
  const [order, setOrder] = useState<WatchlistOrder>("默认排序");
  const [selected, setSelected] = useState(() => new Set<string>());
  const { rows, attentionCount } = useMemo(
    () => watchlist(items, { text, type, status, attention, order }),
    [items, text, type, status, attention, order],
  );
  const filtered = !!(text || type || status || attention);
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
  return (
    <div role="region" aria-label="作品订阅">
      <Group justify="space-between" mih={44} gap="xs">
        <Group gap="sm">
          <h2>作品订阅</h2>
          <span className="subCount" role="status">
            {filtered ? rows.length + " / " : ""}
            {items.length} 项
          </span>
        </Group>
        {attention && <span className="subCount watchlistHint">{attentionHint}</span>}
        {backfill && !selecting && missing > 0 && !filtered && (
          <Button variant="light" disabled={busy} onClick={backfill}>
            补齐全部（{missing}）
          </Button>
        )}
        {filtered && (
          <Button
            variant="subtle"
            leftSection={<RotateCcw size={15} aria-hidden />}
            onClick={() => {
              setText("");
              setType("");
              setStatus("");
              setAttention(false);
            }}
          >
            清除筛选
          </Button>
        )}
      </Group>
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
              closeSelection();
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
          {attention && !text && !type && !status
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
