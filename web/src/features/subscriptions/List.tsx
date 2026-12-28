import { EmptyState } from "../ui/EmptyState";
import { memo, useCallback, useMemo, useState } from "react";
import { Paper, Button, Checkbox, Group, Select, UnstyledButton } from "@mantine/core";
import { Check, ChevronRight } from "lucide-react";
import { SearchField } from "../ui/SearchField";
import type { Item } from "./model";
import { filterItems, displayTitle } from "./model";
import { Cover } from "./Cover";

const dateFormat = new Intl.DateTimeFormat("zh-CN", { month: "numeric", day: "numeric" });

function options(all: string, values: string[]) {
  return [
    { value: "", label: all },
    ...Array.from(new Set(values)).map((label) => ({ label, value: label })),
  ];
}

// Selection changes only affect the button state. Keep the artwork, title and date stable.
const RowContent = memo(function RowContent({
  item,
  selecting,
}: {
  item: Item;
  selecting: boolean;
}) {
  const date = item.updated ? dateFormat.format(item.updated * 1000) : "";
  return (
    <>
      <span className="subWork">
        {selecting && (
          <span className="subCheck" aria-hidden>
            <Check size={14} />
          </span>
        )}
        <Cover image={item.image} kind={item.kind} />
        <span>
          <strong>{item.kind === "movie" ? item.title : displayTitle(item.title)}</strong>
          <small>
            {item.typeName} · {item.progress}
            {date && " · " + date}
          </small>
        </span>
      </span>
      <span>{item.typeName}</span>
      <span>{item.progress}</span>
      <span>{date || "—"}</span>
      <span className="subState" data-state={item.status}>
        {item.status}
      </span>
      <ChevronRight size={16} aria-hidden />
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
      aria-pressed={selected}
      onClick={() => activate(item.id)}
    >
      <RowContent item={item} selecting={selected !== undefined} />
    </UnstyledButton>
  );
});

export function List({
  hasPeople,
  items,
  selecting,
  closeSelection,
  open,
  toggle,
}: {
  hasPeople: boolean;
  items: Item[];
  selecting: boolean;
  closeSelection: () => void;
  open: (id: string) => void;
  toggle: (keys: string[], enabled: boolean) => void;
}) {
  const [type, setType] = useState("");
  const [status, setStatus] = useState("");
  const [text, setText] = useState("");
  const [selected, setSelected] = useState(() => new Set<string>());
  const rows = useMemo(() => filterItems(items, text, type, status), [items, text, type, status]);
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
  return (
    <Paper component="section" withBorder className="subList">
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
              size="compact-sm"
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
            size="compact-sm"
            onClick={() => {
              setSelected(new Set());
              closeSelection();
            }}
          >
            取消
          </Button>
        </Group>
      )}
      <div className="subRow subHeading">
        <span>作品</span>
        <span>类型</span>
        <span>进度</span>
        <span>最近更新</span>
        <span>状态</span>
      </div>
      {rows.map((r) => (
        <SubscriptionRow
          key={r.id}
          item={r}
          selected={selecting ? selected.has(r.id) : undefined}
          activate={selecting ? select : open}
        />
      ))}
      {!rows.length && (
        <EmptyState>
          {items.length ? "没有符合条件的订阅" : hasPeople ? "暂无作品订阅" : "暂无订阅"}
        </EmptyState>
      )}
    </Paper>
  );
}
