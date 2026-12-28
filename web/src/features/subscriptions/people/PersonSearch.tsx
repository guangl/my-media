import { useState } from "react";
import type { ReactNode } from "react";
import { Alert, Button, Group, Stack, Text, TextInput } from "@mantine/core";
import { Search } from "lucide-react";
import { subscriptionRequest } from "../../../api/client";
import type { Person, PersonRule, Role, Show, VideoKind } from "../model";
import { videoMatches } from "../videoDiscovery";
import { matchingRule, roleLabels, roles } from "./model";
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
  return (
    <Group role="group" aria-label="搜索方式" gap={4}>
      {[null, ...roles[kind]].map((option) => (
        <Button
          key={option ?? "title"}
          variant={role === option ? "light" : "subtle"}
          aria-pressed={role === option}
          disabled={busy}
          px="sm"
          onClick={() => select(option)}
        >
          按
          {option
            ? roleLabels[option]
            : kind === "av"
              ? "番号"
              : kind === "series"
                ? "剧名"
                : "片名"}
        </Button>
      ))}
    </Group>
  );
}

export function PersonSearch({
  kind,
  role,
  people,
  source,
  busy,
  send,
  children,
}: {
  kind: VideoKind;
  role: Role;
  people: PersonRule[];
  source?: string;
  busy: boolean;
  send: (action: string, body: unknown) => Promise<void>;
  children: (works: ReturnType<typeof videoMatches>) => ReactNode;
}) {
  const [input, setInput] = useState("");
  const [results, setResults] = useState<Person[]>();
  const [preview, setPreview] = useState<{
    person: Person;
    works: ReturnType<typeof videoMatches>;
  }>();
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const label = roleLabels[role];
  const disabled = loading || busy;
  const current = preview && matchingRule(people, kind, role, preview.person.ref);

  // Keep names out of URLs and query caches. Only fetch credits on explicit selection.
  async function lookup(person?: Person) {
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
        });
        setPreview({ person, works: videoMatches({ kind }, works) });
      } else {
        setResults(undefined);
        setResults(await subscriptionRequest<Person[]>("people", { op: "search", kind, role, q }));
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : "查询失败，请稍后重试");
    } finally {
      setLoading(false);
    }
  }

  if (preview) {
    const { person, works } = preview;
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
            <Button variant="subtle" disabled={busy} onClick={() => setPreview(undefined)}>
              返回人物列表
            </Button>
            <Button
              loading={loading}
              disabled={busy || !!current || !works.length}
              onClick={() => {
                setLoading(true);
                void send("people", {
                  op: "follow",
                  kind,
                  role,
                  ref: person.ref,
                  name: person.name,
                }).finally(() => setLoading(false));
              }}
            >
              {current ? (current.enabled ? "已订阅新作" : "已暂停新作订阅") : "订阅新作"}
            </Button>
          </Group>
        </Group>
        <Text size="sm" c="var(--muted)">
          {current ? (
            "可在订阅首页管理这项人物订阅"
          ) : (
            <>
              订阅新作后，
              {kind === "series"
                ? "来源新收录的参演剧集会按季加入订阅"
                : "来源新收录的作品会自动加入订阅"}
            </>
          )}
          。已有作品可逐一订阅。
        </Text>
        {works.length ? children(works) : <Text c="var(--muted)">暂无可确认的相关作品</Text>}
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
        <TextInput
          label={label + "姓名"}
          maxLength={120}
          placeholder={"搜索" + label}
          leftSection={<Search size={16} aria-hidden />}
          autoCorrect="off"
          autoComplete="off"
          spellCheck={false}
          disabled={disabled}
          value={input}
          onChange={(event) => {
            setInput(event.currentTarget.value);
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
          ? "搜索会将姓名发送给" + (source || "私密来源") + "。能访问服务器的用户都可以查看订阅。"
          : "输入姓名，核对人物资料后查看作品。" + (source ? "人物资料来自 " + source + "。" : "")}
      </Text>
      {error && <Alert color="red">{error}</Alert>}
      {loading && <Text role="status">{results ? "正在查找作品…" : "正在查找人物…"}</Text>}
      {results && !results.length && <Text role="status">没有匹配的{label}</Text>}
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
