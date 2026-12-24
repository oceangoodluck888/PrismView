import React, { useState } from "react";
import {
  Search,
  SlidersHorizontal,
  ArrowUpDown,
  LayoutGrid,
  List,
  Star,
  RotateCcw,
} from "lucide-react";
import { FilterState, OrientationFilter, SortField, ViewMode } from "../types";
import { DEFAULT_FILTER } from "../utils/filter";

const ALL_EXTS = ["JPG", "JPEG", "PNG", "WEBP", "GIF", "BMP", "TIF", "TIFF", "PSD"];

interface FilterBarProps {
  filter: FilterState;
  onChange: (next: FilterState) => void;
  viewMode: ViewMode;
  onViewModeChange: (mode: ViewMode) => void;
  filteredCount: number;
  totalCount: number;
}

export const FilterBar: React.FC<FilterBarProps> = ({
  filter,
  onChange,
  viewMode,
  onViewModeChange,
  filteredCount,
  totalCount,
}) => {
  const [showAdvanced, setShowAdvanced] = useState(false);

  const toggleExt = (ext: string) => {
    const exists = filter.extensions.includes(ext);
    const next = exists
      ? filter.extensions.filter((e) => e !== ext)
      : [...filter.extensions, ext];
    onChange({ ...filter, extensions: next });
  };

  const hasActiveFilters =
    filter.query !== "" ||
    filter.extensions.length > 0 ||
    filter.minSizeKb !== "" ||
    filter.maxSizeKb !== "" ||
    filter.minWidth !== "" ||
    filter.maxWidth !== "" ||
    filter.minHeight !== "" ||
    filter.maxHeight !== "" ||
    filter.dateFrom !== "" ||
    filter.dateTo !== "" ||
    filter.orientation !== "all" ||
    filter.favoritesOnly;

  return (
    <div className="filter-bar">
      <div className="filter-row">
        <div className="search-box">
          <Search size={15} />
          <input
            className="input"
            placeholder="搜索文件名、子路径、格式、日期..."
            value={filter.query}
            onChange={(e) => onChange({ ...filter, query: e.target.value })}
          />
        </div>

        <button
          className={`chip ${filter.favoritesOnly ? "active" : ""}`}
          onClick={() => onChange({ ...filter, favoritesOnly: !filter.favoritesOnly })}
          style={{ display: "inline-flex", alignItems: "center", gap: 4, height: 32 }}
        >
          <Star size={13} />
          仅收藏
        </button>

        <select
          className="select"
          value={filter.orientation}
          onChange={(e) =>
            onChange({ ...filter, orientation: e.target.value as OrientationFilter })
          }
          title="方向筛选"
        >
          <option value="all">全部方向</option>
          <option value="landscape">横图</option>
          <option value="portrait">竖图</option>
          <option value="square">方图</option>
        </select>

        <select
          className="select"
          value={filter.sortBy}
          onChange={(e) => onChange({ ...filter, sortBy: e.target.value as SortField })}
          title="排序字段"
        >
          <option value="name">按文件名</option>
          <option value="relativePath">按路径</option>
          <option value="modifiedAt">按修改时间</option>
          <option value="sizeBytes">按文件大小</option>
          <option value="dimensions">按像素尺寸</option>
          <option value="extension">按格式</option>
        </select>

        <button
          className="btn btn-icon"
          title={filter.sortOrder === "asc" ? "升序（点击切换降序）" : "降序（点击切换升序）"}
          onClick={() =>
            onChange({
              ...filter,
              sortOrder: filter.sortOrder === "asc" ? "desc" : "asc",
            })
          }
        >
          <ArrowUpDown size={15} />
        </button>

        <button
          className={`btn ${showAdvanced ? "btn-primary" : ""}`}
          onClick={() => setShowAdvanced((v) => !v)}
        >
          <SlidersHorizontal size={14} />
          高级筛选
        </button>

        {hasActiveFilters && (
          <button
            className="btn btn-ghost"
            onClick={() =>
              onChange({
                ...DEFAULT_FILTER,
                sortBy: filter.sortBy,
                sortOrder: filter.sortOrder,
              })
            }
          >
            <RotateCcw size={13} />
            重置
          </button>
        )}

        <div style={{ marginLeft: "auto", display: "flex", alignItems: "center", gap: 8 }}>
          <span style={{ fontSize: 12, color: "var(--text-muted)", fontVariantNumeric: "tabular-nums" }}>
            {filteredCount === totalCount
              ? `${totalCount} 张`
              : `${filteredCount} / ${totalCount} 张`}
          </span>
          <div className="chip-group">
            <button
              className={`btn btn-icon ${viewMode === "grid" ? "btn-primary" : ""}`}
              title="网格视图"
              onClick={() => onViewModeChange("grid")}
            >
              <LayoutGrid size={15} />
            </button>
            <button
              className={`btn btn-icon ${viewMode === "list" ? "btn-primary" : ""}`}
              title="列表视图"
              onClick={() => onViewModeChange("list")}
            >
              <List size={15} />
            </button>
          </div>
        </div>
      </div>

      {showAdvanced && (
        <div
          className="filter-row"
          style={{
            paddingTop: 6,
            borderTop: "1px solid var(--border-subtle)",
            rowGap: 8,
          }}
        >
          <div className="chip-group">
            {ALL_EXTS.map((ext) => (
              <button
                key={ext}
                className={`chip ${filter.extensions.includes(ext) ? "active" : ""}`}
                onClick={() => toggleExt(ext)}
              >
                {ext}
              </button>
            ))}
          </div>

          <input
            className="input"
            style={{ width: 92 }}
            type="number"
            min={0}
            placeholder="最小 KB"
            value={filter.minSizeKb}
            onChange={(e) => onChange({ ...filter, minSizeKb: e.target.value })}
          />
          <input
            className="input"
            style={{ width: 92 }}
            type="number"
            min={0}
            placeholder="最大 KB"
            value={filter.maxSizeKb}
            onChange={(e) => onChange({ ...filter, maxSizeKb: e.target.value })}
          />
          <input
            className="input"
            style={{ width: 88 }}
            type="number"
            min={0}
            placeholder="最小宽"
            value={filter.minWidth}
            onChange={(e) => onChange({ ...filter, minWidth: e.target.value })}
          />
          <input
            className="input"
            style={{ width: 88 }}
            type="number"
            min={0}
            placeholder="最小高"
            value={filter.minHeight}
            onChange={(e) => onChange({ ...filter, minHeight: e.target.value })}
          />
          <input
            className="input"
            type="date"
            title="起始修改日期"
            value={filter.dateFrom}
            onChange={(e) => onChange({ ...filter, dateFrom: e.target.value })}
          />
          <input
            className="input"
            type="date"
            title="截止修改日期"
            value={filter.dateTo}
            onChange={(e) => onChange({ ...filter, dateTo: e.target.value })}
          />
        </div>
      )}
    </div>
  );
};
