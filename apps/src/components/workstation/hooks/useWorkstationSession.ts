import { useState, useEffect, useRef, useCallback, useMemo } from "react";
import { useSearchParams } from "react-router-dom";
import { toast } from "sonner";
import { getSession, listSessions } from "../../../lib/engine";

export interface WorkspaceFolder {
  id: string;
  name: string;
  rootPath: string;
  status: string;
}

interface UseWorkstationSessionOptions {
  isWorkstationRoute: boolean;
}

export function useWorkstationSession({ isWorkstationRoute }: UseWorkstationSessionOptions) {
  const [searchParams, setSearchParams] = useSearchParams();
  const urlChatId = searchParams.get("chatId") || "";

  const [activeFolder, setActiveFolder] = useState<string>(() => {
    return (
      searchParams.get("folder") ||
      localStorage.getItem("aetheria_active_folder") ||
      ""
    );
  });

  const activeFolderName = useMemo(() => {
    if (!activeFolder) return "";
    return activeFolder.split(/[\\/]/).filter(Boolean).pop() || activeFolder;
  }, [activeFolder]);

  const activeWorkspace = useMemo<WorkspaceFolder | null>(
    () =>
      activeFolder
        ? { id: "active-folder", name: activeFolderName, rootPath: activeFolder, status: "ready" }
        : null,
    [activeFolder, activeFolderName]
  );

  const [activeChatId, setActiveChatId] = useState<string>(() => {
    if (urlChatId && urlChatId.startsWith("ses_")) return urlChatId;
    const initialFolder =
      searchParams.get("folder") || localStorage.getItem("aetheria_active_folder") || "";
    if (initialFolder) {
      const folderChat = localStorage.getItem(`aetheria_active_chat_id_${initialFolder}`) || "";
      if (folderChat.startsWith("ses_")) return folderChat;
      return "";
    }
    const globalChat = localStorage.getItem("aetheria_active_chat_id") || "";
    return globalChat.startsWith("ses_") ? globalChat : "";
  });

  useEffect(() => {
    let isCancelled = false;
    listSessions({ directory: activeFolder || undefined, limit: 1 })
      .then((sessions) => {
        if (isCancelled || !sessions || sessions.length === 0) return;
        const latest = sessions[0];
        if (latest && latest.id && latest.id.startsWith("ses_")) {
          if (!activeChatId) {
            setActiveChatId(latest.id);
            localStorage.setItem("aetheria_active_chat_id", latest.id);
          }
          if (latest.directory && !activeFolder) {
            setActiveFolder(latest.directory);
            localStorage.setItem("aetheria_active_folder", latest.directory);
          }
          if (activeFolder) {
            localStorage.setItem(`aetheria_active_chat_id_${activeFolder}`, latest.id);
          }
        }
      })
      .catch(() => { });
    return () => {
      isCancelled = true;
    };
  }, [activeFolder, activeChatId]);

  useEffect(() => {
    if (!activeChatId || !activeFolder) return;
    let isCancelled = false;
    getSession(activeChatId)
      .then((sess) => {
        if (isCancelled) return;
        const sessObj = sess as { directory?: string; location?: { directory?: string } } | null;
        const sessDir = (
          sessObj?.directory ||
          sessObj?.location?.directory ||
          ""
        )
          .toLowerCase()
          .replace(/\\/g, "/")
          .replace(/\/+/g, "/");
        const curDir = activeFolder.toLowerCase().replace(/\\/g, "/").replace(/\/+/g, "/");
        if (sessDir && curDir && sessDir !== curDir) {
          console.warn(
            `[useWorkstationSession] Isolation mismatch: Session ${activeChatId} (${sessDir}) does not belong to active folder (${curDir}). Resetting.`
          );
          setActiveChatId("");
          localStorage.removeItem("aetheria_active_chat_id");
        }
      })
      .catch(() => { });
    return () => {
      isCancelled = true;
    };
  }, [activeChatId, activeFolder]);

  const activeFolderRef = useRef(activeFolder);
  activeFolderRef.current = activeFolder;
  const activeChatIdRef = useRef(activeChatId);
  activeChatIdRef.current = activeChatId;

  const isUpdatingUrlFromStateRef = useRef(false);

  const openFolder = useCallback(
    (folderPath: string, preferredChatId?: string) => {
      const cleanPath = (folderPath || "").trim();
      if (!cleanPath) return;

      activeFolderRef.current = cleanPath;
      setActiveFolder(cleanPath);
      localStorage.setItem("aetheria_active_folder", cleanPath);

      const savedFolderSession =
        localStorage.getItem(`aetheria_active_chat_id_${cleanPath}`) || "";
      const nextChatId =
        preferredChatId && preferredChatId.startsWith("ses_")
          ? preferredChatId
          : savedFolderSession.startsWith("ses_")
            ? savedFolderSession
            : "";

      activeChatIdRef.current = nextChatId;
      setActiveChatId(nextChatId);
      if (nextChatId) {
        localStorage.setItem("aetheria_active_chat_id", nextChatId);
        localStorage.setItem(`aetheria_active_chat_id_${cleanPath}`, nextChatId);
      } else {
        localStorage.removeItem("aetheria_active_chat_id");
      }

      isUpdatingUrlFromStateRef.current = true;
      setSearchParams(
        (prev) => {
          const next = new URLSearchParams(prev);
          next.set("folder", cleanPath);
          if (nextChatId) {
            next.set("chatId", nextChatId);
          } else {
            next.delete("chatId");
          }
          if (next.has("openFolder")) {
            next.delete("openFolder");
          }
          return next;
        },
        { replace: true }
      );

      window.dispatchEvent(new Event("aetheria-folder-change"));
      window.dispatchEvent(new Event("aetheria-session-change"));
    },
    [setSearchParams]
  );

  useEffect(() => {
    if (!isWorkstationRoute) return;

    if (activeFolder) {
      localStorage.setItem("aetheria_active_folder", activeFolder);
    }

    if (activeChatId && activeChatId.startsWith("ses_")) {
      localStorage.setItem("aetheria_active_chat_id", activeChatId);
      if (activeFolder) {
        localStorage.setItem(`aetheria_active_chat_id_${activeFolder}`, activeChatId);
      }
    } else {
      localStorage.removeItem("aetheria_active_chat_id");
      if (activeFolder) {
        localStorage.removeItem(`aetheria_active_chat_id_${activeFolder}`);
      }
    }

    const currentUrlFolder = searchParams.get("folder") || searchParams.get("openFolder") || "";
    const currentUrlChatId = searchParams.get("chatId") || "";

    if (currentUrlFolder && currentUrlFolder !== activeFolder) {
      return;
    }

    const targetFolder = activeFolder || "";
    const targetChatId = activeChatId && activeChatId.startsWith("ses_") ? activeChatId : "";

    if (currentUrlFolder === targetFolder && currentUrlChatId === targetChatId) {
      return;
    }

    isUpdatingUrlFromStateRef.current = true;
    setSearchParams(
      (prev) => {
        const next = new URLSearchParams(prev);
        if (targetFolder) next.set("folder", targetFolder);
        else next.delete("folder");

        if (targetChatId) next.set("chatId", targetChatId);
        else next.delete("chatId");

        if (next.has("openFolder")) next.delete("openFolder");

        if (next.toString() === prev.toString()) return prev;
        return next;
      },
      { replace: true }
    );
  }, [isWorkstationRoute, activeFolder, activeChatId, searchParams, setSearchParams]);

  useEffect(() => {
    if (!isWorkstationRoute) return;
    if (isUpdatingUrlFromStateRef.current) {
      isUpdatingUrlFromStateRef.current = false;
      return;
    }

    const targetFolder = searchParams.get("folder") || searchParams.get("openFolder") || "";
    const targetChatId = searchParams.get("chatId") || "";

    if (targetFolder && targetFolder !== activeFolderRef.current) {
      openFolder(targetFolder, targetChatId);
    } else if (targetChatId !== activeChatIdRef.current) {
      if (!targetChatId || targetChatId.startsWith("ses_")) {
        activeChatIdRef.current = targetChatId;
        setActiveChatId(targetChatId);
      }
    }
  }, [isWorkstationRoute, searchParams, openFolder]);

  useEffect(() => {
    function handleFolderChange() {
      const saved = localStorage.getItem("aetheria_active_folder") || "";
      if (saved && saved !== activeFolderRef.current) {
        const savedSession = localStorage.getItem("aetheria_active_chat_id") || "";
        openFolder(saved, savedSession);
      }
    }
    function handleSessionChange() {
      const saved = localStorage.getItem("aetheria_active_chat_id") || "";
      if (saved !== activeChatIdRef.current && (!saved || saved.startsWith("ses_"))) {
        activeChatIdRef.current = saved;
        setActiveChatId(saved);
      }
    }
    window.addEventListener("aetheria-folder-change", handleFolderChange);
    window.addEventListener("aetheria-session-change", handleSessionChange);
    return () => {
      window.removeEventListener("aetheria-folder-change", handleFolderChange);
      window.removeEventListener("aetheria-session-change", handleSessionChange);
    };
  }, [openFolder]);

  const handleCloseFolderAction = useCallback(() => {
    localStorage.removeItem("aetheria_active_folder");
    localStorage.removeItem("aetheria_active_chat_id");
    activeFolderRef.current = "";
    activeChatIdRef.current = "";
    setActiveFolder("");
    setActiveChatId("");
    isUpdatingUrlFromStateRef.current = true;
    setSearchParams(
      (prev) => {
        const next = new URLSearchParams(prev);
        next.delete("folder");
        next.delete("chatId");
        next.delete("openFolder");
        return next;
      },
      { replace: true }
    );
    window.dispatchEvent(new Event("aetheria-folder-change"));
    window.dispatchEvent(new Event("aetheria-session-change"));
    toast.info("Folder closed. Agent is now in sandbox mode.");
  }, [setSearchParams]);

  const handleSelectSessionAction = useCallback((chatId: string) => {
    setActiveChatId(chatId);
  }, []);

  return {
    activeFolder,
    setActiveFolder,
    activeFolderName,
    activeWorkspace,
    activeChatId,
    setActiveChatId,
    openFolder,
    handleCloseFolderAction,
    handleSelectSessionAction,
  };
}
