import { providers } from "../catalog";
import { Settings, Schedule } from "../controls";
import { createFileRoute, Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import {
  Button,
  TextInput,
  PasswordInput,
  NativeSelect,
  Textarea,
  Group,
  Stack,
} from "@mantine/core";
import { useForm } from "@mantine/form";
import { z } from "zod";
import { useRef, useState } from "react";
import { ConnectError } from "@connectrpc/connect";
import { api, statusOptions } from "../api";
export const Route = createFileRoute("/setup")({ component: Setup });
const kinds = [
  { value: "movie", label: "电影" },
  { value: "series", label: "电视剧" },
  { value: "anime", label: "番剧" },
  { value: "documentary", label: "纪录片" },
];
function message(e: unknown) {
  return e instanceof ConnectError ? e.rawMessage : "无法连接服务，请重试";
}
function Setup() {
  const state = useQuery(statusOptions);
  const data = state.data;
  return (
    <main className="setup">
      <div className="heading">
        <h1>{!data ? "检查配置" : data.initialized ? "媒体库" : "首次配置"}</h1>
        {data?.initialized ? (
          <a href="#new-library">＋ 添加媒体库</a>
        ) : (
          <Link to="/">返回概览</Link>
        )}
      </div>
      {!data ? (
        <p>{state.isError ? "服务不可用，请检查连接" : "正在检查服务…"}</p>
      ) : data.initialized ? (
        <>
          <Settings data={data} refresh={() => void state.refetch()} />
          <Libraries root={data.mediaRoot} />
        </>
      ) : (
        <Connection managed={data.managedConnection} refresh={() => void state.refetch()} />
      )}
    </main>
  );
}
const required = z.string().trim().min(1, "请填写此项");
function Connection({ managed, refresh }: { managed: boolean; refresh: () => void }) {
  const [tested, setTested] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const attempt = useRef(0);
  const form = useForm({
    mode: "uncontrolled",
    initialValues: {
      host: "",
      port: "5432",
      user: "mymedia",
      password: "",
      database: "mymedia",
      serverName: "MyMedia",
      cacheGib: "20",
    },
    onValuesChange: () => {
      attempt.current++;
      setTested(false);
      setError("");
      setBusy(false);
    },
    validate: (v) => {
      const schema = z.object({
        serverName: required,
        cacheGib: z
          .string()
          .regex(/^\d+$/)
          .refine((x) => +x > 0 && +x <= 65536, "请输入 1 至 65536"),
        ...(managed
          ? {}
          : {
              host: required,
              user: required,
              database: required,
              port: z
                .string()
                .refine(
                  (x) => /^\d+$/.test(x) && +x > 0 && +x <= 65535,
                  "请输入 1 至 65535 的端口",
                ),
            }),
      });
      const result = schema.safeParse(v);
      return result.success
        ? {}
        : Object.fromEntries(result.error.issues.map((i) => [i.path[0], i.message]));
    },
  });
  const submit = form.onSubmit(async (v) => {
    const current = ++attempt.current;
    setBusy(true);
    setError("");
    try {
      await api.configure(
        { ...v, port: Number(v.port), cacheGib: Number(v.cacheGib), apply: tested },
        { timeoutMs: 15000 },
      );
      if (current !== attempt.current) return;
      if (tested) refresh();
      else setTested(true);
    } catch (e) {
      if (current === attempt.current) {
        setTested(false);
        setError(message(e));
      }
    } finally {
      if (current === attempt.current) setBusy(false);
    }
  });
  return (
    <section className="panel">
      <form onSubmit={submit}>
        <Stack gap="md">
          <h2>01　连接 PostgreSQL</h2>
          <p>使用独立数据库。测试连接不会建表，确认初始化后才会写入。请在可信局域网内操作。</p>
          <fieldset disabled={busy && tested}>
            <Stack>
              <div className="pair">
                <TextInput label="服务器名称" {...form.getInputProps("serverName")} />
                <TextInput label="缓存上限（GiB）" {...form.getInputProps("cacheGib")} />
              </div>
              {managed ? (
                <p>使用服务端已保存的数据库连接。</p>
              ) : (
                <>
                  <div className="pair">
                    <TextInput
                      label="主机地址"
                      placeholder="Mac mini 的局域网地址"
                      {...form.getInputProps("host")}
                    />
                    <TextInput label="端口" inputMode="numeric" {...form.getInputProps("port")} />
                  </div>
                  <TextInput label="数据库名" {...form.getInputProps("database")} />
                  <div className="pair">
                    <TextInput label="用户名" {...form.getInputProps("user")} />
                    <PasswordInput
                      label="密码"
                      autoComplete="new-password"
                      {...form.getInputProps("password")}
                    />
                  </div>
                </>
              )}
            </Stack>
          </fieldset>
          {error && (
            <p role="alert" className="warn">
              {error}
            </p>
          )}
          <Group>
            <Button color="cyan" type="submit" loading={busy}>
              {tested ? "初始化专用库" : "测试连接"}
            </Button>
            {tested && <span className="ok">连接成功</span>}
          </Group>
        </Stack>
      </form>
    </section>
  );
}
function Libraries({ root }: { root: string }) {
  const state = useQuery({
    queryKey: ["libraries"],
    queryFn: () => api.listLibraries({}),
    refetchInterval: 30000,
  });
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const form = useForm({
    mode: "uncontrolled",
    initialValues: { name: "", kind: "movie", provider: "local", language: "zh-CN", roots: "" },
    validate: {
      name: (v) => (v.trim() ? null : "请输入名称"),
      roots: (v) => (v.trim() ? null : "请填写目录"),
      language: (v) => (v.trim() ? null : "请填写语言"),
    },
  });
  async function scan(id: string) {
    try {
      setError("");
      await api.manageTask({ action: "scan", id, priority: 1 });
      setNotice("扫描已提交，可在任务页查看进度。");
    } catch (e) {
      setError(message(e));
    }
  }
  return (
    <>
      {state.isError && <p className="warn">读取媒体库失败，请检查数据库连接。</p>}
      {!!state.data?.libraries.length && (
        <div className="libraryList">
          {state.data.libraries.map((l) => (
            <section key={l.id} className="library">
              <Link to="/catalog" search={{ library: l.id }} className="cover">
                <img src={"/art/" + l.kind + ".svg"} alt="" />
                <span>{l.name}</span>
              </Link>
              <div className="line">
                <div>
                  <p>
                    {kinds.find((k) => k.value === l.kind)?.label} · {l.language}
                  </p>
                  {l.roots.map((r) => (
                    <p key={r} title={r}>
                      {r}
                      {l.unavailable.includes(r) && (
                        <span className="warn"> · 目录不可用，等待恢复</span>
                      )}
                    </p>
                  ))}
                </div>
                <Button color="cyan" variant="light" onClick={() => void scan(l.id)}>
                  扫描
                </Button>
              </div>
              <Schedule library={l} refresh={() => void state.refetch()} />
            </section>
          ))}
        </div>
      )}
      {notice && (
        <p className="ok" role="status">
          {notice}
        </p>
      )}
      <section className="panel" id="new-library">
        <form
          onSubmit={form.onSubmit(async (v) => {
            setBusy(true);
            setError("");
            setNotice("");
            try {
              await api.createLibrary({
                ...v,
                roots: v.roots
                  .split("\n")
                  .map((x) => x.trim())
                  .filter(Boolean),
              });
              form.reset();
              await state.refetch();
              setNotice("媒体库已创建，首次扫描已排队。");
            } catch (e) {
              setError(message(e));
            } finally {
              setBusy(false);
            }
          })}
        >
          <Stack>
            <h2>{state.data?.libraries.length ? "添加媒体库" : "02　创建媒体库"}</h2>
            <TextInput key={form.key("name")} label="媒体库名称" {...form.getInputProps("name")} />
            <div className="pair">
              <NativeSelect
                key={form.key("kind")}
                label="媒体类型"
                data={kinds}
                {...form.getInputProps("kind")}
              />
              <TextInput
                key={form.key("language")}
                label="元数据语言"
                {...form.getInputProps("language")}
              />
            </div>
            <NativeSelect
              key={form.key("provider")}
              label="采集来源"
              data={providers}
              description="可在入库管理中调整来源和排除规则。"
              {...form.getInputProps("provider")}
            />
            <Textarea
              key={form.key("roots")}
              label="媒体目录"
              autosize
              minRows={2}
              description={
                "每行一个服务端绝对路径，限于 " + root + " 下的可读目录。扫描只读，不会改动源文件。"
              }
              {...form.getInputProps("roots")}
            />
            {error && (
              <p role="alert" className="warn">
                {error}
              </p>
            )}
            <Group>
              <Button type="submit" color="cyan" loading={busy}>
                创建并扫描
              </Button>
              <Button
                variant="light"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  setError("");
                  setNotice("");
                  try {
                    const reply = await api.checkPaths({
                      roots: form
                        .getValues()
                        .roots.split("\n")
                        .map((x) => x.trim())
                        .filter(Boolean),
                    });
                    setNotice(reply.results.join(" / "));
                  } catch (e) {
                    setError(message(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                检查目录权限
              </Button>
            </Group>
          </Stack>
        </form>
      </section>
    </>
  );
}
