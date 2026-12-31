import type { CatalogItem } from "../../../gen/mymedia/v1/system_pb";
import { inventoryRow } from "./report";
import type { InventoryRow } from "./report";

type Criteria = { key: string; value: string }[];
type Request = {
  after: string;
  criteria: Criteria;
  searchGroup?: string;
  sort?: string;
  displayOnly: boolean;
  skipStats: boolean;
};
type Page = {
  items: CatalogItem[];
  next: string;
  provider?: string;
  literalSearch?: boolean;
  total?: number;
};

export async function readInventory(
  load: (request: Request) => Promise<Page>,
  signal: AbortSignal,
  progress: (count: number) => void,
  criteria: Criteria,
) {
  const rows = new Map<string, InventoryRow>();
  let literalSearch: boolean | undefined;

  async function* pages(filters: Criteria, grouped = false) {
    const cursors = new Set<string>();
    let after = "";
    do {
      signal.throwIfAborted();
      cursors.add(after);
      const page = await load({
        after,
        criteria: filters,
        displayOnly: true,
        skipStats: true,
        ...(grouped ? { searchGroup: "series" } : { sort: "path_asc" }),
      });
      signal.throwIfAborted();
      // The search index can catch up or fall behind in the middle of a read.
      literalSearch ??= !!page.literalSearch;
      if (literalSearch !== !!page.literalSearch) throw new Error("搜索模式已变更");
      after = page.next;
      if (after && (cursors.has(after) || !page.items.length)) throw new Error("片库分页异常");
      yield page;
    } while (after);
  }

  async function files(filters: Criteria) {
    for await (const page of pages(filters)) {
      for (const item of page.items) {
        const row = inventoryRow(item);
        // A later overlapping page must not re-enable export of a private row.
        if (page.provider === "av" || rows.get(item.id)?.privateTitle) row.privateTitle = true;
        rows.set(item.id, row);
      }
      progress(rows.size);
    }
  }

  const filters = criteria.filter((field) => field.key !== "gaps");
  if (filters.length === criteria.length) {
    await files(filters);
  } else {
    // Only the grouped API reconciles alternate titles for the same work.
    // Expand each matching work by its exact key, preserving all other filters.
    const seen = new Set<string>();
    let expected: number | undefined;
    for await (const page of pages(criteria, true)) {
      expected ??= page.total;
      for (const work of page.items) {
        if (!work.workKey || seen.has(work.workKey)) throw new Error("缺集作品已变更");
        seen.add(work.workKey);
        const prior = rows.size;
        await files([...filters, { key: "workKey", value: work.workKey }]);
        const count = work.fields.find((field) => field.key === "files")?.value;
        if (count && rows.size - prior !== Number(count)) throw new Error("作品文件已变更");
      }
    }
    if (expected !== undefined && seen.size !== expected) throw new Error("缺集作品已变更");
  }
  return { rows: Array.from(rows.values()), literalSearch: !!literalSearch };
}
