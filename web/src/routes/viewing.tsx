import { createFileRoute } from "@tanstack/react-router";
import { Viewing } from "../features/viewing/Viewing";
import { viewingSearch } from "../features/viewing/pages";

export const Route = createFileRoute("/viewing")({
  validateSearch: viewingSearch,
  component: ViewingRoute,
});

function ViewingRoute() {
  const { page } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <Viewing
      page={page}
      onChange={(value) => void navigate({ search: viewingSearch({ page: value }) })}
    />
  );
}
