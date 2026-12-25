import { Button, TextInput, PasswordInput, Group, Stack } from "@mantine/core";
import { useForm } from "@mantine/form";
import { z } from "zod";
import { useRef, useState } from "react";
import { api } from "../../api/client";
import { message } from "../common/message";

const required = z.string().trim().min(1, "请填写此项");
export function Connection({ managed, refresh }: { managed: boolean; refresh: () => void }) {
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
