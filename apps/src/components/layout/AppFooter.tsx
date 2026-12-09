import { memo, useCallback } from "react";
import { useNavigate, useLocation } from "react-router-dom";
import {
  Video,
  Settings,
  Folder,
  Wifi,
  WifiOff,
} from "lucide-react";
import { cn } from "../../lib/utils";
import { useI18n } from "../../lib/i18n";
import { useTheme } from "../../lib/theme";

interface AppFooterProps {
  activeFolder: string;
  isOnline: boolean;
  onOpenFolder?: () => void;
}

export const AppFooter = memo(function AppFooter({
  activeFolder,
  isOnline,
  onOpenFolder,
}: AppFooterProps) {
  const navigate = useNavigate();
  const location = useLocation();
  const { t } = useI18n();
  const { isNeobrutalism } = useTheme();

  const navItems = [
    { label: "Studio", path: "/", icon: Video, neoColor: "bg-[#CCFF00]", neoInactive: "bg-[#F0FDF4]", neoHover: "hover:bg-[#CCFF00]" },
    { label: t("navSettings", "Settings"), path: "/settings", icon: Settings, neoColor: "bg-[#FFD166]", neoInactive: "bg-[#FEFCE8]", neoHover: "hover:bg-[#FFD166]" },
  ];

  const handleNavigateWorkstation = useCallback(() => {
    const savedFolder = localStorage.getItem("aetheria_active_folder") || "";
    const savedChatId = savedFolder
      ? localStorage.getItem(`aetheria_active_chat_id_${savedFolder}`) || ""
      : localStorage.getItem("aetheria_active_chat_id") || "";
    const params = new URLSearchParams();
    if (savedFolder) params.set("folder", savedFolder);
    if (savedChatId) params.set("chatId", savedChatId);
    const query = params.toString();
    navigate(query ? `/?${query}` : "/");
  }, [navigate]);

  return (
    <footer className="h-12 bg-[var(--bg-header)] px-4 flex items-center justify-between shrink-0 border-t border-[var(--border-color)] transition-colors duration-150 text-xs">
      {/* Left: Active Folder Display (Click to open/switch folder) */}
      <div className="flex items-center gap-2 min-w-0 max-w-[280px] sm:max-w-[380px]">
        <button
          type="button"
          onClick={onOpenFolder}
          title={
            activeFolder
              ? `Active Folder: ${activeFolder} (Click to switch)`
              : `${t("noFolderOpened", "No folder opened")} (${t("openFolder", "Open Folder...")})`
          }
          className={cn(
            "flex items-center gap-2 px-2.5 py-1 rounded-xl truncate max-w-full transition-all cursor-pointer",
            isNeobrutalism
              ? "bg-[#FEF08A] text-[#141413] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] hover:bg-[#FDE047] font-semibold"
              : "bg-[var(--bg-card)] border border-[var(--border-color)] text-[var(--text-muted)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
          )}
        >
          <Folder
            className={cn(
              "w-3.5 h-3.5 shrink-0",
              isNeobrutalism ? "text-[#141413]" : "text-[var(--text-muted)]"
            )}
          />
          <span
            className={cn(
              "text-[11px] truncate",
              isNeobrutalism ? "text-[#141413] font-bold" : "text-[var(--text-primary)]"
            )}
          >
            {activeFolder
              ? activeFolder.split(/[\\/]/).filter(Boolean).pop() || activeFolder
              : t("noFolderOpened", "No folder opened")}
          </span>
        </button>
      </div>

      {/* Center: Main Navigation Floating Capsule (Spacious & Modern) */}
      <div
        className={cn(
          "flex items-center gap-1.5 p-1 rounded-full",
          isNeobrutalism
            ? "bg-[#FFFDFB] border-2 border-[#141413] shadow-[3px_3px_0px_#141413]"
            : "bg-[var(--bg-card)] border border-[var(--border-strong)]"
        )}
      >
        {navItems.map((item) => {
          const Icon = item.icon;
          const isActive =
            item.path === "/"
              ? location.pathname === "/" || location.pathname.startsWith("/workspace")
              : location.pathname === item.path;
          return (
            <button
              key={item.path}
              type="button"
              onClick={() => {
                if (item.path === "/") {
                  handleNavigateWorkstation();
                } else {
                  navigate(item.path);
                }
              }}
              title={item.label}
              className={cn(
                "flex items-center gap-2 px-3.5 py-1.5 rounded-full text-xs transition-all cursor-pointer",
                isActive
                  ? isNeobrutalism
                    ? `${item.neoColor} text-[#141413] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] font-bold`
                    : "bg-[#cf6613] text-white font-semibold shadow-sm shadow-orange-950/40"
                  : isNeobrutalism
                  ? `${item.neoInactive} text-[#141413] border border-[#141413]/35 ${item.neoHover} font-semibold`
                  : "text-[var(--text-secondary)] hover:text-white hover:bg-[var(--bg-hover)] font-medium"
              )}
            >
              <Icon
                className={cn("w-3.5 h-3.5", isNeobrutalism && "neo-icon-drop")}
                strokeWidth={isNeobrutalism ? 2 : 1.75}
              />
              <span className="leading-none">{item.label}</span>
            </button>
          );
        })}
      </div>

      {/* Right: Status Indicator (Network Online/Offline - Strict Monochrome) */}
      <div className="flex items-center gap-2 min-w-0 max-w-[280px] sm:max-w-[340px] justify-end">
        <div
          className={cn(
            "flex items-center gap-1.5 px-2.5 py-1 rounded-xl text-[11px] transition-all select-none",
            isOnline
              ? isNeobrutalism
                ? "bg-[#CCFF00] text-[#141413] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] font-bold"
                : "bg-[var(--bg-card)] border border-[var(--border-strong)] text-[var(--text-primary)]"
              : isNeobrutalism
              ? "bg-[#FF6B6B] text-[#141413] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] font-bold"
              : "bg-rose-600 border border-rose-600 text-white font-medium"
          )}
          title={
            isOnline
              ? t("networkConnected", "Computer is connected to the network")
              : t("networkOffline", "Computer is offline")
          }
        >
          {isOnline ? (
            <Wifi className={cn("w-3.5 h-3.5 shrink-0", isNeobrutalism ? "text-[#141413] stroke-[2.2]" : "text-[var(--text-primary)]")} />
          ) : (
            <WifiOff className="w-3.5 h-3.5 text-white shrink-0" />
          )}
          <span
            className={cn(
              "text-[11px]",
              isNeobrutalism ? "text-[#141413] font-bold" : isOnline ? "text-[var(--text-primary)]" : "text-white"
            )}
          >
            {isOnline ? t("online", "Online") : t("offline", "Offline")}
          </span>
        </div>
      </div>
    </footer>
  );
});
