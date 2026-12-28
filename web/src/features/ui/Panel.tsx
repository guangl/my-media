import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";

type HeaderProps = {
  title: string;
  icon?: LucideIcon;
  description?: ReactNode;
  actions?: ReactNode;
};

export function PanelHeader({ title, icon: Icon, description, actions }: HeaderProps) {
  const heading = (
    <h2>
      {Icon && <Icon size={20} aria-hidden />}
      {title}
    </h2>
  );
  return (
    <div className="panelHead">
      {description ? (
        <div>
          {heading}
          <p>{description}</p>
        </div>
      ) : (
        heading
      )}
      {actions}
    </div>
  );
}

export function Panel({
  id,
  children,
  ...header
}: HeaderProps & { id?: string; children?: ReactNode }) {
  return (
    <section id={id} className="panel" aria-label={header.title}>
      <PanelHeader {...header} />
      {children}
    </section>
  );
}

export function SettingRow({
  title,
  description,
  children,
}: Pick<HeaderProps, "title" | "description"> & { children: ReactNode }) {
  return (
    <div className="settingRow">
      <div>
        <h3>{title}</h3>
        {description && <p>{description}</p>}
      </div>
      <div className="settingControls">{children}</div>
    </div>
  );
}
