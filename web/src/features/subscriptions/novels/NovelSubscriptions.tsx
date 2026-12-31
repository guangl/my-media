import { useState } from "react";
import { Button, Checkbox, Group, Menu, Modal, Paper, Stack, Text, TextInput } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { ArrowLeft, Download, Plus } from "lucide-react";
import { subscriptionRequest } from "../../../api/client";
import { Notice } from "../../ui/Notice";
import { exportText, status } from "./model";
import type { Book, Edition } from "./model";

const initial = { name: "", link: "", links: "", body: "", reverse: false };
const example = {
  ...initial,
  name: "紅樓夢",
  link: "https://www.gutenberg.org/cache/epub/24264/pg24264.txt",
};

function save(book: Edition) {
  const { name, text } = exportText(book);
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([text], { type: "text/plain;charset=utf-8" }));
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
}

export function NovelSubscriptions({ close }: { close: () => void }) {
  const [open, setOpen] = useState(false);
  const [input, setInput] = useState(initial);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const query = useQuery({
    queryKey: ["novelSubscriptions"],
    queryFn: async () =>
      (await subscriptionRequest<{ books: Book[] }>("novels", { op: "list" })).books,
    refetchInterval: (q) =>
      q.state.data?.some(
        (b) => b.enabled && !b.finished && (b.checking || b.next * 1000 < Date.now() + 5000),
      )
        ? 2000
        : 20000,
  });
  async function run(op: string, book?: Book) {
    if (
      op === "remove" &&
      !window.confirm(
        "取消《" + book?.title + "》的订阅并删除服务器上的章节？已下载的本地文件会保留。",
      )
    )
      return;
    setBusy(true);
    setError("");
    try {
      if (op === "download") {
        save(await subscriptionRequest<Edition>("novels", { op, key: book?.id }));
      } else {
        await subscriptionRequest("novels", book ? { op, key: book.id } : { op, ...input });
        setOpen(false);
        setInput(initial);
        await query.refetch();
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <main>
      <Stack>
        <Group justify="space-between">
          <Button variant="subtle" onClick={close} leftSection={<ArrowLeft size={16} />}>
            返回订阅
          </Button>
          <Button
            disabled={busy}
            onClick={() => {
              setError("");
              setOpen(true);
            }}
            leftSection={<Plus size={16} />}
          >
            订阅小说
          </Button>
        </Group>
        <div>
          <h1>小说订阅</h1>
          <Text c="dimmed" size="sm">
            自动补齐书源已有章节，每 30 分钟检查更新。可随时下载已保存的章节。
          </Text>
        </div>
        {!open && error && <Notice kind="error">{error}</Notice>}
        {query.error && (
          <Notice kind="error" action={{ label: "重试", onClick: () => void query.refetch() }}>
            {query.error.message}
          </Notice>
        )}
        {query.isPending && <Text>正在加载订阅…</Text>}
        {query.data?.length === 0 && (
          <Paper withBorder p="xl" radius="md">
            <Stack align="center">
              <Text fw={600}>还没有订阅小说</Text>
              <Text size="sm" c="dimmed">
                添加在线目录、TXT 或 RSS / Atom 链接，或从示例开始。
              </Text>
              <Button
                variant="light"
                onClick={() => {
                  setInput(example);
                  setOpen(true);
                }}
              >
                试用《紅樓夢》书源
              </Button>
            </Stack>
          </Paper>
        )}
        {query.data?.map((book) => {
          const active = book.enabled && !book.finished;
          return (
            <Paper key={book.id} withBorder radius="md" p="lg" style={{ overflowWrap: "anywhere" }}>
              <Stack gap="xs">
                <Group justify="space-between">
                  <Text fw={650} size="lg">
                    {book.title}
                  </Text>
                  <Text size="sm" c={active && !book.error ? "teal" : "dimmed"}>
                    {status(book)} · {book.count} 章
                  </Text>
                </Group>
                {book.latest && <Text size="sm">最新收录 · {book.latest}</Text>}
                <Text c="dimmed" size="sm">
                  {new URL(book.url).host}
                  {active &&
                    book.checked > 0 &&
                    !book.checking &&
                    " · 下次检查 " + new Date(book.next * 1000).toLocaleString()}
                </Text>
                {book.error && <Notice kind="warning">{book.error}</Notice>}
                <Group gap="xs" mt="xs">
                  <Button
                    variant="light"
                    disabled={!book.count || busy}
                    onClick={() => void run("download", book)}
                    leftSection={<Download size={16} />}
                  >
                    下载 TXT
                  </Button>
                  <Button
                    variant="default"
                    disabled={busy || (active && book.checking)}
                    onClick={() => void run(active ? "refresh" : "resume", book)}
                  >
                    {active ? "立即检查" : "恢复追更"}
                  </Button>
                  <Menu position="bottom-end">
                    <Menu.Target>
                      <Button variant="default" disabled={busy}>
                        管理
                      </Button>
                    </Menu.Target>
                    <Menu.Dropdown>
                      {active && (
                        <Menu.Item onClick={() => void run("pause", book)}>暂停追更</Menu.Item>
                      )}
                      {!book.finished && (
                        <Menu.Item onClick={() => void run("finish", book)}>标记完结</Menu.Item>
                      )}
                      <Menu.Item color="red" onClick={() => void run("remove", book)}>
                        取消订阅
                      </Menu.Item>
                    </Menu.Dropdown>
                  </Menu>
                </Group>
              </Stack>
            </Paper>
          );
        })}
      </Stack>
      <Modal
        opened={open}
        title="订阅小说"
        onClose={() => {
          if (!busy) {
            setOpen(false);
            setError("");
          }
        }}
      >
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void run("subscribe");
          }}
        >
          <Stack>
            <TextInput
              required
              label="书名"
              value={input.name}
              onChange={(e) => setInput({ ...input, name: e.target.value })}
            />
            <TextInput
              required
              type="url"
              label="在线书源"
              placeholder="https://"
              description="填写服务器允许的目录、TXT 或订阅源网址。仅支持无需登录的中文正文。"
              value={input.link}
              onChange={(e) => setInput({ ...input, link: e.target.value })}
            />
            <Button variant="subtle" size="xs" onClick={() => setInput(example)}>
              填入《紅樓夢》示例
            </Button>
            <details>
              <summary>自定义解析规则</summary>
              <Stack mt="md">
                <TextInput
                  label="目录链接 CSS 选择器"
                  placeholder="#list a"
                  value={input.links}
                  onChange={(e) => setInput({ ...input, links: e.target.value })}
                />
                <TextInput
                  label="正文 CSS 选择器"
                  placeholder="#content"
                  value={input.body}
                  onChange={(e) => setInput({ ...input, body: e.target.value })}
                />
                <Checkbox
                  label="反转章节顺序"
                  description="默认目录从旧到新，RSS / Atom 从新到旧。"
                  checked={input.reverse}
                  onChange={(e) => setInput({ ...input, reverse: e.target.checked })}
                />
              </Stack>
            </details>
            {open && error && <Notice kind="error">{error}</Notice>}
            <Button
              type="submit"
              loading={busy}
              disabled={!input.name.trim() || !input.link.trim()}
            >
              开始订阅
            </Button>
          </Stack>
        </form>
      </Modal>
    </main>
  );
}
