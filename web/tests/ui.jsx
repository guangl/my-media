import {
  Button,
  Group,
  localStorageColorSchemeManager,
  Select,
  Switch,
  TextInput,
} from "@mantine/core";
import {
  Captions,
  CheckSquare,
  ChevronsLeftRight,
  FilePenLine,
  LayoutGrid,
  List,
  MessageSquareText,
  Palette,
  RotateCcw,
  Search,
  SlidersHorizontal,
  Trash2,
} from "lucide-react";
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { AppProviders, createQueryClient } from "../src/AppProviders";
import { Appearance } from "../src/features/settings/Appearance";
import { ChoiceGroup, PresetGroup } from "../src/features/ui/ChoiceGroup";
import { MultiChoice } from "../src/features/ui/MultiChoice";
import { CheckboxGroup, RadioGroup } from "../src/features/ui/OptionGroup";
import { Pager } from "../src/features/ui/Pager";
import { Panel, SettingRow } from "../src/features/ui/Panel";
import { SectionLinks } from "../src/features/ui/SectionLinks";
import { CaptionExample, FilterExample, NoticeExample } from "./uiExamples";
import "../src/mantine.css";
import "../src/style.css";

const sections = [
  { id: "appearance", title: "外观", icon: Palette },
  { id: "numbers", title: "数值调节", icon: Captions },
  { id: "search", title: "搜索与筛选", icon: Search },
  { id: "pages", title: "分页", icon: ChevronsLeftRight },
  { id: "notices", title: "操作反馈", icon: MessageSquareText },
  { id: "options", title: "单选与多选", icon: CheckSquare },
  { id: "choices", title: "选择与开关", icon: SlidersHorizontal },
  { id: "form", title: "表单与操作", icon: FilePenLine },
];

const fields = [
  { value: "title", label: "片名" },
  { value: "year", label: "年份" },
  { value: "cast", label: "演职员" },
  { value: "poster", label: "海报" },
  { value: "summary", label: "简介" },
  { value: "rating", label: "评分" },
];

function Options() {
  const [quality, setQuality] = useState("auto");
  const [checked, setChecked] = useState(["title", "year", "poster"]);
  const [languages, setLanguages] = useState(["zh", "en"]);
  const [locked, setLocked] = useState(false);
  return (
    <Panel
      id="options"
      title="单选与多选"
      actions={
        <Switch
          label="禁用选择"
          labelPosition="left"
          checked={locked}
          onChange={(e) => setLocked(e.currentTarget.checked)}
        />
      }
    >
      <SettingRow title="播放画质" description="单选框">
        <RadioGroup
          label="播放画质"
          value={quality}
          onChange={setQuality}
          disabled={locked}
          options={[
            { value: "auto", label: "自动" },
            { value: "original", label: "原画" },
            { value: "data", label: "节省流量" },
          ]}
        />
      </SettingRow>
      <SettingRow title="导出内容" description="复选框 · 支持全选和部分选中">
        <CheckboxGroup
          label="导出内容"
          options={fields}
          value={checked}
          onChange={setChecked}
          selectAll
          disabled={locked}
          error={checked.length ? undefined : "请至少选择一项导出内容"}
        />
      </SettingRow>
      <SettingRow title="音轨语言" description="多选下拉框 · 可搜索">
        <MultiChoice
          label="音轨语言"
          options={[
            { value: "zh", label: "普通话" },
            { value: "yue", label: "粤语" },
            { value: "en", label: "英语" },
            { value: "ja", label: "日语" },
            { value: "ko", label: "韩语" },
            { value: "fr", label: "法语", disabled: true },
          ]}
          value={languages}
          onChange={setLanguages}
          disabled={locked}
          placeholder="搜索或选择语言"
        />
      </SettingRow>
    </Panel>
  );
}

function Choices() {
  const [view, setView] = useState("grid");
  const [watched, setWatched] = useState(true);
  return (
    <Panel id="choices" title="选择与开关">
      <SettingRow title="片库视图">
        <ChoiceGroup
          label="片库视图"
          value={view}
          onChange={setView}
          options={[
            { value: "grid", label: "海报墙", icon: LayoutGrid },
            { value: "list", label: "列表", icon: List },
          ]}
        />
      </SettingRow>
      <SettingRow title="排序方式">
        <Select
          aria-label="排序方式"
          defaultValue="最近添加"
          data={["最近添加", "上映日期", "片名"]}
        />
      </SettingRow>
      <SettingRow title="显示已看作品" description={watched ? "显示全部作品" : "仅显示未看作品"}>
        <Switch
          aria-label="显示已看作品"
          size="md"
          checked={watched}
          onChange={(event) => setWatched(event.currentTarget.checked)}
        />
      </SettingRow>
    </Panel>
  );
}

const presets = [
  { label: "仅片名", value: "月球来信" },
  { label: "片名与年份", value: "月球来信 (2025)" },
  { label: "添加画质", value: "月球来信 (2025) 4K" },
];

function FormExample() {
  const [saved, setSaved] = useState(null);
  const original = saved ?? presets[1].value;
  const [name, setName] = useState(original);
  const error = !name.trim() ? "请输入文件名" : name.includes("/") && "文件名中不能包含 /";
  return (
    <Panel id="form" title="表单与操作">
      <SettingRow title="命名预设" description="选择预设后，还可以直接编辑文件名。">
        <PresetGroup label="命名预设" options={presets} value={name} onChange={setName} />
      </SettingRow>
      <SettingRow title="文件名" description="清空输入框可查看校验提示。">
        <TextInput
          aria-label="文件名"
          placeholder="输入文件名"
          value={name}
          error={error}
          onChange={(event) => setName(event.currentTarget.value)}
        />
      </SettingRow>
      <SettingRow
        title="整理预览"
        description={
          <span role="status">
            {error ? "请先修正文件名" : name + ".mkv"}
            {saved === name && " · 已保存"}
          </span>
        }
      >
        <Group gap={8} justify="flex-end">
          <Button
            color="red"
            variant="subtle"
            leftSection={<Trash2 size={16} aria-hidden />}
            disabled={!name}
            onClick={() => setName("")}
          >
            清空
          </Button>
          <Button
            variant="default"
            leftSection={<RotateCcw size={16} aria-hidden />}
            disabled={name === original}
            onClick={() => setName(original)}
          >
            还原
          </Button>
          <Button disabled={!!error || name === saved} onClick={() => setSaved(name)}>
            保存示例
          </Button>
        </Group>
      </SettingRow>
    </Panel>
  );
}

function PaginationExample() {
  const [offset, setOffset] = useState(0);
  return (
    <Panel id="pages" title="分页">
      <Pager label="示例分页" offset={offset} pageSize={30} total={76} onChange={setOffset} />
    </Panel>
  );
}

function Gallery() {
  return (
    <main className="settingsPage">
      <div className="heading">
        <Group gap="xs">
          <img src="/mark.svg" width="34" height="34" alt="" />
          <h1>片屿组件库</h1>
        </Group>
        <p>示例数据仅在本页保留</p>
      </div>
      <div className="prefLayout">
        <SectionLinks items={sections} label="组件分类" />
        <div className="prefBody">
          <Appearance />
          <CaptionExample />
          <FilterExample />
          <PaginationExample />
          <NoticeExample />
          <Options />
          <Choices />
          <FormExample />
        </div>
      </div>
    </main>
  );
}

createRoot(document.getElementById("root")).render(
  <AppProviders
    client={createQueryClient()}
    colorSchemeManager={localStorageColorSchemeManager({ key: "pianyu-ui-gallery" })}
  >
    <Gallery />
  </AppProviders>,
);
