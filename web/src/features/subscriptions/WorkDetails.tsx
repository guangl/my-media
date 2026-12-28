import { useEffect, useState } from "react";
import { Button, Group, Modal, Stack, Text } from "@mantine/core";
import { subscriptionRequest } from "../../api/client";
import { Notice } from "../ui/Notice";
import { displaySummary } from "./model";
import type { Details, Show } from "./model";

export function WorkDetails({ details, heading }: { details: Details; heading?: string }) {
  const summary = displaySummary(details.summary);
  const poster = heading === undefined && details.poster;
  return (
    <Stack gap="xs">
      {poster && /^\/images\/posters\/[a-f0-9]{64}-[\w-]+\.webp$/.test(poster) && (
        <img
          style={{ maxHeight: 260, maxWidth: "100%", objectFit: "contain", alignSelf: "center" }}
          alt="作品封面"
          src={poster}
        />
      )}
      {details.title && details.title !== heading && (
        <Text fw={600} c="var(--ink)">
          {details.title}
        </Text>
      )}
      {details.date && <Text size="sm">发行日期　{details.date}</Text>}
      {details.actors && <Text size="sm">演员　{details.actors}</Text>}
      {details.directors && <Text size="sm">导演　{details.directors}</Text>}
      {details.genres && <Text size="sm">类型　{details.genres}</Text>}
      {(summary || heading === undefined) && (
        <Text size="sm" style={{ whiteSpace: "pre-line" }}>
          {summary || "来源暂未提供简介"}
        </Text>
      )}
    </Stack>
  );
}

export function ConfirmWork({
  show,
  confirm,
  subscribeAll,
  savedSeasons = [],
  close,
}: {
  show: Show;
  confirm?: () => void;
  subscribeAll?: (seasons: number[]) => void;
  savedSeasons?: (number | undefined)[];
  close: () => void;
}) {
  const [seasons, setSeasons] = useState<number[]>([]);
  const complete = seasons.every((n) => savedSeasons.includes(n));
  const loadSeasons = !!subscribeAll;
  useEffect(() => {
    if (!loadSeasons || !show.ref) return;
    let current = true;
    void subscriptionRequest<{ seasons: number[] }>("seasons", { ref: show.ref }).then(
      (value) => {
        if (current) setSeasons(value.seasons);
      },
      () => {
        if (current) setSeasons([]);
      },
    );
    return () => {
      current = false;
    };
  }, [show.ref, loadSeasons]);
  const [details, setDetails] = useState<Details | null>();
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let current = true;
    const { kind, ref, bgm, season, releaseDate } = show;
    void subscriptionRequest<Details | null>("details", {
      kind,
      ref,
      bgm,
      season,
      releaseDate,
    }).then(
      (value) => {
        if (current) setDetails(value);
      },
      () => {
        if (current) setDetails(null);
      },
    );
    return () => {
      current = false;
    };
  }, [show, attempt]);
  return (
    <Modal opened centered title={confirm ? "核对订阅作品" : "作品资料"} onClose={close} size="lg">
      <Stack gap="md">
        <Text fw={600}>
          {show.title}
          {show.kind === "series" && " · 第 " + show.season + " 季"}
        </Text>
        {details === undefined ? (
          <Text role="status">正在获取作品资料…</Text>
        ) : details ? (
          <WorkDetails details={details} />
        ) : (
          <Notice
            kind="warning"
            action={{
              label: "重新获取",
              onClick: () => {
                setDetails(undefined);
                retry(attempt + 1);
              },
            }}
          >
            身份未核实。来源未返回可确认的作品资料，请核对编号或稍后重试。
          </Notice>
        )}
        <Group justify="end">
          <Button variant="default" onClick={close}>
            {confirm ? "取消" : "关闭资料"}
          </Button>
          {confirm && (
            <Button
              disabled={!details}
              onClick={() => {
                close();
                confirm();
              }}
            >
              {seasons.length > 1 ? "订阅第 " + show.season + " 季" : "确认订阅"}
            </Button>
          )}
          {subscribeAll && seasons.length > 1 && (
            <Button
              disabled={!details || complete}
              onClick={() => {
                close();
                subscribeAll(seasons);
              }}
            >
              {complete ? "已订阅全部 " : "订阅全部 "}
              {seasons.length} 季
            </Button>
          )}
        </Group>
      </Stack>
    </Modal>
  );
}
