import { useState } from "react";
import { Button, Drawer, FileInput, Group, NativeSelect, TextInput, Textarea } from "@mantine/core";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";

type Settings = {
  version: number;
  name: string;
  roots: string[];
  language: string;
  kind: string;
  hasCover: boolean;
  hidden: { identity: string; title: string }[];
};

export function LibrarySettings({ lib, item }: { lib: Library; item?: CatalogItem }) {
  const [settings, set] = useState<Settings>();
  const [busy, lock] = useState(false);
  const [error, notify] = useState("");
  const [confirmName, confirm] = useState("");
  const [cover, setCover] = useState<File | null>();
  const endpoint = "/manage/library/" + lib.id;
  async function load() {
    lock(true);
    notify("");
    confirm("");
    setCover(undefined);
    try {
      const res = await fetch(endpoint);
      if (!res.ok) throw new Error();
      set(await res.json());
    } catch {
      notify("无法读取媒体库设置。");
    } finally {
      lock(false);
    }
  }
  async function save(action: string, extra: Record<string, unknown>) {
    if (!settings) return;
    lock(true);
    notify("");
    try {
      let bytes: string | undefined;
      if (action === "edit" && cover !== undefined) {
        if (cover && cover.size > 921600) {
          notify("封面不能超过 900 KiB。");
          return;
        }
        bytes = cover
          ? Array.from(new Uint8Array(await cover.arrayBuffer()), (byte) =>
              byte.toString(16).padStart(2, "0"),
            ).join("")
          : "";
      }
      const res = await fetch(endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ action, version: settings.version, ...extra, cover: bytes }),
      });
      if (!res.ok) {
        notify((await res.text()) || "无法保存。");
        return;
      }
      if (action === "remove") location.assign("/");
      else location.reload();
    } catch {
      notify("无法保存，请检查连接。");
    } finally {
      lock(false);
    }
  }
  return (
    <>
      <Button variant="default" disabled={busy} onClick={load}>
        管理本库
      </Button>
      {!settings && error && <span role="alert">{error}</span>}
      <Drawer
        opened={!!settings}
        onClose={() => set(undefined)}
        position="right"
        title={"管理媒体库 · " + lib.name}
      >
        {settings && (
          <fieldset disabled={busy}>
            {error && <p role="alert">{error}</p>}
            {item && (
              <section className="inventory">
                <strong>{item.title}</strong>
                <p>隐藏后整部作品及后续分集不再显示，保留源文件。</p>
                <Button
                  variant="light"
                  onClick={() => save("hide", { item: item.id, revision: Number(item.revision) })}
                >
                  隐藏整部作品
                </Button>
              </section>
            )}
            {settings.hidden.map((h) => (
              <Group key={h.identity} justify="space-between">
                <span>{h.title}</span>
                <Button variant="subtle" onClick={() => save("restore", { identity: h.identity })}>
                  恢复显示
                </Button>
              </Group>
            ))}
            <form
              onSubmit={(e) => {
                e.preventDefault();
                const form = new FormData(e.currentTarget);
                void save("edit", {
                  name: form.get("name"),
                  language: form.get("language"),
                  kind: form.get("kind"),
                  roots: String(form.get("roots"))
                    .split("\n")
                    .map((v) => v.trim())
                    .filter(Boolean),
                });
              }}
            >
              <TextInput label="库名称" required name="name" defaultValue={settings.name} />
              <NativeSelect
                mt="sm"
                label="媒体类型"
                name="kind"
                data={[
                  { value: "movie", label: "电影" },
                  { value: "series", label: "电视剧" },
                  { value: "anime", label: "番剧" },
                  { value: "documentary", label: "纪录片" },
                ]}
                defaultValue={settings.kind}
              />
              <TextInput
                mt="sm"
                label="资料语言"
                name="language"
                required
                defaultValue={settings.language}
              />
              <Textarea
                mt="sm"
                required
                label="媒体目录，每行一个绝对路径"
                name="roots"
                autosize
                minRows={2}
                defaultValue={settings.roots.join("\n")}
              />
              <FileInput
                mt="sm"
                label="自定义封面"
                description="JPEG 或 PNG，最大 900 KiB"
                accept="image/jpeg,image/png"
                value={cover ?? null}
                onChange={setCover}
                placeholder={cover === null ? "将使用默认封面" : "选择图片"}
              />
              {(settings.hasCover || cover) && (
                <Button variant="subtle" onClick={() => setCover(null)}>
                  恢复默认封面
                </Button>
              )}
              <p>
                请在扫描结束后保存。更换类型或语言会重新采集未锁定的资料。移除目录不会删除源文件。
              </p>
              <Button type="submit">保存媒体库设置</Button>
            </form>
            <details className="inventory">
              <summary>移除媒体库</summary>
              <p>将停止扫描并移除本库配置。保留磁盘文件，重新建库不会自动关联旧记录。</p>
              <TextInput
                label={"输入库名「" + lib.name + "」确认"}
                value={confirmName}
                onChange={(e) => confirm(e.currentTarget.value)}
              />
              <Button
                mt="sm"
                color="red"
                disabled={confirmName !== lib.name}
                onClick={() => save("remove", { confirm: confirmName })}
              >
                确认移除配置
              </Button>
            </details>
          </fieldset>
        )}
      </Drawer>
    </>
  );
}
