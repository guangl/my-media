import { createFileRoute } from "@tanstack/react-router";
import { Subscriptions } from "../features/subscriptions/Subscriptions";

export const Route = createFileRoute("/subscriptions")({
  component: SubscriptionsRoute,
  validateSearch: (v: Record<string, unknown>): { focus?: "attention" } =>
    v.focus === "attention" ? { focus: "attention" } : {},
});

function SubscriptionsRoute() {
  const { focus } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <Subscriptions
      attention={focus === "attention"}
      setAttention={(enabled) =>
        void navigate({
          replace: true,
          resetScroll: false,
          search: enabled ? { focus: "attention" } : {},
        })
      }
    />
  );
}
