import { UpgradeButton } from "../quality/UpgradeButton";
import { VersionComparison } from "../versions/VersionComparison";
import { mediaFacts } from "./mediaFacts";
import type { ChangeOptions } from "./catalogChanges";
import type { ActionFeedback } from "../ui/Notice";
import { ActionNotice, Notice } from "../ui/Notice";
import { info } from "../libraries/fields";
import { ChevronDown } from "lucide-react";
import { CopyButton, Menu, Modal, Tabs, Button, Group } from "@mantine/core";
import { usesNumberedJacket } from "./CatalogRows";
import { localOnly } from "../libraries/options";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { Editor } from "./Editor";
import { MediaSummary } from "./MediaSummary";
import "./details.css";

type Props = {
  lib: Library;
  item: CatalogItem;
  selection: CatalogItem[];
  notice?: ActionFeedback;
  busy: boolean;
  opened: boolean;
  changed: boolean;
  onClose: () => void;
  onEdit: (item: CatalogItem) => void;
  act: (action: string, extra?: ChangeOptions) => Promise<void>;
};

export function CatalogDialog({
  lib,
  item,
  selection,
  notice,
  busy,
  opened,
  changed,
  onClose,
  onEdit,
  act,
}: Props) {
  const local = localOnly(lib.kind);
  const single = selection.length === 1;
  const standalone = single && (!item.episode || usesNumberedJacket(item));
  return (
    <Modal
      centered
      size="min(1160px, 92vw)"
      closeOnEscape={false}
      closeOnClickOutside
      radius="lg"
      padding="xl"
      classNames={{ content: "mediaDialog" }}
      overlayProps={{ backgroundOpacity: 0.45, blur: 4 }}
      opened={opened}
      onClose={onClose}
      title={
        selection.length > 1 ? (
          "批量匹配 · 已选 " + selection.length + " 项"
        ) : standalone ? (
          <span className="episodeHeading" data-autofocus tabIndex={-1}>
            <small>{lib.name}</small>
            <span>
              {usesNumberedJacket(item)
                ? item.externalId || item.path.split("/").pop()
                : item.title}
            </span>
          </span>
        ) : item.episode ? (
          <span className="episodeHeading" data-autofocus tabIndex={-1}>
            <small>{item.series || item.title}</small>
            <span>
              S{(item.season || "1").padStart(2, "0")} E{item.episode.padStart(2, "0")}
              {" · "}
              {info(item, "episodeTitle") || "第 " + item.episode + " 集"}
            </span>
          </span>
        ) : (
          item.title
        )
      }
      closeButtonProps={{ "aria-label": "关闭" }}
    >
      <fieldset disabled={busy}>
        <div className="edit">
          <ActionNotice result={notice} />
          {single && ["queued", "running"].includes(item.state) && <Notice>正在更新资料…</Notice>}
          {single && item.refreshFailed && item.reason && (
            <Notice kind="error">{item.reason}</Notice>
          )}
          <Tabs
            key={JSON.stringify(selection.map((s) => s.id))}
            onChange={(tab) => {
              if (tab === "edit" && single && changed) onEdit(item);
            }}
            defaultValue={single ? "overview" : "match"}
          >
            {single && (
              <Tabs.List aria-label="媒体详情">
                <Tabs.Tab value="overview">概览</Tabs.Tab>
                {!local && <Tabs.Tab value="match">匹配</Tabs.Tab>}
                {single && <Tabs.Tab value="edit">资料</Tabs.Tab>}
                {single && <Tabs.Tab value="file">文件</Tabs.Tab>}
              </Tabs.List>
            )}
            {single && (
              <Tabs.Panel value="overview" className="mediaOverview">
                <MediaSummary item={item} lib={lib} local={local} standalone={standalone} />
                <Group className="mediaActions" gap="xs">
                  {["movie", "series", "anime", "documentary"].includes(lib.kind) &&
                    ["tmdb", "tvmaze", "wikidata", "bangumi", "av"].includes(item.provider) &&
                    item.playable && <UpgradeButton key={item.id} itemId={item.id} />}
                  {!local && (
                    <>
                      <Button onClick={() => act("refresh")}>
                        {standalone ? "刷新影片资料" : "刷新本集资料"}
                      </Button>
                      {single && !standalone && item.series && item.season && (
                        <Menu position="bottom-start">
                          <Menu.Target>
                            <Button variant="default" rightSection={<ChevronDown size={15} />}>
                              批量刷新资料
                            </Button>
                          </Menu.Target>
                          <Menu.Dropdown>
                            {item.season && (
                              <Menu.Item onClick={() => act("refresh", { scope: "season" })}>
                                刷新本季资料
                              </Menu.Item>
                            )}
                            <Menu.Item onClick={() => act("refresh", { scope: "series" })}>
                              刷新全部季资料
                            </Menu.Item>
                          </Menu.Dropdown>
                        </Menu>
                      )}
                    </>
                  )}
                  <Button variant="light" onClick={() => act("recheck")}>
                    重新读取文件信息
                  </Button>
                </Group>
              </Tabs.Panel>
            )}
            {single && (
              <Tabs.Panel value="file">
                <Group justify="space-between">
                  <strong>{item.path.split("/").pop()}</strong>
                  <CopyButton value={item.path}>
                    {({ copied, copy }) => (
                      <Button size="xs" variant="subtle" onClick={copy}>
                        {copied ? "已复制" : "复制路径"}
                      </Button>
                    )}
                  </CopyButton>
                </Group>
                <p className="filePath">{item.path}</p>
                <dl className="fileFacts">
                  {mediaFacts(item).map(([label, value]) => (
                    <div key={label}>
                      <dt>{label}</dt>
                      <dd>{value}</dd>
                    </div>
                  ))}
                  {item.nextRefresh && (
                    <div>
                      <dt>下次资料刷新</dt>
                      <dd>{new Date(item.nextRefresh).toLocaleString("zh-CN")}</dd>
                    </div>
                  )}
                </dl>
                {!local && <VersionComparison library={lib.id} item={item} />}
              </Tabs.Panel>
            )}
            <Editor
              key={selection[0].revision}
              item={selection[0]}
              single={selection.length === 1}
              lib={lib}
              act={act}
            />
          </Tabs>
        </div>
      </fieldset>
    </Modal>
  );
}
