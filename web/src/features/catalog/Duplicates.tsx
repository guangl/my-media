import { useRef, useState } from "react";
import { Button, Drawer, Group, Checkbox, Badge, NativeSelect } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";

import { FileActions } from "./FileActions";
import { describeTrack, edition, recommendation, extraTrack } from "./duplicateQuality";
import type { Candidate } from "./duplicateQuality";
import type { Library } from "../../gen/mymedia/v1/system_pb";

type Report = {
  pending: number;
  samples: number;
  failed: number;
  ignored: { series: string; year: string }[];
  total: number;
  groups: { kind: string; label: string; files: (Candidate & { warnings?: string[] })[] }[];
};

export function Duplicates({ lib, done }: { lib: Library; done: () => void }) {
  const id = lib.id;
  const [nested, setNested] = useState(false);
  const [completed, finish] = useState(false);
  const [source, setSource] = useState("");
  const [stream, setStream] = useState("0");
  const [checked, select] = useState<Candidate[]>([]);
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
  async function next(action: object = {}) {
    select([]);
    stop.current = false;
    mark(true);
    warn("");
    try {
      let refreshed = Date.now();
      while (!stop.current) {
        const r = await fetch(base, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(action),
        });
        if (!r.ok) throw new Error(await r.text());
        if ((await r.json()).done) {
          page(0);
          break;
        }
        if (Date.now() - refreshed > 1500) {
          await query.refetch();
          refreshed = Date.now();
        }
      }
    } catch (e) {
      warn(String(e));
    } finally {
      mark(false);
      void query.refetch();
    }
  }
  function onOpenChange(value: boolean) {
    setNested(value);
    if (!value && completed) {
      select([]);
      finish(false);
      void query.refetch();
    }
  }
  function applied() {
    finish(true);
    done();
  }
  const data = query.data;
  const from = checked.find((f) => f.id === source) ?? checked[0];
  const to = checked.find((f) => f.id !== from?.id);
  return (
    <>
      <Button
        variant="default"
        onClick={() => {
          select([]);
          page(0);
          open(true);
        }}
      >
        文件查重
      </Button>
      <Drawer
        position="right"
        title="文件查重"
        closeOnEscape={!nested}
        trapFocus={!nested}
        size="xl"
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
                  <Group>
                    <Button
                      variant="light"
                      disabled={!data.samples}
                      onClick={() => void next({ sample: true })}
                    >
                      比对音视频指纹（{data.samples}）
                    </Button>
                    <Button disabled={!data.pending} onClick={() => void next()}>
                      校验完整文件
                    </Button>
                  </Group>
                )}
              </Group>
              <p>
                指纹仅抽查时长至少 30
                秒的文件。请核对剪辑差异、独有音轨及字幕。建议依次比较完整性、分辨率、HDR、中文覆盖、音轨质量与同编码码率。独有标记按轨道描述比对，请试听核实。
                {data.failed > 0 && "取样失败 " + data.failed + " 个。"}
              </p>
              {data.ignored.length > 0 && (
                <details>
                  <summary>已忽略 {data.ignored.length} 部作品</summary>
                  {data.ignored.map((w) => (
                    <Button
                      key={JSON.stringify(w)}
                      variant="subtle"
                      disabled={busy}
                      onClick={() => void next({ ...w, ignore: false })}
                    >
                      恢复 {w.series} {w.year}
                    </Button>
                  ))}
                </details>
              )}
              {checked.length === 2 && to && (
                <details>
                  <summary>在两个版本之间保留音轨或字幕</summary>
                  <NativeSelect
                    label="提取来源"
                    value={from.id}
                    onChange={(e) => {
                      setSource(e.currentTarget.value);
                      setStream("0");
                    }}
                    data={checked.map((f) => ({ value: f.id, label: f.path }))}
                  />
                  <p>外挂关联到 {to.path}</p>
                  {from.info?.tracks?.length ? (
                    <>
                      <NativeSelect
                        label="要保留的轨道"
                        value={stream}
                        onChange={(e) => setStream(e.currentTarget.value)}
                        data={from.info.tracks.map((t, i) => ({
                          value: String(i),
                          label:
                            i +
                            1 +
                            " · " +
                            describeTrack(t) +
                            (extraTrack(from, i, [to]) ? "（目标版没有）" : ""),
                        }))}
                      />
                      <FileActions
                        key={from.id + to.id + stream}
                        lib={lib}
                        selection={[from, to]}
                        stream={Number(stream)}
                        onOpenChange={onOpenChange}
                        done={applied}
                      />
                    </>
                  ) : (
                    <p>没有轨道信息，旧条目请先重新检测。</p>
                  )}
                </details>
              )}
              {checked.length > 0 && (
                <Group>
                  <b>已勾选 {checked.length} 个文件</b>
                  <FileActions
                    cleanup
                    lib={lib}
                    selection={checked}
                    onOpenChange={onOpenChange}
                    done={applied}
                  />
                </Group>
              )}
              {data.groups.map((g) => {
                const keep = g.kind === "exact" ? undefined : recommendation(g.files);
                return (
                  <article key={g.kind + g.files[0].id + g.files[1].id}>
                    <strong>
                      {g.kind === "exact"
                        ? "完整哈希相同"
                        : g.kind === "sample"
                          ? "三段指纹相似，需人工确认"
                          : "同作品或同集候选，需人工确认"}
                    </strong>
                    <p>{g.label}</p>
                    {g.files.map((f) => (
                      <div key={f.id}>
                        <Checkbox
                          mt="md"
                          disabled={busy}
                          label={f.path}
                          checked={checked.some((item) => item.id === f.id)}
                          onChange={(e) => {
                            setStream("0");
                            select(
                              e.currentTarget.checked
                                ? [...checked, f]
                                : checked.filter((item) => item.id !== f.id),
                            );
                          }}
                        />
                        {keep?.id === f.id && <Badge color="teal">建议保留 · {keep.reason}</Badge>}
                        {edition(f.path) && <Badge color="orange">{edition(f.path)}</Badge>}
                        {f.series && (
                          <Button
                            size="compact-xs"
                            variant="subtle"
                            disabled={busy}
                            onClick={() =>
                              void next({ ignore: true, series: f.series, year: f.year })
                            }
                          >
                            忽略作品 · {f.series} {f.year}
                          </Button>
                        )}
                        <small>
                          {Number(f.bytes).toLocaleString()} 字节 ·{" "}
                          {f.allocated &&
                            "磁盘占用 " + Number(f.allocated).toLocaleString() + " 字节 · "}
                          {f.info?.resolution ?? "未知画质"} · {f.info?.video ?? "未知编码"} · 音轨{" "}
                          {f.info?.audio?.join("、") || "未知"} ·{" "}
                          {Math.round(f.info?.duration ?? 0) || "未知"} 秒
                          {f.info?.hdr === "yes" && " · HDR"}
                          {!!f.info?.duration &&
                            " · 平均 " +
                              ((Number(f.bytes) * 8) / f.info.duration / 1e6).toFixed(2) +
                              " Mbps"}
                          {f.info?.chinese === "yes" && " · 内封中文"}
                          {f.info?.sidecar === "yes" && " · 外挂字幕"}
                          {f.links && f.links > 1
                            ? " · 硬链接 " + f.links + " 个 (" + f.inode + ")"
                            : ""}
                        </small>
                        {f.info?.tracks?.map((track, i) => (
                          <div key={i}>
                            <small>{describeTrack(track)}</small>
                            {extraTrack(f, i, g.files) && (
                              <Badge color="orange" ml={6}>
                                本版独有
                              </Badge>
                            )}
                          </div>
                        ))}
                        {f.warnings?.map((warning) => (
                          <p key={warning} className="warn">
                            {warning}
                          </p>
                        ))}
                        {f.problem && <p className="warn">{f.problem}</p>}
                      </div>
                    ))}
                  </article>
                );
              })}
              <Group mt="md">
                <Button
                  disabled={!offset || busy}
                  onClick={() => {
                    select([]);
                    page(offset - 30);
                  }}
                >
                  上一组结果
                </Button>
                <Button
                  disabled={offset + 30 >= data.total || busy}
                  onClick={() => {
                    select([]);
                    page(offset + 30);
                  }}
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
