import { localOnly, providers } from "../catalog/options";
import { Schedule } from "./Schedule";
import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { Button, TextInput, NativeSelect, Textarea, Group, Stack } from "@mantine/core";
import { useForm } from "@mantine/form";
import { useState } from "react";
import { api } from "../../api/client";
import { message } from "./message";

const kinds = [
  { value: "music", label: "音乐" },
  { value: "novel", label: "小说" },
  { value: "comic", label: "漫画" },
  { value: "movie", label: "电影" },
  { value: "series", label: "电视剧" },
  { value: "anime", label: "番剧" },
  { value: "documentary", label: "纪录片" },
];
export function Libraries({ root }: { root: string }) {
  const state = useQuery({
    queryKey: ["libraries"],
    queryFn: () => api.listLibraries({}),
    refetchInterval: 30000,
  });
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const [local, setLocal] = useState(false);
  const form = useForm({
    onValuesChange: (v) => setLocal(localOnly(v.kind)),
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
              <Link to="/options" search={{ library: l.id }} className="cover">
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
                provider: localOnly(v.kind) ? "local" : v.provider,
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
            {local ? (
              <p>仅本地索引 · 支持无损音频与同名 CUE、TXT、EPUB 或 CBZ。按媒体类型分别建库。</p>
            ) : (
              <NativeSelect
                key={form.key("provider")}
                label="采集来源"
                data={providers}
                description="可在入库管理中调整来源和排除规则。"
                {...form.getInputProps("provider")}
              />
            )}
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
