import { memo, useState, useEffect, useCallback, useMemo } from "react";
import { Check, RefreshCw, Sparkles, Download, Layers } from "lucide-react";
import { useI18n } from "../../../lib/i18n";
import { useTheme } from "../../../lib/theme";
import { cn } from "../../../lib/utils";
import { apiFetch, API_BASE } from "../../../lib/api";
import { Dialog, DialogContent, Button } from "../../ui";

// Substituted by vite `define` at build time; see apps/vite.config.ts.
declare const __AETHERIA_COMMIT__: string;
declare const __AETHERIA_BUILD_DATE__: string;
declare const __AETHERIA_VERSION__: string;

interface AboutAetheriaModalProps {
  isOpen: boolean;
  onClose: () => void;
}

export const AboutAetheriaModal = memo(function AboutAetheriaModal({
  isOpen,
  onClose,
}: AboutAetheriaModalProps) {
  const [copied, setCopied] = useState(false);
  const [engineInfo, setEngineInfo] = useState<{
    runtime?: string;
    engine?: string;
    desktop?: string;
    engines?: string;
    os?: string;
  } | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [updateResult, setUpdateResult] = useState<{
    checked: boolean;
    hasUpdate: boolean;
    currentVersion?: string;
    latestVersion?: string;
    releaseUrl?: string;
    downloadUrl?: string;
    message?: string;
  } | null>(null);
  const [artcraftStatus, setArtcraftStatus] = useState<{
    status: string;
    has_artcraft_update: boolean;
    last_checked: string;
    apps: Array<{
      name: string;
      repo: string;
      role: string;
      repo_url: string;
      current_commit: string;
      latest_commit: string;
      latest_message: string;
      latest_date: string;
      has_update: boolean;
    }>;
  } | null>(null);
  const [checkingArtcraft, setCheckingArtcraft] = useState(false);
  const { t } = useI18n();
  const { isNeobrutalism } = useTheme();

  // Close on Escape key
  useEffect(() => {
    if (!isOpen) return;

    function handleKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        onClose();
      }
    }

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [isOpen, onClose]);

  // Dynamically load active runtime stack from backend engine-info
  useEffect(() => {
    if (!isOpen) return;

    let active = true;
    async function loadInfo() {
      try {
        const desktop = typeof window !== "undefined" ? window.aetheriaDesktop : undefined;
        if (desktop?.getEngineInfo) {
          const info = await desktop.getEngineInfo();
          if (active && info) setEngineInfo(info);
          return;
        }
        const res = await apiFetch(`${API_BASE}/desktop/engine-info`);
        if (res.ok) {
          const info = await res.json();
          if (active && info) setEngineInfo(info);
        }
      } catch {}
    }
    loadInfo();
    return () => {
      active = false;
    };
  }, [isOpen]);

  const checkForUpdates = useCallback(async () => {
    setCheckingUpdate(true);
    try {
      const res = await apiFetch(`${API_BASE}/desktop/check-updates`);
      if (res.ok) {
        const data = await res.json();
        setUpdateResult({
          checked: true,
          hasUpdate: Boolean(data.has_update),
          currentVersion: data.current_version,
          latestVersion: data.latest_version,
          releaseUrl: data.release_url,
          downloadUrl: data.download_url,
          message: data.message,
        });
      } else {
        setUpdateResult({
          checked: true,
          hasUpdate: false,
          message: "Unable to reach update server.",
        });
      }
    } catch (err: unknown) {
      setUpdateResult({
        checked: true,
        hasUpdate: false,
        message: err instanceof Error ? err.message : "Offline",
      });
    } finally {
      setCheckingUpdate(false);
    }
  }, []);

  const checkArtcraftUpdates = useCallback(async () => {
    setCheckingArtcraft(true);
    try {
      const res = await apiFetch(`${API_BASE}/desktop/check-artcraft-updates`);
      if (res.ok) {
        const data = await res.json();
        setArtcraftStatus(data);
      }
    } catch {
      // offline fallback
    } finally {
      setCheckingArtcraft(false);
    }
  }, []);

  // Automatically check for updates once when opened
  useEffect(() => {
    if (isOpen) {
      if (!updateResult && !checkingUpdate) {
        checkForUpdates();
      }
      if (!artcraftStatus && !checkingArtcraft) {
        checkArtcraftUpdates();
      }
    }
  }, [isOpen, updateResult, checkingUpdate, checkForUpdates, artcraftStatus, checkingArtcraft, checkArtcraftUpdates]);

  // Clean, modern Native Rust architecture specifications.
  // Outdated Electron/Node.js/V8 lines are completely eliminated.
  const specs = useMemo(() => {
    const desktop = typeof window !== "undefined" ? window.aetheriaDesktop : undefined;
    const sys = desktop?.getSystemInfo ? desktop.getSystemInfo() : null;
    const chromeMatch = typeof navigator !== "undefined" ? navigator.userAgent.match(/Chrome\/([0-9.]+)/) : null;
    const info = engineInfo || sys || {};

    const list = [
      { label: t("version", "Version"), value: __AETHERIA_VERSION__ },
      { label: "Commit", value: __AETHERIA_COMMIT__ },
      { label: t("buildDate", "Build Date"), value: __AETHERIA_BUILD_DATE__ },
      { label: "Runtime", value: info.runtime || "Native Rust Hybrid" },
      { label: "Desktop Shell", value: info.desktop || "Tauri v2 + Microsoft Edge WebView2" },
      { label: "AI Engine", value: info.engine || "Axum v0.7 + Tokio v1.40" },
      { label: "Core Engines", value: info.engines || "Sculta + Hullyeah + BoneDry + Jolteon + Motion Core + Material Core" },
      { label: "Web Renderer", value: `Microsoft Edge WebView2 (Chromium ${chromeMatch?.[1] || "system"})` },
      { label: "OS", value: info.os || sys?.os || "Windows_NT x64" },
      { label: t("isolation", "Isolation"), value: t("activeFolderSandbox", "Active Folder Sandbox") },
    ];

    // Filter out any empty lines or legacy unavailable placeholders
    return list.filter((item) => Boolean(item.value && !item.value.toLowerCase().includes("unavailable")));
  }, [engineInfo, isOpen, t]);

  const fullSpecsText = useMemo(() => {
    return specs.map((item) => `${item.label}: ${item.value}`).join("\n");
  }, [specs]);

  const handleCopy = useCallback(async () => {
    try {
      await navigator.clipboard.writeText(fullSpecsText);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      // Fallback for environments that restrict clipboard API
      const textarea = document.createElement("textarea");
      textarea.value = fullSpecsText;
      document.body.appendChild(textarea);
      textarea.select();
      document.execCommand("copy");
      document.body.removeChild(textarea);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    }
  }, [fullSpecsText]);

  // Strict React Hook ordering: early return after all hooks
  if (!isOpen) return null;

  return (
    <Dialog open={isOpen} onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        onClose={onClose}
        className={cn(
          "max-w-[540px] p-7 select-text transition-all",
          isNeobrutalism && "bg-[#FFF9E6] border-2 border-[#141413] shadow-[5px_5px_0px_#141413] rounded-2xl"
        )}
      >
        {/* Content layout: Left circle icon + Right content column */}
        <div className="flex items-start gap-5">
          {/* Circular info badge */}
          <div
            className={cn(
              "shrink-0 pt-0.5 select-none text-[var(--text-primary)]",
              isNeobrutalism &&
                "neo-icon-badge w-11 h-11 rounded-full bg-[#B388FF] text-[#141413] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] flex items-center justify-center pt-0"
            )}
          >
            <svg
              className={cn("w-11 h-11", isNeobrutalism && "w-6 h-6")}
              viewBox="0 0 44 44"
              fill="none"
              xmlns="http://www.w3.org/2000/svg"
            >
              {!isNeobrutalism && (
                <circle
                  cx="22"
                  cy="22"
                  r="19.5"
                  stroke="currentColor"
                  strokeWidth="2.5"
                />
              )}
              <circle cx="22" cy="14" r="2.5" fill="currentColor" />
              <rect
                x="20"
                y="18.5"
                width="4"
                height="14"
                rx="1.2"
                fill="currentColor"
              />
            </svg>
          </div>

          {/* Right column: Title, Specs, Buttons */}
          <div className="flex-1 min-w-0">
            <h2 className="text-[19px] font-semibold text-[var(--text-primary)] leading-tight mb-4 select-text">
              Nexus
            </h2>

            {/* Spec lines */}
            <div className="space-y-[3px] text-[13px] leading-[22px] select-text">
              {specs.map((item) => (
                <div key={item.label} className="break-all flex flex-wrap">
                  <span className="text-[var(--text-muted)] font-normal mr-1.5">
                    {item.label}:
                  </span>
                  <span className="text-[var(--text-secondary)] font-mono text-[12.5px]">
                    {item.value}
                  </span>
                </div>
              ))}
            </div>

            {/* Auto-Updater Status Banner */}
            <div
              className={cn(
                "mt-4 p-3 rounded-xl border text-xs flex items-center justify-between gap-3 select-none transition-all",
                isNeobrutalism
                  ? updateResult?.hasUpdate
                    ? "bg-[#CCFF00] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] text-[#141413]"
                    : "bg-[#FFFDFB] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] text-[#141413]"
                  : updateResult?.hasUpdate
                  ? "bg-[var(--bg-hover)] border-[var(--border-strong)] text-[var(--text-primary)]"
                  : "bg-[var(--bg-card)] border-[var(--border-color)] text-[var(--text-secondary)]"
              )}
            >
              <div className="flex items-center gap-2 min-w-0">
                {checkingUpdate ? (
                  <RefreshCw className="w-3.5 h-3.5 animate-spin text-[var(--text-muted)] shrink-0" />
                ) : updateResult?.hasUpdate ? (
                  <Sparkles className="w-3.5 h-3.5 text-[#141413] shrink-0" />
                ) : (
                  <Check className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                )}
                <div className="truncate">
                  {checkingUpdate ? (
                    <span className="font-medium">Checking for updates...</span>
                  ) : updateResult?.hasUpdate ? (
                    <span className="font-bold">
                      New update v{updateResult.latestVersion} available!
                    </span>
                  ) : updateResult?.checked ? (
                    <span className="font-medium">
                      Nexus is up to date ({updateResult.currentVersion || "v0.1.0"})
                    </span>
                  ) : (
                    <span className="text-[var(--text-muted)]">Automatic updates enabled</span>
                  )}
                </div>
              </div>

              {updateResult?.hasUpdate ? (
                <Button
                  type="button"
                  size="sm"
                  onClick={() => {
                    const target = updateResult.downloadUrl || updateResult.releaseUrl;
                    if (target) {
                      apiFetch(`${API_BASE}/desktop/open-url`, {
                        method: "POST",
                        headers: { "Content-Type": "application/json" },
                        body: JSON.stringify({ url: target }),
                      }).catch(() => window.open(target, "_blank"));
                    }
                  }}
                  className={cn(
                    "h-7 text-xs px-2.5 font-bold shrink-0",
                    isNeobrutalism
                      ? "bg-[#141413] text-white border border-[#141413] hover:bg-[#333]"
                      : "bg-[var(--text-primary)] text-[var(--bg-app)]"
                  )}
                >
                  <Download className="w-3 h-3 mr-1" />
                  Install Update
                </Button>
              ) : (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={checkingUpdate}
                  onClick={checkForUpdates}
                  className={cn(
                    "h-7 text-xs px-2.5 shrink-0",
                    isNeobrutalism &&
                      "bg-[#FFFDFB] text-[#141413] border border-[#141413] font-semibold hover:bg-[#F3EBE4]"
                  )}
                >
                  {checkingUpdate ? "Checking..." : "Check Now"}
                </Button>
              )}
            </div>

            {/* ArtCraft 4-Core Upstream Suite Live Tracker */}
            <div
              className={cn(
                "mt-3 p-3 rounded-xl border text-xs select-none transition-all space-y-2",
                isNeobrutalism
                  ? artcraftStatus?.has_artcraft_update
                    ? "bg-[#FED7AA] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] text-[#141413]"
                    : "bg-[#FFFDFB] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] text-[#141413]"
                  : artcraftStatus?.has_artcraft_update
                  ? "bg-[var(--bg-hover)] border-amber-500/50 text-[var(--text-primary)]"
                  : "bg-[var(--bg-card)] border-[var(--border-color)] text-[var(--text-secondary)]"
              )}
            >
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 min-w-0">
                  <Layers className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                  <span className="font-bold text-[11px] uppercase tracking-wider truncate">
                    ArtCraft Upstream (storytold)
                  </span>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <span
                    className={cn(
                      "px-1.5 py-0.2 rounded text-[10px] font-bold border",
                      artcraftStatus?.has_artcraft_update
                        ? isNeobrutalism
                          ? "bg-[#FF9F43] text-[#141413] border-[#141413]"
                          : "bg-amber-500/20 text-amber-400 border-amber-500/40"
                        : isNeobrutalism
                        ? "bg-[#CCFF00] text-[#141413] border-[#141413]"
                        : "bg-[var(--bg-hover)] text-[var(--text-primary)] border-[var(--border-strong)]"
                    )}
                  >
                    {checkingArtcraft
                      ? "Checking..."
                      : artcraftStatus?.has_artcraft_update
                      ? "Update Available"
                      : "Up to Date"}
                  </span>
                  <button
                    type="button"
                    onClick={checkArtcraftUpdates}
                    disabled={checkingArtcraft}
                    className="p-1 hover:bg-[var(--bg-hover)] rounded text-[var(--text-muted)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
                    title="Refresh ArtCraft Upstream"
                  >
                    <RefreshCw className={cn("w-3 h-3", checkingArtcraft && "animate-spin")} />
                  </button>
                </div>
              </div>

              {artcraftStatus?.apps ? (
                <div className="grid grid-cols-2 gap-1.5 pt-0.5">
                  {artcraftStatus.apps.map((app) => (
                    <div
                      key={app.name}
                      onClick={() => {
                        apiFetch(`${API_BASE}/desktop/open-url`, {
                          method: "POST",
                          headers: { "Content-Type": "application/json" },
                          body: JSON.stringify({ url: app.repo_url }),
                        }).catch(() => window.open(app.repo_url, "_blank"));
                      }}
                      className={cn(
                        "p-1.5 rounded-lg border flex items-center justify-between gap-1 cursor-pointer transition-all hover:scale-[1.01]",
                        isNeobrutalism
                          ? app.has_update
                            ? "bg-[#FDE047] border-2 border-[#141413] shadow-[1px_1px_0px_#141413] font-bold text-[#141413]"
                            : "bg-[#FFFDFB] border border-[#141413] text-[#141413]"
                          : app.has_update
                          ? "bg-[var(--bg-hover)] border-amber-500/40 text-[var(--text-primary)]"
                          : "bg-[var(--bg-app)] border-[var(--border-color)] text-[var(--text-secondary)]"
                      )}
                      title={`${app.name} (${app.repo})\nRole: ${app.role}\nCurrent: ${app.current_commit} | Latest: ${app.latest_commit}\nMessage: ${app.latest_message}\nClick to view upstream repository`}
                    >
                      <div className="min-w-0">
                        <span className="font-semibold block truncate leading-tight text-[11px]">{app.name}</span>
                        <span className="text-[9px] text-[var(--text-muted)] block truncate">{app.current_commit}</span>
                      </div>
                      {app.has_update ? (
                        <span className={cn(
                          "text-[9px] px-1 py-0.2 rounded font-bold shrink-0",
                          isNeobrutalism ? "bg-[#141413] text-white" : "bg-amber-500 text-black"
                        )}>
                          NEW
                        </span>
                      ) : (
                        <span className="font-mono text-[9px] text-[var(--text-muted)] shrink-0">ok</span>
                      )}
                    </div>
                  ))}
                </div>
              ) : (
                <p className="text-[11px] text-[var(--text-muted)]">
                  Monitoring upstream storytold repos for GridCraft, WordCraft, PdfCraft, and DeckCraft.
                </p>
              )}
            </div>

            {/* Action buttons bottom-right */}
            <div className="flex items-center justify-end gap-2.5 mt-6 select-none">
              <Button
                type="button"
                variant="outline"
                onClick={handleCopy}
                className={cn(
                  "min-w-[72px]",
                  isNeobrutalism &&
                    "bg-[#FFFDFB] text-[#141413] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] hover:bg-[#F3EBE4] font-semibold"
                )}
              >
                {copied ? (
                  <>
                    <Check className="w-3.5 h-3.5 text-[var(--text-primary)]" />
                    <span>{t("done", "Done")}</span>
                  </>
                ) : (
                  <span>{t("copy", "Copy")}</span>
                )}
              </Button>

              <Button
                type="button"
                variant="default"
                onClick={onClose}
                className={cn(
                  "min-w-[58px]",
                  isNeobrutalism &&
                    "bg-[#CCFF00] text-[#141413] border-2 border-[#141413] shadow-[2px_2px_0px_#141413] font-bold hover:bg-[#B388FF]"
                )}
              >
                {t("done", "OK")}
              </Button>
            </div>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
});
