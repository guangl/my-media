import { SubscriptionEvents } from "../features/subscriptions/SubscriptionEvents";
import { BackgroundJobs } from "../features/tasks/BackgroundJobs";
import { Downloads } from "../features/tasks/downloads/Downloads";
import { groups } from "../features/tasks/downloads/model";
import { groups as queueGroups, names } from "../features/tasks/queue";
import type { Kind } from "../features/tasks/queue";
import { FilterChips } from "../features/ui/FilterChips";
import { createFileRoute } from "@tanstack/react-router";
import { Tasks } from "../features/tasks/Tasks";

export const Route = createFileRoute("/tasks")({
  validateSearch: (v: Record<string, unknown>) => ({
    page: v.page === "events" || v.page === "downloads" ? v.page : undefined,
    group: v.page === "downloads" ? groups.find((group) => group === v.group) : undefined,
    kind: typeof v.kind === "string" && Object.hasOwn(names, v.kind) ? (v.kind as Kind) : undefined,
    focus: queueGroups.find(([key]) => key === v.focus)?.[0],
    id: typeof v.id === "string" ? v.id : "",
  }),
  component: TasksRoute,
});

function TasksRoute() {
  const { id, page, group, kind, focus } = Route.useSearch();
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
        <Downloads
          group={group ?? "全部"}
          onGroupChange={(next) =>
            void navigate({
              replace: true,
              resetScroll: false,
              search: { id: "", page: "downloads", group: next === "全部" ? undefined : next },
            })
          }
        />
      ) : page === "events" ? (
        <SubscriptionEvents />
      ) : (
        <BackgroundJobs
          key={kind + ":" + focus}
          kind={kind ?? "subtitle"}
          focus={focus ?? "all"}
          onChange={(next, filter) =>
            void navigate({
              replace: true,
              resetScroll: false,
              search: {
                id: "",
                kind: next === "subtitle" ? undefined : next,
                focus: filter === "all" ? undefined : filter,
              },
            })
          }
        />
      )}
    </main>
  );
}
