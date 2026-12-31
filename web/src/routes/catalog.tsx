import { createFileRoute } from "@tanstack/react-router";
import { Catalog } from "../features/catalog/Catalog";
import { LibrarySearch } from "../features/search/LibrarySearch";

export const Route = createFileRoute("/catalog")({
  component: CatalogRoute,
  validateSearch: (
    v: Record<string, unknown>,
  ): {
    library?: string;
    scope?: "all";
    files?: string | undefined;
    review?: "gaps" | "captions";
    work?: string | undefined;
    season?: string | undefined;
    item?: string | undefined;
  } =>
    typeof v.library === "string"
      ? {
          files: String(v.files) === "1" ? "1" : undefined,
          library: v.library,
          review: v.review === "gaps" || v.review === "captions" ? v.review : undefined,
          work:
            typeof v.work === "string" && v.work.startsWith(v.library + "/") ? v.work : undefined,
          season: /^\d{1,5}$/.test(String(v.season)) ? String(v.season) : undefined,
          item: typeof v.item === "string" && /^[a-f0-9-]{36}$/i.test(v.item) ? v.item : undefined,
        }
      : v.scope === "all"
        ? { scope: "all" }
        : { files: String(v.files) === "1" ? "1" : undefined },
});

function CatalogRoute() {
  const { library: lib, files, item, work, season, review, scope } = Route.useSearch();
  const navigate = Route.useNavigate();
  if (scope === "all") return <LibrarySearch />;
  return (
    <Catalog
      files={!!files}
      initialFilters={
        review === "captions"
          ? { caption: "no" }
          : review === "gaps"
            ? { missingOnly: true }
            : undefined
      }
      item={item}
      work={work}
      season={season ?? ""}
      position={(library, work, season, item) =>
        void navigate({
          replace: true,
          resetScroll: false,
          search: { library, files, review, work, season: season || undefined, item },
        })
      }
      lib={lib}
      onLibraryChange={(library) => void navigate({ search: { library, files } })}
    />
  );
}
