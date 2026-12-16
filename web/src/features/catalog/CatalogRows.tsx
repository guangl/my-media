import { Checkbox } from "@mantine/core";
import {
  tableFeatures,
  rowSelectionFeature,
  rowSortingFeature,
  rowPaginationFeature,
} from "@tanstack/react-table";
import type { Row } from "@tanstack/react-table";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useRef } from "react";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import { states } from "./options";

export const catalogFeatures = tableFeatures({
  rowSelectionFeature,
  rowSortingFeature,
  rowPaginationFeature,
});
const rowHeight = 128;
export function CatalogRows({
  rows,
  grid,
  kind,
  edit,
}: {
  rows: Row<typeof catalogFeatures, CatalogItem>[];
  grid: boolean;
  kind: string;
  edit: (item: CatalogItem) => void;
}) {
  const viewport = useRef<HTMLDivElement>(null);
  const virtual = useVirtualizer({
    count: rows.length,
    enabled: !grid,
    getScrollElement: () => viewport.current,
    getItemKey: (index) => rows[index].id,
    estimateSize: () => rowHeight,
    overscan: 3,
  });

  function render(row: Row<typeof catalogFeatures, CatalogItem>, top?: number) {
    const i = row.original;
    return (
      <div
        className="line media"
        key={row.id}
        data-item-id={row.id}
        style={
          top === undefined ? undefined : { height: rowHeight, transform: `translateY(${top}px)` }
        }
      >
        <Checkbox
          aria-label={"选择 " + i.title}
          checked={row.getIsSelected()}
          onChange={row.getToggleSelectedHandler()}
        />
        <img className="thumb" alt="" loading="lazy" src={i.thumbnail || "/art/" + kind + ".svg"} />
        <div style={{ flex: 1 }}>
          <button className="itemName" onClick={() => edit(i)}>
            {i.title} {i.season && "S" + i.season} {i.episode && "E" + i.episode}
          </button>
          <p title={i.path}>{i.path}</p>
          <p>
            {i.technical} {i.externalId && i.provider + " · " + i.externalId}
          </p>
          <span className={i.playable || i.state === "indexed" ? "ok" : "warn"}>
            {states[i.state]}{" "}
            {i.state === "indexed" ? "" : i.playable ? "通过快速检查" : "暂不可用"} {i.reason}
          </span>
        </div>
      </div>
    );
  }
  if (grid) return <div className="mediaGrid">{rows.map((row) => render(row))}</div>;
  return (
    <div className="mediaList" ref={viewport} role="region" aria-label="本页媒体" tabIndex={0}>
      <div style={{ height: virtual.getTotalSize(), position: "relative" }}>
        {virtual.getVirtualItems().map((item) => render(rows[item.index], item.start))}
      </div>
    </div>
  );
}
