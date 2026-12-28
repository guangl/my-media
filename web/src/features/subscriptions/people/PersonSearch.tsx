import { EmptyState } from "../../ui/EmptyState";
import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import { Button, Checkbox, Group, Stack, Text } from "@mantine/core";
import { subscriptionRequest } from "../../../api/client";
import { FilterChips } from "../../ui/FilterChips";
import { Notice } from "../../ui/Notice";
import { SearchField } from "../../ui/SearchField";
import type { Details, Person, PersonRule, Role, Show, VideoKind } from "../model";
import { videoMatches } from "../videoDiscovery";
import { isFC2, matchingRule, roleLabels, roles, visibleCredit, withCredit } from "./model";
import "./people.css";

export function SearchModes({
  kind,
  role,
  busy,
  select,
}: {
  kind: VideoKind;
  role: Role | null;
  busy: boolean;
  select: (role: Role | null) => void;
}) {
  const title = kind === "av" ? "按番号" : kind === "series" ? "按剧名" : "按片名";
  return (
    <FilterChips<Role | "title">
      label="搜索方式"
      value={role ?? "title"}
      options={[
        { value: "title", label: title },
        ...roles[kind].map((value) => ({ value, label: "按" + roleLabels[value] })),
      ]}
      disabled={busy}
      onChange={(value) => select(value === "title" ? null : value)}
    />
  );
}

