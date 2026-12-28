import { Completion } from "../features/tasks/Completion";
import { Button, Group } from "@mantine/core";
import { createFileRoute } from "@tanstack/react-router";
import { Tasks } from "../features/tasks/Tasks";
import { labels } from "../features/common/taskLabels";

export const Route = createFileRoute("/tasks")({
  validateSearch: (v: Record<string, unknown>) => ({
    ...(v.page === "completion" ? { page: "completion" } : {}),
    status: typeof v.status === "string" && Object.hasOwn(labels, v.status) ? v.status : "all",
    id: typeof v.id === "string" ? v.id : "",
  }),
  component: TasksRoute,
});

function TasksRoute() {
  const { status, id, page } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <>
      {!id && (
        <Group className="taskTabs" gap="xs" aria-label="任务页面">
          {["任务进度", "信息补全"].map((label, index) => (
            <Button
              key={label}
              aria-pressed={!!index === !!page}
              variant={!!index === !!page ? "light" : "subtle"}
              onClick={() =>
                void navigate({
                  search: { status, id: "", ...(index ? { page: "completion" } : {}) },
                })
              }
            >
              {label}
            </Button>
          ))}
        </Group>
      )}
      {page && !id ? (
        <main className="tasks">
          <Completion />
        </main>
      ) : (
        <Tasks
          status={status}
          id={id}
          onStatusChange={(status) => void navigate({ search: { status, id: "" } })}
        />
      )}
    </>
  );
}
