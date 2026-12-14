import { useQuery } from "@tanstack/react-query";
import { LayoutGrid, List, Search, RefreshCw } from "lucide-react";
import { Drawer, Button, Checkbox, Group, NativeSelect, TextInput } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import { states, localOnly } from "./options";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { errorText } from "./errorText";
import { Editor } from "./Editor";
import { Rules } from "./Rules";

export function LibraryView({ lib }: { lib: Library }) {
  const [grid, setGrid] = useState(true);
  const [opened, open] = useState(false);
  const [search, setSearch] = useState("");
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("");
  const [pages, setPages] = useState([""]);
  const [selection, setSelection] = useState<CatalogItem[]>([]);
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const after = pages.at(-1) ?? "";
  const data = useQuery({
    queryKey: ["catalog", lib.id, after, filter, query],
    queryFn: () => api.catalog({ libraryId: lib.id, after, filter, query }),
    refetchInterval: 3000,
  });
  const rules = useQuery({
    queryKey: ["rules", lib.id],
    queryFn: () => api.scanRules({ libraryId: lib.id, action: "get" }),
  });
  const items = data.data?.items ?? [];
  function reset() {
    setPages([""]);
    setSelection([]);
    setNotice("");
  }
  async function act(
    action: string,
    extra: {
      scope?: string;
      provider?: string;
      externalId?: string;
      unlock?: string[];
      fields?: { key: string; value: string }[];
    } = {},
  ) {
    if (action === "confirm" && !confirm("确认从片库隐藏所选缺失记录？不会删除磁盘文件。")) return;
    setBusy(true);
    setNotice("");
    try {
      const result = await api.changeItems({
        libraryId: lib.id,
        action,
        ids: selection.map((i) => i.id),
        revisions: selection.map((i) => i.revision),
        ...extra,
      });
      setNotice("已更新 " + result.affected + " 条记录。");
      setSelection([]);
      open(false);
      await data.refetch();
    } catch (e) {
      setNotice(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  const local = localOnly(lib.kind);
  const item = selection[0];
  return (
    <>
      {rules.data?.rules && (
        <Rules
          kind={lib.kind}
          initial={rules.data.rules}
          refresh={() => {
            void rules.refetch();
            void data.refetch();
          }}
        />
      )}
      {rules.isError && <p className="warn">读取扫描规则失败</p>}
      <section className="results">
        <Group justify="space-between">
          <h2>库内文件 · {data.data?.total ?? 0}</h2>
          <Group gap={6}>
            <span>待采集 {data.data?.pending ?? 0}</span>
            <Button
              aria-label="网格显示"
              aria-pressed={grid}
              variant={grid ? "light" : "subtle"}
              onClick={() => setGrid(true)}
            >
              <LayoutGrid size={19} />
            </Button>
            <Button
              aria-label="列表显示"
              aria-pressed={!grid}
              variant={grid ? "subtle" : "light"}
              onClick={() => setGrid(false)}
            >
              <List size={19} />
            </Button>
          </Group>
        </Group>
        <form
          className="filters"
          onSubmit={(e) => {
            e.preventDefault();
            reset();
            setQuery(search.trim());
          }}
        >
          <div className="pair">
            <TextInput
              aria-label="查找"
              leftSection={<Search size={16} aria-hidden />}
              value={search}
              placeholder="名称、路径或来源 ID"
              onChange={(e) => setSearch(e.target.value)}
            />
            <NativeSelect
              aria-label="处理状态"
              value={filter}
              data={[
                { value: "", label: "全部" },
                ...Object.entries(states).map(([value, label]) => ({ value, label })),
              ]}
              onChange={(e) => {
                setFilter(e.target.value);
                reset();
              }}
            />
          </div>
          <Group gap={6}>
            <Button type="submit" variant="filled" color="cyan">
              查询
            </Button>
            <Button
              leftSection={<RefreshCw size={15} aria-hidden />}
              variant="default"
              disabled={busy}
              onClick={async () => {
                try {
                  await api.manageTask({ action: "scan", id: lib.id, priority: 1 });
                  setNotice("扫描已提交，可在任务页查看。");
                } catch (e) {
                  setNotice(errorText(e));
                }
              }}
            >
              重新扫描
            </Button>
            <Button variant="subtle" onClick={() => setSelection(selection.length ? [] : items)}>
              {selection.length ? "清空选择" : "选择本页"}
            </Button>
            {selection.length > 0 && (
              <Button onClick={() => open(true)}>编辑所选 ({selection.length})</Button>
            )}
          </Group>
        </form>
        {notice && (
          <p role="status" className="warn">
            {notice}
          </p>
        )}
        {item && (
          <Drawer
            size="lg"
            position="right"
            opened={opened}
            onClose={() => open(false)}
            title={selection.length > 1 ? "已选 " + selection.length + " 项" : item.title}
            closeButtonProps={{ "aria-label": "关闭" }}
          >
            <fieldset disabled={busy}>
              <div className="edit">
                {notice && (
                  <p className="warn" role="status">
                    {notice}
                  </p>
                )}
                {selection.length === 1 && (
                  <>
                    <img
                      className="still"
                      src={item.thumbnail || "/art/" + lib.kind + ".svg"}
                      alt=""
                    />
                    <p>{item.path}</p>
                    <p>
                      {item.technical} {item.reason}
                    </p>
                    {local && item.state === "indexed" && (
                      <Contents key={item.id + item.revision} lib={lib} item={item} />
                    )}
                  </>
                )}
                {selection.some(
                  (old) => !items.some((i) => i.id === old.id && i.revision === old.revision),
                ) && <p className="warn">记录已更新，请重新选择后再提交。</p>}
                <Group my="sm">
                  {!local && (
                    <>
                      {" "}
                      <Button variant="light" onClick={() => act("refresh")}>
                        重刮所选
                      </Button>
                      {selection.length === 1 && (
                        <>
                          <Button
                            variant="light"
                            onClick={() => act("refresh", { scope: "series" })}
                          >
                            整部重刮
                          </Button>
                          {item.season && (
                            <Button
                              variant="light"
                              onClick={() => act("refresh", { scope: "season" })}
                            >
                              本季重刮
                            </Button>
                          )}
                        </>
                      )}
                    </>
                  )}
                  <Button variant="light" onClick={() => act("recheck")}>
                    重新检测
                  </Button>
                  {selection.every((i) => i.state === "held") && (
                    <Button color="orange" onClick={() => act("confirm")}>
                      确认缺失
                    </Button>
                  )}
                </Group>
                <Editor
                  key={selection.map((s) => s.id).join(",")}
                  item={item}
                  single={selection.length === 1}
                  lib={lib}
                  act={act}
                />
              </div>
            </fieldset>
          </Drawer>
        )}
        {data.isError ? (
          <p className="warn">读取失败，请检查数据库连接。</p>
        ) : !items.length ? (
          <p>{data.isPending ? "正在读取…" : "没有符合条件的记录。"}</p>
        ) : (
          <div className={grid ? "mediaGrid" : "mediaList"}>
            {items.map((i) => (
              <div className="line media" key={i.id}>
                <Checkbox
                  aria-label={"选择 " + i.title}
                  checked={selection.some((s) => s.id === i.id)}
                  onChange={(e) =>
                    setSelection(
                      e.target.checked ? [...selection, i] : selection.filter((v) => v.id !== i.id),
                    )
                  }
                />
                <img
                  className="thumb"
                  alt=""
                  loading="lazy"
                  src={i.thumbnail || "/art/" + lib.kind + ".svg"}
                />
                <div style={{ flex: 1 }}>
                  <button
                    className="itemName"
                    onClick={() => {
                      setSelection([i]);
                      setNotice("");
                      open(true);
                    }}
                  >
                    {i.title} {i.season && "S" + i.season} {i.episode && "E" + i.episode}
                  </button>
                  <p title={i.path}>{i.path}</p>
                  <p>
                    {i.technical} {i.externalId && i.provider + " · " + i.externalId}
                  </p>
                  <span className={i.playable || i.state === "indexed" ? "ok" : "warn"}>
                    {states[i.state]}{" "}
                    {i.state === "indexed" ? "" : i.playable ? "通过快速检查" : "暂不可用"}{" "}
                    {i.reason}
                  </span>
                </div>
              </div>
            ))}
          </div>
        )}
        <Group mt="md">
          <Button
            variant="light"
            disabled={pages.length === 1}
            onClick={() => {
              setSelection([]);
              setPages(pages.slice(0, -1));
            }}
          >
            上一页
          </Button>
          第 {pages.length} 页
          <Button
            variant="light"
            disabled={!data.data?.next}
            onClick={() => {
              setSelection([]);
              setPages([...pages, data.data!.next]);
            }}
          >
            下一页
          </Button>
        </Group>
      </section>
    </>
  );
}

function Contents({ lib, item }: { lib: Library; item: CatalogItem }) {
  const [offset, setOffset] = useState(0);
  const page = useQuery({
    queryKey: ["contents", lib.id, item.id, item.revision, offset],
    queryFn: () => api.catalog({ libraryId: lib.id, contentsId: item.id, offset }),
  });
  if (page.isError) return <p className="warn">目录读取失败，请重新打开。</p>;
  if (!page.data) return <p>正在读取目录…</p>;
  const { contents, total } = page.data;
  return (
    <section>
      <h3>
        {{ music: "曲目", comic: "页面", novel: "章节" }[lib.kind]} · {total}
      </h3>
      <ol
        start={offset + 1}
        style={{ maxHeight: 300, overflow: "auto", overflowWrap: "anywhere" }}
        key={offset}
      >
        {contents.map((unit, i) => (
          <li key={offset + i}>
            {unit.group && unit.group + " · "}
            {unit.title}
            {lib.kind === "music" && " · " + (Number(unit.startMs) / 1000).toFixed(2) + " 秒"}
            {unit.line > 0 && " · 第 " + unit.line + " 行"}
          </li>
        ))}
      </ol>
      {total > 100 && (
        <Group>
          <Button disabled={!offset} onClick={() => setOffset(offset - 100)}>
            上 100 项
          </Button>
          <Button
            disabled={offset + contents.length >= total}
            onClick={() => setOffset(offset + 100)}
          >
            下 100 项
          </Button>
        </Group>
      )}
    </section>
  );
}
