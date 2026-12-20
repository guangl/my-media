import { LibraryArtwork } from "../setup/LibraryArtwork";
import { Link } from "@tanstack/react-router";
import { languageOptions } from "../setup/languages";
import { DirectoryPicker } from "../setup/DirectoryPicker";
import { useEffect, useState } from "react";
import { Button, FileInput, Group, Select, TextInput } from "@mantine/core";
import type { Library } from "../../gen/mymedia/v1/system_pb";

type Settings = {
  version: number;
  name: string;
  roots: string[];
  language: string;
  kind: string;
  hasCover: boolean;
  hidden: { identity: string; title: string }[];
};

export function LibrarySettings({ lib }: { lib: Library }) {
  const [roots, setRoots] = useState<string[]>([]);
  const [settings, set] = useState<Settings>();
  const [busy, lock] = useState(false);
  const [error, notify] = useState("");

  const [cover, setCover] = useState<File | null>();
  const endpoint = "/manage/library/" + lib.id;
  useEffect(() => {
    async function load() {
      lock(true);
      notify("");

      setCover(undefined);
      try {
        const res = await fetch(endpoint);
        if (!res.ok) throw new Error();
        const data: Settings = await res.json();
        set(data);
        setRoots(data.roots);
      } catch {
        notify("无法读取媒体库设置。");
      } finally {
        lock(false);
      }
    }
    void load();
  }, [endpoint]);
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
      <section>
        {!settings && <p>{error || "正在读取…"}</p>}
        {settings && (
          <fieldset disabled={busy}>
            {error && <p role="alert">{error}</p>}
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
                  name: form.get("library-title"),
                  language: form.get("language"),
                  kind: form.get("kind"),
                  roots,
                });
              }}
            >
              <div className="shelfEdit">
                <aside>
                  <LibraryArtwork lib={lib} preview={cover} />
                  <FileInput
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
                </aside>
                <div>
                  <div className="shelfFields">
                    <TextInput
                      label="库名称"
                      required
                      autoComplete="off"
                      name="library-title"
                      defaultValue={settings.name}
                    />
                    <Select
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
                    <Select
                      data={languageOptions(settings.language)}

                      label="元数据语言"
                      name="language"
                      required
                      defaultValue={settings.language}
                    />
                  </div>
                  <div className="shelfFolders">
                    <DirectoryPicker value={roots} onChange={setRoots} />
                  </div>
                  <Link to="/catalog" search={{ library: lib.id, files: "1" }}>
                    库内文件与扫描规则
                  </Link>
                </div>
              </div>
              <Group justify="space-between" className="shelfActions">
                <Button
                  type="button"
                  className="removeLibrary"
                  color="red"
                  variant="subtle"
                  title="仅移除本库配置，保留磁盘文件"
                  onClick={() => {
                    if (
                      confirm(
                        "移除媒体库「" + settings.name + "」？此操作会停用整个库，保留磁盘文件。",
                      )
                    )
                      void save("remove", { confirm: settings.name });
                  }}
                >
                  移除媒体库
                </Button>
                <Button type="submit">保存媒体库设置</Button>
              </Group>
            </form>
          </fieldset>
        )}
      </section>
    </>
  );
}
