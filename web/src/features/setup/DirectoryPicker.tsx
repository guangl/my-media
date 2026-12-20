import { Button, Checkbox, Group, Modal, Stack } from "@mantine/core";
import { ArrowUp, ChevronRight, Folder, FolderOpen, X } from "lucide-react";
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";

type Listing = { path: string; parent: string | null; children: string[] };
export function DirectoryPicker({
  value,
  onChange,
}: {
  value: string[];
  onChange: (paths: string[]) => void;
}) {
  const [draft, setDraft] = useState<string[]>();
  const [path, open] = useState("");
  const listing = useQuery({
    queryKey: ["directories", path],
    enabled: !!draft,
    staleTime: 0,
    retry: false,
    queryFn: async ({ signal }): Promise<Listing> => {
      const res = await fetch(
        "/manage/directories" + (path ? "?path=" + encodeURIComponent(path) : ""),
        { signal, cache: "no-store" },
      );
      if (!res.ok) throw new Error();
      return res.json();
    },
  });
  const dir = listing.data;
  function choice(full: string, label: string) {
    const checked = draft?.includes(full);
    const conflict = draft?.some((p) => full.startsWith(p + "/") || p.startsWith(full + "/"));
    return (
      <Checkbox
        aria-label={"选择 " + label}
        checked={!!checked}
        disabled={!checked && (conflict || draft?.length === 32)}
        onChange={() =>
          setDraft(checked ? draft?.filter((p) => p !== full) : [...(draft ?? []), full])
        }
      />
    );
  }
  return (
    <Stack gap="xs">
      <Group justify="space-between">
        <strong>媒体目录</strong>
        <Button
          type="button"
          variant="light"
          leftSection={<FolderOpen size={18} />}
          onClick={() => {
            open("");
            setDraft(value);
          }}
        >
          选择目录
        </Button>
      </Group>
      {value.map((p) => (
        <div key={p} className="folderRow">
          <Folder size={18} />
          <span>{p}</span>
          <Button
            type="button"
            variant="subtle"
            aria-label={"移除 " + p}
            onClick={() => onChange(value.filter((x) => x !== p))}
          >
            <X size={16} />
          </Button>
        </div>
      ))}
      <p>可多选。目录必须可读写，扫描只读取文件。系统会从可用的资料库按字段补全信息。</p>
      <Modal
        opened={!!draft}
        onClose={() => setDraft(undefined)}
        title="选择服务器目录"
        centered
        size="lg"
      >
        <Stack gap="sm">
          <Group justify="space-between">
            <Button
              variant="subtle"
              disabled={!path}
              onClick={() => open(dir?.parent ?? "")}
              leftSection={<ArrowUp size={16} />}
            >
              {dir ? "上一级" : "返回根目录"}
            </Button>
            <span>已选 {draft?.length} / 32</span>
          </Group>
          {listing.isError ? (
            <p role="alert">无法读取 {path || "媒体根目录"}，请检查挂载和读取权限。</p>
          ) : !dir ? (
            <p>正在读取目录…</p>
          ) : (
            <>
              <div className="folderRow">
                {choice(dir.path, "当前目录")}
                <span>{dir.path}</span>
              </div>
              <div className="folderList" key={dir.path}>
                {dir.children.map((name) => {
                  const full = dir.path.replace(/\/$/, "") + "/" + name;
                  return (
                    <div className="folderRow" key={name}>
                      {choice(full, name)}
                      <button type="button" onClick={() => open(full)}>
                        <Folder size={18} />
                        <span>{name}</span>
                        <ChevronRight size={16} />
                      </button>
                    </div>
                  );
                })}
                {!dir.children.length && <p>没有子目录，可勾选当前目录。</p>}
              </div>
            </>
          )}
          <Group justify="flex-end">
            <Button variant="subtle" onClick={() => setDraft(undefined)}>
              取消
            </Button>
            <Button
              onClick={() => {
                onChange(draft ?? []);
                setDraft(undefined);
              }}
            >
              确认选择
            </Button>
          </Group>
        </Stack>
      </Modal>
    </Stack>
  );
}
