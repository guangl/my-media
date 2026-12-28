import { useMantineColorScheme } from "@mantine/core";
import type { MantineColorScheme } from "@mantine/core";
import { ChoiceGroup } from "../ui/ChoiceGroup";
import { Panel } from "../ui/Panel";
import day from "./day.svg";
import night from "./night.svg";
import "./appearance.css";

const modes = [
  { value: "auto", label: "跟随系统" },
  { value: "light", label: "浅色" },
  { value: "dark", label: "深色" },
] as const;

function Preview({ mode }: { mode: MantineColorScheme }) {
  return (
    <span className="themePreview" data-mode={mode}>
      {mode !== "dark" && <img alt="" src={day} />}
      {mode !== "light" && <img alt="" src={night} />}
    </span>
  );
}

export function Appearance() {
  const { colorScheme, setColorScheme } = useMantineColorScheme();
  return (
    <Panel
      id="appearance"
      title="外观"
      description="仅在当前浏览器生效"
      actions={
        <ChoiceGroup
          label="外观模式"
          value={colorScheme}
          onChange={setColorScheme}
          options={modes}
          preview={(mode) => <Preview mode={mode} />}
        />
      }
    />
  );
}
