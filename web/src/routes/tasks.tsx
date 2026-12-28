import { SubscriptionEvents } from "../features/subscriptions/SubscriptionEvents";
import { BackgroundJobs } from "../features/tasks/BackgroundJobs";
import { Downloads } from "../features/tasks/downloads/Downloads";
import { FilterChips } from "../features/ui/FilterChips";
import { createFileRoute } from "@tanstack/react-router";
import { Tasks } from "../features/tasks/Tasks";

export const Route = createFileRoute("/tasks")({
  validateSearch: (v: Record<string, unknown>) => ({
    page: v.page === "events" || v.page === "downloads" ? v.page : undefined,
    id: typeof v.id === "string" ? v.id : "",
  }),
  component: TasksRoute,
});

function TasksRoute() {
  const { id, page } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <main className="tasks">
      {!id && (
        <div className="taskTabs">
          <FilterChips
            label="任务页面"
            options={[
              { value: "progress", label: "任务进度" },
              { value: "downloads", label: "下载任务" },
              { value: "events", label: "运行记录" },
            ]}
            value={page ?? "progress"}
            onChange={(target) =>
              void navigate({
                search: {
                  id: "",
                  page: target === "progress" ? undefined : target,
                },
              })
            }
          />
        </div>
      )}
      {id ? (
        <Tasks id={id} />
      ) : page === "downloads" ? (
        <Downloads />
      ) : page === "events" ? (
        <SubscriptionEvents />
      ) : (
        <BackgroundJobs />
      )}
    </main>
  );
}
