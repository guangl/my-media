import { useState } from "react";
import { Paper, UnstyledButton, Button, Checkbox, Group, Select, TextInput } from "@mantine/core";
import { ChevronRight, Image as Artwork, Search } from "lucide-react";
import type { Item } from "./model";
import { filterItems, displayTitle } from "./model";
import "./list.css";

export function Cover({ image }: { image?: string }) {
  const [failed, setFailed] = useState(false);
  return (
    <span className="subCover">
      {!failed &&
      (image?.startsWith("https://lain.bgm.tv/") || image?.startsWith("https://r2.anibt.net/")) ? (
        <img
          alt=""
          referrerPolicy="no-referrer"
          loading="lazy"
          src={image}
          onError={() => setFailed(true)}
        />
      ) : (
        <Artwork size={17} />
      )}
    </span>
  );
}
export function List({
  items,
  selecting,
  closeSelection,
  open,
  toggle,
}: {
  items: Item[];
  selecting: boolean;
  closeSelection: () => void;
  open: (id: string) => void;
  toggle: (keys: string[], enabled: boolean) => void;
}) {
  const [type, setType] = useState("");
  const [status, setStatus] = useState("");
  const [text, setText] = useState("");
  const [selected, setSelected] = useState<string[]>([]);
  const rows = filterItems(items, text, type, status);
  const keys = rows.filter((r) => selected.includes(r.id)).map((r) => r.id);
  const options = (all: string, values: string[]) => [
    { value: "", label: all },
    ...Array.from(new Set(values)).map((label) => ({ label, value: label })),
  ];
  return (
    <Paper component="section" withBorder className="subList">
      <div className="subFilters">
        <TextInput
          aria-label="搜索订阅"
          placeholder="搜索订阅作品"
          leftSection={<Search size={17} />}
          value={text}
          onChange={(e) => setText(e.currentTarget.value)}
        />
        <Select
          aria-label="媒体类型"
          value={type}
          data={options(
            "全部类型",
            items.map((r) => r.typeName),
          )}
          onChange={(v) => setType(v || "")}
        />
        <Select
          aria-label="订阅状态"
          value={status}
          data={options(
            "全部状态",
            items.map((r) => r.status),
          )}
          onChange={(v) => setStatus(v || "")}
        />
      </div>
      {selecting && (
        <Group py="sm">
          <Checkbox
            label={"已选择 " + keys.length + " 项"}
            checked={!!keys.length && keys.length === rows.length}
            onChange={(e) => setSelected(e.currentTarget.checked ? rows.map((x) => x.id) : [])}
          />
          {[true, false].map((enabled) => (
            <Button
              key={String(enabled)}
              size="compact-sm"
              variant="light"
              disabled={!keys.length}
              onClick={() => {
                toggle(keys, enabled);
                setSelected([]);
              }}
            >
              {enabled ? "启用" : "暂停"}
            </Button>
          ))}
          <Button
            variant="subtle"
            size="compact-sm"
            onClick={() => {
              setSelected([]);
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
        <UnstyledButton
          type="button"
          className="subRow"
          key={r.id}
          aria-pressed={selecting ? selected.includes(r.id) : undefined}
          onClick={() =>
            selecting
              ? setSelected(
                  selected.includes(r.id)
                    ? selected.filter((k) => k !== r.id)
                    : [...selected, r.id],
                )
              : open(r.id)
          }
        >
          <span className="subWork">
            {selecting && <Checkbox.Indicator checked={selected.includes(r.id)} />}
            <Cover image={r.image} />
            <span>
              <strong>{displayTitle(r.title)}</strong>
              <small>
                {r.typeName} · {r.progress}
                {r.updated
                  ? " · " +
                    new Date(r.updated * 1000).toLocaleDateString("zh-CN", {
                      month: "numeric",
                      day: "numeric",
                    })
                  : ""}
              </small>
            </span>
          </span>
          <span>{r.typeName}</span>
          <span>{r.progress}</span>
          <span>
            {r.updated
              ? new Date(r.updated * 1000).toLocaleDateString("zh-CN", {
                  month: "numeric",
                  day: "numeric",
                })
              : "—"}
          </span>
          <span className="subState" data-state={r.status}>
            {r.status}
          </span>
          <ChevronRight size={16} />
        </UnstyledButton>
      ))}
      {!rows.length && (
        <p className="subEmpty">{items.length ? "没有符合条件的订阅" : "暂无订阅"}</p>
      )}
    </Paper>
  );
}
