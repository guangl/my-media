import { createFileRoute } from "@tanstack/react-router";
import { Catalog } from "../features/catalog/Catalog";

export const Route = createFileRoute("/catalog")({
  component: CatalogRoute,
  validateSearch: (v: Record<string, unknown>): { library?: string } =>
    typeof v.library === "string" ? { library: v.library } : {},
});

function CatalogRoute() {
  const { library: lib } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <Catalog lib={lib} onLibraryChange={(library) => void navigate({ search: { library } })} />
  );
}
