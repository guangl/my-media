import { CircleAlert, CircleCheck, Info, TriangleAlert } from "lucide-react";
import type { ReactNode } from "react";
import "./notice.css";

const icons = { info: Info, success: CircleCheck, warning: TriangleAlert, error: CircleAlert };

export type ActionFeedback = { ok: boolean; text: string };

export function ActionNotice({ result }: { result?: ActionFeedback }) {
  if (!result?.text) return null;
  return <Notice kind={result.ok ? "success" : "error"}>{result.text}</Notice>;
}

export function Notice({
  kind = "info",
  children,
  action,
}: {
  kind?: keyof typeof icons;
  children: ReactNode;
  action?: { label: string; onClick: () => void; disabled?: boolean };
}) {
  const Icon = icons[kind];
  return (
    <div className="inlineNotice" data-kind={kind}>
      <div role={kind === "error" ? "alert" : "status"}>
        <Icon size={18} aria-hidden />
        <span>{children}</span>
      </div>
      {action && (
        <button type="button" disabled={action.disabled} onClick={action.onClick}>
          {action.label}
        </button>
      )}
    </div>
  );
}
