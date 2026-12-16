import { createFileRoute } from "@tanstack/react-router";
import { Catalog } from "../features/catalog/Catalog";

export const Route = createFileRoute("/catalog")({
  component: CatalogRoute,
  validateSearch: (v: Record<string, unknown>): { library?: string; item?: string } =>
    typeof v.library === "string"
      ? {
          library: v.library,
          item: typeof v.item === "string" && /^[a-f0-9-]{36}$/i.test(v.item) ? v.item : undefined,
        }
      : {},
});

function CatalogRoute() {
  const { library: lib, item } = Route.useSearch();
  const navigate = Route.useNavigate();
  return (
    <Catalog
      item={item}
      lib={lib}
      onLibraryChange={(library) => void navigate({ search: { library } })}
    />
  );
}
