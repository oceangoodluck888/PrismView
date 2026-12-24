import React from "react";
import {
  FolderOpen,
  Image as ImageIcon,
  Star,
  Copy,
  Sparkles,
  Settings,
  Clock,
  Layers,
} from "lucide-react";
import { ActiveTab } from "../types";

interface SidebarProps {
  activeTab: ActiveTab;
  onTabChange: (tab: ActiveTab) => void;
  totalCount: number;
  favoriteCount: number;
  recentFolders: string[];
  onPickFolder: () => void;
  onPickImage: () => void;
  onOpenRecent: (path: string) => void;
  onOpenSettings: () => void;
}

export const Sidebar: React.FC<SidebarProps> = ({
  activeTab,
  onTabChange,
  totalCount,
  favoriteCount,
  recentFolders,
  onPickFolder,
  onPickImage,
  onOpenRecent,
  onOpenSettings,
}) => {
  return (
    <aside className="sidebar">
      <div className="brand">
        <div className="brand-icon">
          <Layers size={18} />
        </div>
        <div className="brand-text">
          <h1>PrismView</h1>
          <span>棱镜看图 · Rust 高速图库</span>
        </div>
      </div>

      <div className="sidebar-actions">
        <button className="btn btn-primary" onClick={onPickFolder}>
          <FolderOpen size={15} />
          打开目录
        </button>
        <button className="btn" onClick={onPickImage}>
          <ImageIcon size={15} />
          打开单张图片
        </button>
      </div>

      <div className="nav-section">
        <div className="nav-label">工作区</div>
        <button
          className={`nav-item ${activeTab === "library" ? "active" : ""}`}
          onClick={() => onTabChange("library")}
        >
          <span className="nav-item-left">
            <ImageIcon size={16} />
            图库浏览
          </span>
          <span className="badge">{totalCount}</span>
        </button>
        <button
          className={`nav-item ${activeTab === "favorites" ? "active" : ""}`}
          onClick={() => onTabChange("favorites")}
        >
          <span className="nav-item-left">
            <Star size={16} />
            收藏夹
          </span>
          <span className="badge">{favoriteCount}</span>
        </button>
        <button
          className={`nav-item ${activeTab === "duplicates" ? "active" : ""}`}
          onClick={() => onTabChange("duplicates")}
        >
          <span className="nav-item-left">
            <Copy size={16} />
            重复与相似查重
          </span>
        </button>
        <button
          className={`nav-item ${activeTab === "visual" ? "active" : ""}`}
          onClick={() => onTabChange("visual")}
        >
          <span className="nav-item-left">
            <Sparkles size={16} />
            本地视觉 / 风格搜图
          </span>
        </button>
      </div>

      <div className="nav-section" style={{ flex: 1, minHeight: 0 }}>
        <div className="nav-label">最近打开</div>
        <div className="recent-list">
          {recentFolders.length === 0 ? (
            <div style={{ fontSize: 12, color: "var(--text-muted)", padding: "4px 10px" }}>
              暂无历史目录
            </div>
          ) : (
            recentFolders.map((dir) => {
              const label = dir.split(/[\\/]/).filter(Boolean).pop() || dir;
              return (
                <button
                  key={dir}
                  className="recent-item"
                  title={dir}
                  onClick={() => onOpenRecent(dir)}
                >
                  <Clock size={13} style={{ flexShrink: 0 }} />
                  <span>{label}</span>
                </button>
              );
            })
          )}
        </div>
      </div>

      <button className="btn" onClick={onOpenSettings}>
        <Settings size={15} />
        外观与缓存设置
      </button>
    </aside>
  );
};
