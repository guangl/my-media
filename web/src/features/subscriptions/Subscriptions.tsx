import { useMemo, useState } from "react";
import { Button, Group, Stack } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { ArrowLeft, ListChecks, Plus } from "lucide-react";
import { subscriptionRequest } from "../../api/client";
import { Notice } from "../ui/Notice";
import { Link } from "@tanstack/react-router";
import { NovelSubscriptions } from "./novels/NovelSubscriptions";
import { Editor } from "./Editor";
import { List } from "./List";
import type { SubscriptionView } from "./List";
import { MediaTypes } from "./MediaTypes";
import { VideoSearch } from "./VideoSearch";
import { WorkSearch } from "./WorkSearch";
import { isVideoKind, labels, withDownloadProgress } from "./model";
import type { Kind } from "./model";
import { People } from "./people/People";
import { visiblePeople } from "./people/model";
import { subscriptionOptions } from "./queries";
import "./list.css";
import "./calendar.css";

export function Subscriptions({
  attention,
  setAttention,
}: {
  attention: boolean;
  setAttention: (value: boolean) => void;
}) {
  const [novels, setNovels] = useState(false);
  const [kind, setKind] = useState<Kind | null>(null);
  const [view, setView] = useState<SubscriptionView>("list");
  const [editorId, setEditorId] = useState<string>();
  const [notice, setNotice] = useState("");
  const [feedback, setFeedback] = useState("");
  const [busy, setBusy] = useState(false);
  const query = useQuery({
    ...subscriptionOptions,
    enabled: !novels,
    refetchInterval: !kind ? 30000 : false,
  });
  const data = query.data;
  const items = useMemo(() => (data ? withDownloadProgress(data.items, data.jobs) : []), [data]);
  const editing = editorId && items.find((item) => item.id === editorId);
  async function run(action: string, body: unknown = {}) {
    setBusy(true);
    setFeedback("");
    setNotice("");
    try {
      const result = await subscriptionRequest<{ count?: number; added?: number }>(action, body);
      if (action === "saveSeasons") setFeedback("已新增 " + (result.added ?? 0) + " 季订阅。");
      if (action === "backfill") setFeedback(`已提交 ${result.count ?? 1} 部作品的补齐任务。`);
      await query.refetch();
      if (action === "toggle" && view === "batch") setView("list");
    } catch (e) {
      setNotice(String(e));
      throw e;
    } finally {
      setBusy(false);
    }
  }
  function send(action: string, body: unknown = {}) {
    return run(action, body).catch(() => undefined);
  }
  if (novels) return <NovelSubscriptions close={() => setNovels(false)} />;
  const books = (
    <Button variant="default" onClick={() => setNovels(true)}>
      小说订阅
    </Button>
  );
  if (!data)
    return (
      <main>
        <h1>订阅</h1>
        {books}
        <Notice
          kind={query.isError ? "error" : "info"}
          action={{
            label: "重新连接",
            onClick: () => void query.refetch(),
            disabled: query.isFetching,
          }}
        >
          {query.error?.message || "正在连接订阅服务"}
        </Notice>
      </main>
    );
  const kinds = (Object.keys(labels) as Kind[]).filter((k) => data.kinds.includes(k));
  const live = data.live && !data.preview;
  const people = visiblePeople(data.people, data.kinds);
  return (
    <main>
      <div className="heading subHeadingBar">
        <div>
          <h1>{kind ? "添加订阅" : "订阅"}</h1>
          {!kind && (
            <p>
              <span
                className="subState"
                data-state={data.preview ? "模拟" : data.live ? "订阅中" : "待补齐"}
              >
                {data.preview ? "仅模拟" : data.live ? "自动调度中" : "调度已暂停"}
              </span>
              {data.items.filter((r) => r.enabled).length} 部作品已启用
              {people.length > 0 && " · " + people.length + " 项人物订阅"}
            </p>
          )}
        </div>
        {!kind ? (
          <Group gap="xs" className="subHeadingActions">
            {view === "list" && books}
            {view === "list" && items.length > 0 && (
              <Button
                variant="default"
                leftSection={<ListChecks size={16} />}
                onClick={() => setView("batch")}
              >
                批量管理
              </Button>
            )}
            <Button
              disabled={!kinds.length}
              leftSection={<Plus size={17} />}
              onClick={() => {
                setNotice("");
                setView("list");
                setKind(kinds[0]);
              }}
            >
              添加订阅
            </Button>
          </Group>
        ) : (
          <Button
            variant="subtle"
            leftSection={<ArrowLeft size={16} />}
            onClick={() => {
              setNotice("");
              setKind(null);
            }}
          >
            返回订阅
          </Button>
        )}
      </div>
      <Stack>
        {!kind && !!data.pendingMigration && (
          <Notice kind="info">
            {data.pendingMigration}{" "}
            项旧订阅已暂停并保留待迁移。请在电影中按片名或人物重新搜索，核对后再订阅。
          </Notice>
        )}
        {feedback && !kind && (
          <Notice kind="success">
            {feedback}{" "}
            <Link to="/tasks" search={{ page: "events", id: "" }}>
              查看运行记录
            </Link>
          </Notice>
        )}
        {notice && !editing && <Notice kind="error">{notice}</Notice>}
        {!kind && view === "list" && !attention && (
          <People rules={people} busy={busy} send={send} />
        )}
        {!kind && (
          <List
            attention={attention}
            setAttention={setAttention}
            items={items}
            backfill={live ? () => send("backfill", { all: true }) : undefined}
            busy={busy}
            hasPeople={people.length > 0}
            view={view}
            shows={data.shows ?? {}}
            setView={setView}
            open={setEditorId}
            toggle={(keys, enabled) => send("toggle", { keys, enabled })}
          />
        )}
        {kind && (
          <>
            <MediaTypes
              kinds={kinds}
              value={kind}
              busy={busy}
              choose={(next) => {
                setNotice("");
                setKind(next);
              }}
            />
            {!kinds.includes(kind) ? (
              <Notice kind="warning">订阅服务已停用此类型，请选择其他类型。</Notice>
            ) : isVideoKind(kind) ? (
              <VideoSearch key={kind} kind={kind} data={data} busy={busy} send={send} />
            ) : (
              <WorkSearch key={kind} kind={kind} data={data} refresh={() => query.refetch()} />
            )}
          </>
        )}
        {editing && (
          <Editor
            live={live}
            events={data.events ?? []}
            item={editing}
            close={() => setEditorId(undefined)}
            run={run}
          />
        )}
      </Stack>
    </main>
  );
}
