import { FilterState, ImageItem } from "../types";
import { getOrientation } from "./format";

export const DEFAULT_FILTER: FilterState = {
  query: "",
  extensions: [],
  minSizeKb: "",
  maxSizeKb: "",
  minWidth: "",
  maxWidth: "",
  minHeight: "",
  maxHeight: "",
  dateFrom: "",
  dateTo: "",
  orientation: "all",
  favoritesOnly: false,
  sortBy: "name",
  sortOrder: "asc",
};

const collator = new Intl.Collator("zh-CN", { numeric: true, sensitivity: "base" });

export function filterAndSortImages(
  items: ImageItem[],
  filter: FilterState,
  favoritesSet: Set<string>
): ImageItem[] {
  const q = filter.query.trim().toLowerCase();
  const extSet = filter.extensions.length > 0 ? new Set(filter.extensions.map((e) => e.toUpperCase())) : null;
  const minBytes = filter.minSizeKb ? Number(filter.minSizeKb) * 1024 : null;
  const maxBytes = filter.maxSizeKb ? Number(filter.maxSizeKb) * 1024 : null;
  const minW = filter.minWidth ? Number(filter.minWidth) : null;
  const maxW = filter.maxWidth ? Number(filter.maxWidth) : null;
  const minH = filter.minHeight ? Number(filter.minHeight) : null;
  const maxH = filter.maxHeight ? Number(filter.maxHeight) : null;
  const fromMs = filter.dateFrom ? new Date(`${filter.dateFrom}T00:00:00`).getTime() : null;
  const toMs = filter.dateTo ? new Date(`${filter.dateTo}T23:59:59.999`).getTime() : null;

  const filtered = items.filter((item) => {
    if (filter.favoritesOnly && !favoritesSet.has(item.path)) return false;
    if (extSet && !extSet.has(item.extension.toUpperCase())) return false;
    if (q) {
      const hay = `${item.name} ${item.relativePath} ${item.extension} ${item.modifiedAt}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    if (minBytes !== null && Number.isFinite(minBytes) && item.sizeBytes < minBytes) return false;
    if (maxBytes !== null && Number.isFinite(maxBytes) && item.sizeBytes > maxBytes) return false;
    if (fromMs !== null && Number.isFinite(fromMs) && item.modifiedMs < fromMs) return false;
    if (toMs !== null && Number.isFinite(toMs) && item.modifiedMs > toMs) return false;

    if (minW !== null && Number.isFinite(minW) && (item.width === null || item.width < minW)) return false;
    if (maxW !== null && Number.isFinite(maxW) && (item.width === null || item.width > maxW)) return false;
    if (minH !== null && Number.isFinite(minH) && (item.height === null || item.height < minH)) return false;
    if (maxH !== null && Number.isFinite(maxH) && (item.height === null || item.height > maxH)) return false;

    if (filter.orientation !== "all") {
      const orient = getOrientation(item.width, item.height);
      if (orient !== filter.orientation) return false;
    }

    return true;
  });

  const dir = filter.sortOrder === "asc" ? 1 : -1;
  filtered.sort((a, b) => {
    let cmp = 0;
    switch (filter.sortBy) {
      case "name":
        cmp = collator.compare(a.name, b.name);
        break;
      case "relativePath":
        cmp = collator.compare(a.relativePath, b.relativePath);
        break;
      case "modifiedAt":
        cmp = a.modifiedMs - b.modifiedMs;
        break;
      case "sizeBytes":
        cmp = a.sizeBytes - b.sizeBytes;
        break;
      case "extension":
        cmp = a.extension.localeCompare(b.extension) || collator.compare(a.name, b.name);
        break;
      case "dimensions": {
        const pa = (a.width ?? 0) * (a.height ?? 0);
        const pb = (b.width ?? 0) * (b.height ?? 0);
        cmp = pa - pb;
        break;
      }
    }
    return cmp * dir;
  });

  return filtered;
}
