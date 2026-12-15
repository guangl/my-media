import { useRef, useState } from "react";
import { Button, Drawer, Group } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";

type File = {
  id: string;
  path: string;
  inode: string;
  links: number | null;
  bytes: string;
  problem: string;
  warnings?: string[];
  info?: {
    resolution?: string;
    duration?: number;
    video?: string;
    audio?: string[];
    chinese?: string;
    sidecar?: string;
  };
};
type Report = {
  pending: number;
  total: number;
  groups: { kind: string; label: string; files: File[] }[];
};

export function Duplicates({ id }: { id: string }) {
  const [opened, open] = useState(false);
  const [offset, page] = useState(0);
  const [busy, mark] = useState(false);
  const [error, warn] = useState("");
  const stop = useRef(false);
  const base = "/manage/duplicates/" + id;
  const query = useQuery({
    queryKey: ["duplicates", id, offset],
    enabled: opened,
    queryFn: async ({ signal }): Promise<Report> => {
      const r = await fetch(base + "?offset=" + offset, { signal });
      if (!r.ok) throw new Error();
      return r.json();
    },
  });
  async function next() {
    stop.current = false;
    mark(true);
    warn("");
    try {
      while (!stop.current) {
        const r = await fetch(base, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: "{}",
        });
        if (!r.ok) throw new Error(await r.text());
        if ((await r.json()).done) break;
        await query.refetch();
      }
    } catch (e) {
      warn(String(e));
    } finally {
      mark(false);
      void query.refetch();
    }
  }
  const data = query.data;
  return (
    <>
      <Button
        variant="default"
        onClick={() => {
          page(0);
          open(true);
        }}
      >
        文件查重
      </Button>
      <Drawer
        position="right"
        title="文件查重"
        size="lg"
        opened={opened}
        onClose={() => {
          stop.current = true;
          open(false);
        }}
      >
        <div className="inventory">
          <p>
            按最近一次扫描的文件版本核对。全片读取会占用磁盘带宽，关闭面板后将在当前文件完成时暂停。不会自动删除。
          </p>
          <p>轨道按编码、语言和标题比较，不能确认内容是否相同。删除前请核对外挂文件与不同剪辑。</p>
          {(query.isError || error) && <p role="alert">{error || "无法读取查重结果"}</p>}
          {data && (
            <>
              <Group justify="space-between">
                <b>
                  待校验 {data.pending} 个 · 候选 {data.total} 组
                </b>
                {busy ? (
                  <Button
                    onClick={() => {
                      stop.current = true;
                    }}
                  >
                    暂停校验
                  </Button>
                ) : (
                  <Button disabled={!data.pending} onClick={() => void next()}>
                    校验完整文件
                  </Button>
                )}
              </Group>
              {data.groups.map((g) => (
                <article key={g.kind + g.files[0].id}>
                  <strong>
                    {g.kind === "exact" ? "完整哈希相同" : "同作品或同集候选，需人工确认"}
                  </strong>
                  <p>{g.label}</p>
                  {g.files.map((f) => (
                    <div key={f.id}>
                      <p>{f.path}</p>
                      <small>
                        {Number(f.bytes).toLocaleString()} 字节 · {f.info?.resolution ?? "未知画质"}{" "}
                        · {f.info?.video ?? "未知编码"} · 音轨 {f.info?.audio?.join("、") || "未知"}{" "}
                        · {Math.round(f.info?.duration ?? 0) || "未知"} 秒
                        {f.info?.chinese === "yes" && " · 内封中文"}
                        {f.info?.sidecar === "yes" && " · 外挂字幕"}
                        {f.links && f.links > 1
                          ? " · 硬链接 " + f.links + " 个 (" + f.inode + ")"
                          : ""}
                      </small>
                      {f.warnings?.map((warning) => (
                        <p key={warning} className="warn">
                          {warning}
                        </p>
                      ))}
                      {f.problem && <p className="warn">{f.problem}</p>}
                    </div>
                  ))}
                </article>
              ))}
              <Group mt="md">
                <Button disabled={!offset || busy} onClick={() => page(offset - 30)}>
                  上一组结果
                </Button>
                <Button
                  disabled={offset + 30 >= data.total || busy}
                  onClick={() => page(offset + 30)}
                >
                  下一组结果
                </Button>
              </Group>
            </>
          )}
        </div>
      </Drawer>
    </>
  );
}