export function PersonSearch({
  kind,
  role,
  people,
  source,
  canPrepare,
  busy,
  send,
  children,
}: {
  kind: VideoKind;
  role: Role;
  people: PersonRule[];
  source?: string;
  canPrepare?: boolean;
  busy: boolean;
  send: (action: string, body: unknown) => Promise<void>;
  children: (works: ReturnType<typeof videoMatches>) => ReactNode;
}) {
  const [input, setInput] = useState("");
  const [results, setResults] = useState<Person[]>();
  const [preview, setPreview] = useState<{
    person: Person;
    works: ReturnType<typeof videoMatches>;
    pending: ReturnType<typeof videoMatches>;
    loadedFC2: boolean;
  }>();
  const [includeFC2, setIncludeFC2] = useState(false);
  const [includeAll, setIncludeAll] = useState(false);
  const [credits, setCredits] = useState<Map<string | number, Show>>(new Map());
  const privateWorks = kind === "av";
  useEffect(() => {
    if (!preview || !privateWorks || !canPrepare) return;
    let cancelled = false;
    const queue = preview.pending.slice();
    async function load() {
      while (!cancelled) {
        const row = queue.shift();
        if (!row) return;
        const { kind, ref } = row.show;
        const detail = await subscriptionRequest<Details | null>("details", { kind, ref }).catch(
          () => null,
        );
        if (!cancelled) {
          const show = withCredit(row.show, detail);
          setCredits((current) => new Map(current).set(row.key, show));
        }
      }
    }
    void load();
    void load();
    return () => {
      cancelled = true;
    };
  }, [preview, privateWorks, canPrepare]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const label = roleLabels[role];
  const disabled = loading || busy;
  const current = preview && matchingRule(people, kind, role, preview.person.ref);

  // Keep names out of URLs and query caches. Only fetch credits on explicit selection.
  async function lookup(person?: Person, expandFC2 = false) {
    const q = input.trim();
    if (!q || disabled) return;
    setError("");
    setLoading(true);
    try {
      if (person) {
        const works = await subscriptionRequest<Show[]>("people", {
          op: "works",
          kind,
          role,
          ref: person.ref,
          includeFC2: expandFC2 || undefined,
        });
        const matches = videoMatches({ kind }, works).filter(
          ({ show }) => expandFC2 || !isFC2(show),
        );
        const retained = new Map(
          matches.flatMap(({ key }) => {
            const prior = expandFC2 && credits.get(key);
            return prior ? [[key, prior] as const] : [];
          }),
        );
        setCredits(
          privateWorks && !canPrepare
            ? new Map(matches.map(({ key, show }) => [key, withCredit(show, null)]))
            : retained,
        );
        if (!expandFC2) setIncludeAll(false);
        setIncludeFC2(expandFC2);
        setPreview({
          person,
          works: matches,
          pending: matches.filter(({ key }) => !retained.has(key)),
          loadedFC2: expandFC2,
        });
      } else {
        setResults(undefined);
        setResults(await subscriptionRequest<Person[]>("people", { op: "search", kind, role, q }));
      }
    } catch (e) {
      if (expandFC2) setIncludeFC2(false);
      setError(e instanceof Error ? e.message : "查询失败，请稍后重试");
    } finally {
      setLoading(false);
    }
  }

  if (preview) {
    const { person } = preview;
    const works = preview.works.filter(({ show }) => includeFC2 || !isFC2(show));
    const shown = privateWorks
      ? works.flatMap(({ key }) => {
          const show = credits.get(key);
          return show && visibleCredit(show, includeAll) ? [{ key, show }] : [];
        })
      : works;
    const checked = works.filter(({ key }) => credits.has(key)).length;
    const checking = privateWorks && checked < works.length;
    return (
      <>
        <Group justify="space-between">
          <div>
            <h2>{person.name}</h2>
            <p>
              {label} · {person.ref}
            </p>
          </div>
          <Group gap="xs">
            <Button
              variant="subtle"
              disabled={disabled}
              onClick={() => {
                setError("");
                setPreview(undefined);
              }}
            >
              返回人物列表
            </Button>
            <Button
              disabled={
                disabled ||
                !!current ||
                !works.length ||
                (privateWorks && !canPrepare && !includeAll)
              }
              onClick={() => {
                setLoading(true);
                void send("people", {
                  op: "follow",
                  kind,
                  role,
                  ref: person.ref,
                  name: person.name,
                  includeFC2: privateWorks && includeFC2 ? true : undefined,
                  creditFilter:
                    privateWorks && canPrepare ? (includeAll ? "all" : "solo") : undefined,
                }).finally(() => setLoading(false));
              }}
            >
              {current ? (current.enabled ? "已订阅新作" : "已暂停新作订阅") : "订阅新作"}
            </Button>
          </Group>
        </Group>
        {privateWorks && (
          <Group justify="space-between" gap="xs">
            <FilterChips<"solo" | "all">
              label="作品范围"
              value={includeAll ? "all" : "solo"}
              options={[
                { value: "solo", label: "单体" },
                { value: "all", label: "全部（含多人和合集）" },
              ]}
              onChange={(mode) => setIncludeAll(mode === "all")}
            />
            <Checkbox
              label="包含 FC2"
              checked={includeFC2}
              disabled={disabled}
              onChange={(event) => {
                const enabled = event.currentTarget.checked;
                setIncludeFC2(enabled);
                if (enabled && !preview.loadedFC2) void lookup(person, true);
              }}
            />
            <Text size="sm" c="var(--muted)" role="status">
              {loading && !busy
                ? "正在读取片单…"
                : checking
                  ? "正在核对资料 " + checked + " / " + works.length
                  : "共 " + shown.length + " 部"}
            </Text>
          </Group>
        )}
        {error && <Notice kind="error">{error}</Notice>}
        {privateWorks && includeFC2 && (
          <Text size="sm" c="var(--muted)">
            FC2 条目来自资料站，无法确认是否为本人出演。人数不明的条目仅在“全部”中显示。
          </Text>
        )}
        {privateWorks && !canPrepare && (
          <Text size="sm" c="var(--muted)">
            未启用资料预取，无法确认出演人数。选择“全部”可按番号查看。
          </Text>
        )}
        <Text size="sm" c="var(--muted)">
          {current ? (
            (current.creditFilter === "solo" ? "仅订阅单体新作。" : "") +
            (privateWorks ? (current.includeFC2 ? "订阅包含 FC2。" : "订阅排除 FC2。") : "") +
            "可在订阅首页管理这项人物订阅"
          ) : (
            <>
              订阅新作后，
              {privateWorks && !includeAll
                ? "仅自动添加已确认的单体作品"
                : kind === "series"
                  ? "来源新收录的参演剧集会按季加入订阅"
                  : "来源新收录的作品会自动加入订阅"}
            </>
          )}
          。已有作品可逐一订阅。
        </Text>
        {shown.length
          ? children(shown)
          : !checking && (
              <EmptyState>
                {privateWorks && !includeAll
                  ? "暂无已确认的单体作品，可切换到全部查看。"
                  : "暂无可确认的相关作品"}
              </EmptyState>
            )}
      </>
    );
  }

  return (
    <>
      <form
        className="subVideoForm"
        autoComplete="off"
        onSubmit={(event) => {
          event.preventDefault();
          void lookup();
        }}
      >
        <SearchField
          label={label + "姓名"}
          maxLength={120}
          placeholder={"搜索" + label}
          autoCorrect="off"
          autoComplete="off"
          spellCheck={false}
          disabled={disabled}
          value={input}
          onChange={(value) => {
            setInput(value);
            setResults(undefined);
            setError("");
          }}
        />
        <Button type="submit" disabled={disabled || !input.trim()}>
          搜索
        </Button>
      </form>
      <Text size="sm" c="var(--muted)">
        {kind === "av"
          ? "姓名仅发送至 JavDB / JavBus。能访问服务器的用户都可以查看订阅。"
          : "输入姓名，核对人物资料后查看作品。" + (source ? "人物资料来自 " + source + "。" : "")}
      </Text>
      {error && <Notice kind="error">{error}</Notice>}
      {loading && <Notice>{results ? "正在查找作品…" : "正在查找人物…"}</Notice>}
      {results && !results.length && <Notice>没有匹配的{label}</Notice>}
      {!!results?.length && (
        <Stack gap={0}>
          {results.map((person) => (
            <div className="personRow" key={person.ref}>
              <div>
                <Group gap="sm">
                  <h3>{person.name}</h3>
                  {matchingRule(people, kind, role, person.ref) && (
                    <Text size="xs" c="var(--muted)">
                      已订阅
                    </Text>
                  )}
                </Group>
                <p>{[person.hint, person.ref].filter(Boolean).join(" · ")}</p>
              </div>
              <Button
                variant="light"
                aria-description={person.name + " · " + person.ref}
                disabled={disabled}
                onClick={() => void lookup(person)}
              >
                查看作品
              </Button>
            </div>
          ))}
        </Stack>
      )}
    </>
  );
}
