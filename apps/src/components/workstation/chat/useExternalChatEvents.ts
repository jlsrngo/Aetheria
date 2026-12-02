import { useEffect } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Message } from "./types";
import { LiveStatusData, StepItem, formatToolStepLabel } from "../LiveExecutionBadge";
import { subscribeEvents, mapEngineEvent, isSessionActive } from "../../../lib/engine";
import { EngineEventData } from "../../../types/desktop";
import { dispatchCompletionNotification } from "./chatDiagnostics";

interface UseExternalChatEventsOptions {
  activeChatId: string;
  activeFolder?: string;
  isStreaming: boolean;
  isLocalSendingRef: React.MutableRefObject<boolean>;
  isCompactingRef: React.MutableRefObject<boolean>;
  isStreamingRef: React.MutableRefObject<boolean>;
  setStreamingState: (val: boolean) => void;
  setLiveStatus: React.Dispatch<React.SetStateAction<LiveStatusData | null>>;
  setOptimisticMessages: React.Dispatch<React.SetStateAction<Message[]>>;
  refetchFiles: () => void;
  reloadOpenTabsContent: () => void;
  chatMessages: Message[];
}

export function useExternalChatEvents({
  activeChatId,
  activeFolder,
  isStreaming,
  isLocalSendingRef,
  isCompactingRef,
  isStreamingRef,
  setStreamingState,
  setLiveStatus,
  setOptimisticMessages,
  refetchFiles,
  reloadOpenTabsContent,
  chatMessages,
}: UseExternalChatEventsOptions) {
  const queryClient = useQueryClient();

  // 1. Persistent background SSE event listener for the active session (captures external prompts)
  useEffect(() => {
    if (!activeChatId) return;

    const abortCtrl = new AbortController();
    let extSteps: StepItem[] = [];
    let extReasoning = "";
    let extText = "";
    let extStartTime = 0;
    const extAssistantId = `ext-asst-${activeChatId}`;

    subscribeEvents(
      (rawEvent) => {
        const event = mapEngineEvent(rawEvent, activeChatId);
        if (!event) return;
        const evData =
          typeof event.data === "object" && event.data !== null ? event.data : undefined;
        const strData = typeof event.data === "string" ? event.data : "";

        // Session title/metadata updates must ALWAYS be processed, even during local streaming!
        if (event.type === "session_updated" || event.type === "session.updated") {
          const sTitle = evData?.title;
          const sId = evData?.sessionID || evData?.sessionId || activeChatId;
          if (sTitle) {
            window.dispatchEvent(
              new CustomEvent("aetheria:session-updated", {
                detail: { sessionId: sId, title: sTitle },
              })
            );
          }
          return;
        }

        if (isLocalSendingRef.current || isCompactingRef.current) return;

        if (event.type === "open_document_app" || event.type === "open_app") {
          const evProps = (event as { properties?: EngineEventData }).properties;
          const app = evData?.app || evProps?.app;
          const title = evData?.title || evProps?.title;
          const path =
            evData?.path ||
            evData?.filePath ||
            evProps?.path ||
            evProps?.filePath;
          const content = evData?.content || evProps?.content;
          if (app) {
            window.dispatchEvent(
              new CustomEvent("aetheria:open-app", {
                detail: { app, title, path, content },
              })
            );
          }
          return;
        }

        if (event.type === "session_busy" || event.type === "thinking") {
          if (!isStreamingRef.current) {
            setStreamingState(true);
            extStartTime = Date.now();
            extSteps = [];
            extReasoning = "";
            extText = "";
            queryClient.invalidateQueries({ queryKey: ["chat-messages", activeChatId] });
          }
          setLiveStatus({
            type: "thinking",
            preview: strData || "Analyzing request & documents...",
          });
        } else if (event.type === "reasoning_delta" && strData) {
          if (!isStreamingRef.current) {
            setStreamingState(true);
            if (!extStartTime) extStartTime = Date.now();
            queryClient.invalidateQueries({ queryKey: ["chat-messages", activeChatId] });
          }
          extReasoning += strData;
          const elapsed = extStartTime
            ? Math.max(1, Math.round((Date.now() - extStartTime) / 1000))
            : 1;
          setOptimisticMessages([
            {
              id: extAssistantId,
              role: "assistant",
              content: extText,
              reasoning: extReasoning,
              executionSteps: extSteps.length > 0 ? [...extSteps] : undefined,
              thoughtSec: elapsed,
              createdAt: new Date().toISOString(),
            },
          ]);
        } else if (event.type === "tool_start" || event.type === "tool_preparing") {
          if (!isStreamingRef.current) {
            setStreamingState(true);
            if (!extStartTime) extStartTime = Date.now();
            queryClient.invalidateQueries({ queryKey: ["chat-messages", activeChatId] });
          }
          const toolName = evData?.toolName || "action";
          const label = formatToolStepLabel(
            toolName,
            evData?.args || evData?.input,
            false
          );
          setLiveStatus({
            type: "tool_start",
            toolName,
            preview: label,
          });

          const stepId = evData?.callID || `ext-tool-${extSteps.length}`;
          const existingStep = extSteps.find((s) => s.id === stepId);
          if (!existingStep) {
            extSteps.push({
              id: stepId,
              label,
              status: "running",
              iconType: "tool",
              toolName,
            });
          }

          const elapsed = extStartTime
            ? Math.max(1, Math.round((Date.now() - extStartTime) / 1000))
            : 1;
          setOptimisticMessages([
            {
              id: extAssistantId,
              role: "assistant",
              content: extText,
              reasoning: extReasoning,
              executionSteps: [...extSteps],
              thoughtSec: elapsed,
              createdAt: new Date().toISOString(),
            },
          ]);
        } else if (event.type === "tool_live_status") {
          const stepId = evData?.callID;
          if (stepId) {
            const st = extSteps.find((s) => s.id === stepId);
            if (st) {
              st.status = "completed";
              const rawInput = evData?.args || evData?.input;
              if (rawInput) {
                st.label = formatToolStepLabel(
                  st.toolName || evData?.toolName || "action",
                  rawInput,
                  true
                );
              } else if (st.label) {
                st.label = st.label
                  .replace(/^Reading\b/i, "Explored")
                  .replace(/^Editing\b/i, "Edited")
                  .replace(/^Writing\b/i, "Created")
                  .replace(/^Running\b/i, "Executed");
              }
            }
          }
          const toolName = evData?.toolName || "action";
          setLiveStatus({
            type: "tool_live_status",
            toolName,
            preview: evData?.preview || `Completed ${toolName}`,
          });

          const elapsed = extStartTime
            ? Math.max(1, Math.round((Date.now() - extStartTime) / 1000))
            : 1;
          setOptimisticMessages([
            {
              id: extAssistantId,
              role: "assistant",
              content: extText,
              reasoning: extReasoning,
              executionSteps: [...extSteps],
              thoughtSec: elapsed,
              createdAt: new Date().toISOString(),
            },
          ]);
          refetchFiles();
          reloadOpenTabsContent();
        } else if (event.type === "text_delta" && strData) {
          if (!isStreamingRef.current) {
            setStreamingState(true);
            if (!extStartTime) extStartTime = Date.now();
          }
          extText += strData;
          const elapsed = extStartTime
            ? Math.max(1, Math.round((Date.now() - extStartTime) / 1000))
            : 1;
          setOptimisticMessages([
            {
              id: extAssistantId,
              role: "assistant",
              content: extText,
              reasoning: extReasoning,
              executionSteps: extSteps.length > 0 ? [...extSteps] : undefined,
              thoughtSec: elapsed,
              createdAt: new Date().toISOString(),
            },
          ]);
        } else if (event.type === "done" || event.type === "error") {
          // Trailing done events (step.ended -> session.status idle -> session.idle) that arrive
          // after a local turn already finalized must be ignored entirely (prevents notification loops).
          if (extStartTime === 0 && !isStreamingRef.current) return;
          if (
            event.type === "done" &&
            extStartTime > 0 &&
            (extText.trim().length > 0 || extSteps.length > 0)
          ) {
            const toolsCount = extSteps.filter((s) => s.iconType === "tool").length;
            dispatchCompletionNotification({
              toolsCount,
              steps: extSteps,
              responseText: extText,
            });
          }
          setStreamingState(false);
          setLiveStatus(null);
          setOptimisticMessages([]);
          extSteps = [];
          extReasoning = "";
          extText = "";
          extStartTime = 0;
          queryClient.invalidateQueries({ queryKey: ["chat-messages", activeChatId] });
          refetchFiles();
          reloadOpenTabsContent();
        }
      },
      abortCtrl.signal,
      activeFolder || undefined
    );

    if (!isLocalSendingRef.current && !isStreamingRef.current) {
      isSessionActive(activeChatId)
        .then((active) => {
          if (
            active &&
            !abortCtrl.signal.aborted &&
            !isStreamingRef.current &&
            !isLocalSendingRef.current
          ) {
            setStreamingState(true);
            extStartTime = Date.now();
            setLiveStatus({
              type: "thinking",
              preview: "Processing document tasks...",
            });
          }
        })
        .catch(() => {});
    }

    return () => {
      abortCtrl.abort();
    };
  }, [
    activeChatId,
    activeFolder,
    queryClient,
    refetchFiles,
    reloadOpenTabsContent,
    setStreamingState,
    isLocalSendingRef,
    isCompactingRef,
    isStreamingRef,
    setLiveStatus,
    setOptimisticMessages,
  ]);

  // 2. External stream watchdog & fallback poller
  useEffect(() => {
    if (!isStreaming || isLocalSendingRef.current || !activeChatId) return;

    const interval = setInterval(async () => {
      try {
        const active = await isSessionActive(activeChatId);
        if (!active && isStreamingRef.current && !isLocalSendingRef.current) {
          setStreamingState(false);
          setLiveStatus(null);
          setOptimisticMessages([]);
          queryClient.invalidateQueries({ queryKey: ["chat-messages", activeChatId] });
          refetchFiles();
          reloadOpenTabsContent();
        }
      } catch {}
    }, 2500);

    return () => clearInterval(interval);
  }, [
    isStreaming,
    activeChatId,
    queryClient,
    refetchFiles,
    reloadOpenTabsContent,
    setStreamingState,
    isLocalSendingRef,
    isStreamingRef,
    setLiveStatus,
    setOptimisticMessages,
  ]);

  // 3. Auto-detect in-flight prompt if last message is a recent user message without assistant reply
  useEffect(() => {
    if (
      isStreaming ||
      isLocalSendingRef.current ||
      !activeChatId ||
      chatMessages.length === 0
    )
      return;
    const lastMsg = chatMessages[chatMessages.length - 1];
    if (lastMsg && lastMsg.role === "user" && lastMsg.delivery !== "steer") {
      const now = Date.now();
      const msgTime = lastMsg.createdAt ? new Date(lastMsg.createdAt).getTime() : 0;
      if (msgTime && now - msgTime < 120000) {
        if (now - msgTime < 30000 && !isStreamingRef.current) {
          setStreamingState(true);
          setLiveStatus({
            type: "thinking",
            preview: "Thinking...",
          });
        }
        isSessionActive(activeChatId)
          .then((active) => {
            if (active && !isStreamingRef.current && !isLocalSendingRef.current) {
              setStreamingState(true);
              setLiveStatus({
                type: "thinking",
                preview: "Aetheria is processing...",
              });
            } else if (
              !active &&
              now - msgTime >= 30000 &&
              isStreamingRef.current &&
              !isLocalSendingRef.current
            ) {
              setStreamingState(false);
              setLiveStatus(null);
            }
          })
          .catch(() => {});
      }
    }
  }, [chatMessages, isStreaming, activeChatId, setStreamingState, isLocalSendingRef, isStreamingRef, setLiveStatus]);
}
