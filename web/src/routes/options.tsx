import { createFileRoute, redirect } from "@tanstack/react-router";

// Keep bookmarks from the original library cards working.
export const Route = createFileRoute("/options")({
  validateSearch: (v: Record<string, unknown>) => ({
    library: typeof v.library === "string" ? v.library : undefined,
  }),
  beforeLoad: ({ search }) => {
    throw redirect({ to: "/catalog", search, replace: true });
  },
});
