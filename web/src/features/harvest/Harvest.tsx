import { useState } from "react";
import { Button, Drawer, Group, Select, Stack, TextInput } from "@mantine/core";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { providers } from "../libraries/options";
import { call } from "./model";
import type { Job } from "./model";
import { HarvestDraft, useHarvestDraft } from "./HarvestDraft";
import { HarvestHistory, useHarvestHistory } from "./HarvestHistory";
import { HarvestDetail, useHarvestDetail } from "./HarvestDetail";
import { useHarvestExport } from "./useHarvestExport";
import { useHarvestActions } from "./actions";
import { Notice } from "../ui/Notice";
import { PresetGroup } from "../ui/ChoiceGroup";
import "./harvest.css";

type Props = { lib: Library; selection: CatalogItem[]; done: () => void };
export function Harvest(props: Props) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button variant="light" onClick={() => setOpen(true)}>
        元数据采集
      </Button>
      <Drawer
        opened={open}
        onClose={() => setOpen(false)}
        title={"元数据采集 · " + props.lib.name}
        size="min(850px, 100vw)"
        padding="lg"
      >
        {open && <HarvestDesk {...props} />}
      </Drawer>
    </>
  );
}

export function HarvestDesk({ lib, selection, done }: Props) {
  const [tab, setTab] = useState("新增采集");
  const { busy, notice, setNotice, run } = useHarvestActions();
  const [provider, setProvider] = useState("tmdb");
  const [external, setExternal] = useState("");
  const draft = useHarvestDraft(lib);
  const list = useHarvestHistory(lib.id, tab === "批次与历史");
  const detail = useHarvestDetail(lib.id);
  const { rows, jobs, checked, setChecked } = list;
  const { opened, setCurrent } = detail;
  const { exports, exportIds, exportOptions } = useHarvestExport(lib.id);
  const current = rows.find((job) => job.id === opened?.id) ?? opened;
  function history(id = "") {
    setTab("批次与历史");
    list.reset(id);
    setCurrent(undefined);
  }
  async function open(job: Job) {
    setProvider(job.request.provider || "tmdb");
    setExternal("");
    await detail.open(job);
  }
  async function change(action: string, args: object) {
    const result = await call<{ count: number }>(lib.id, action, args);
    setNotice(
      result.count ? "已更新 " + result.count + " 条" : "没有符合条件的条目",
      result.count ? "success" : "info",
    );
    setCurrent(undefined);
    setChecked([]);
    await jobs.refetch();
    if (action === "apply") done();
  }
  const correction = (p: string, id: string) =>
    change("correct", {
      id: current?.id,
      ids: current ? [] : checked.map((j) => j.id),
      provider: p,
      external: id,
    });
  const corrections = (
    <Group align="end">
      <Select
        label="指定来源"
        data={providers.slice(1)}
        value={provider}
        onChange={(next) => setProvider(next ?? "")}
      />
      <TextInput label="外部 ID" value={external} onChange={(e) => setExternal(e.target.value)} />
      <Button
        disabled={!external || busy}
        onClick={() => run(() => correction(provider, external))}
      >
        确认纠正
      </Button>
    </Group>
  );
  const actions = { run, busy, change, exportIds, corrections, exports };
  return (
    <Stack className="harvest" gap="md">
      <PresetGroup
        label="采集页面"
        options={["新增采集", "批次与历史"].map((label) => ({ label, value: label }))}
        value={tab}
        onChange={(t) => {
          setNotice("");
          if (t === "新增采集") setTab(t);
          else history();
        }}
      />
      {notice && <Notice kind={notice.kind}>{notice.text}</Notice>}
      {tab === "新增采集" ? (
        <HarvestDraft
          lib={lib}
          selection={selection}
          draft={draft}
          exports={exports}
          exportOptions={exportOptions}
          history={history}
          run={run}
          busy={busy}
          setNotice={setNotice}
        />
      ) : current ? (
        <HarvestDetail
          {...actions}
          lib={lib}
          selection={selection}
          current={current}
          detail={detail}
          languages={draft.languages}
          setNotice={setNotice}
          correction={correction}
        />
      ) : (
        <HarvestHistory {...actions} list={list} history={history} open={open} />
      )}
    </Stack>
  );
}
