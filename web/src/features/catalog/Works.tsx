import { UnstyledButton } from "@mantine/core";
import { info, seasons } from "../libraries/fields";
import { Poster, PosterPlaceholder } from "../common/Poster";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

export function catalogWorkKey(library: string | undefined, work: string | undefined) {
  return ["catalog-work", library, work] as const;
}

export function Works({
  items,
  enter,
}: {
  items: CatalogItem[];
  enter: (item: CatalogItem) => void;
}) {
  return (
    <div className="mediaGrid workGrid">
      {items.map((w) => {
        const numbers = seasons(w);
        const count = numbers.filter((n) => n !== "0").length;
        const eps = Number(info(w, "episodes"));
        const summary = [
          info(w, "year"),
          count && count + " 季",
          eps ? eps + " 集" : info(w, "files") + " 个文件",
          numbers.includes("0") && "含特别篇",
        ]
          .filter(Boolean)
          .join(" · ");
        return (
          <UnstyledButton
            type="button"
            key={w.workKey}
            className="workCard"
            onClick={() => enter(w)}
          >
            {w.thumbnail ? (
              <Poster src={w.thumbnail} />
            ) : (
              <PosterPlaceholder
                title={w.title}
                tone={Number.parseInt(w.workKey.slice(-4), 16) % 360}
              />
            )}
            <span>
              <strong title={w.title}>{w.title}</strong>
              <small>{summary}</small>
              {info(w, "missing") && (
                <small className="warn missingEpisodes" title={info(w, "missing")}>
                  缺 {info(w, "missing")}
                </small>
              )}
              {Number(info(w, "issues")) > 0 && (
                <small className="warn">{info(w, "issues")} 个文件异常</small>
              )}
            </span>
          </UnstyledButton>
        );
      })}
    </div>
  );
}
