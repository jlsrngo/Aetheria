import { RefObject, useState, useMemo, useCallback, useEffect, useLayoutEffect, useRef, memo } from "react";
import { AetheriaLogo } from "../common/AetheriaLogo";
import {
  ChevronUp,
  PanelRightOpen,
} from "lucide-react";
import { LiveExecutionBadge, LiveStatusData } from "./LiveExecutionBadge";
import { LiveMirrorCard } from "./LiveMirrorCard";
import { LiveDocumentPreview } from "./LiveDocumentPreview";
import { Message, SubagentTrackState } from "./chat/types";
import type { ChatScrollMetrics } from "./chat/chatScrollUtils";
import { ChatMessageBubble } from "./chat/ChatMessageBubble";
import { ChatInputBox } from "./chat/ChatInputBox";
import { ChatQueuedPrompts } from "./chat/ChatQueuedPrompts";
import type { QueuedPromptItem } from "./chat/queuedPrompts";
import { ChatImageLightbox } from "./chat/ChatImageLightbox";
import { SubagentActivityBar } from "./chat/SubagentActivityBar";
import { WorkstationRightChatHeader, SleekRobotIcon } from "./chat/WorkstationRightChatHeader";
import { useStudioMarkupFeedback } from "../../hooks/useStudioMarkupFeedback";

const INITIAL_VISIBLE_CHAT_MESSAGES = 20;
const LOAD_OLDER_STEP = 20;

interface Workspace {
  id: string;
  name: string;
  rootPath: string | null;
  status: string;
}

export interface WorkstationRightChatProps {
  collapsed: boolean;
  onClose: () => void;
  chatMessages: Message[];
  optimisticMessages: Message[];
  subagentTracks?: SubagentTrackState[];
  liveStatus: LiveStatusData | null;
  messagesEndRef: RefObject<HTMLDivElement | null>;
  onChatScrollPosition?: (metrics: ChatScrollMetrics) => void;
  activeWorkspace: Workspace | null;
  isStreaming: boolean;
  onSendMessage: (
    prompt?: string,
    files?: Array<{ name: string; uri: string; mime?: string }>,
    mode?: "queue" | "inject"
  ) => void;
  width?: string | number;
  files?: Array<{ name: string }>;
  queuedPrompts?: QueuedPromptItem[];
  onRemoveQueuedPrompt?: (index: number) => void;
  onInjectQueuedPrompt?: (index: number) => void;
  onSearchSection?: () => void;
  reasoningEffort?: string;
  setReasoningEffort?: (effort: string) => void;
  effortOptions?: string[];
  activeModel?: { providerID: string; id: string };
  modelOptions?: Array<{ id: string; name: string }>;
  onSelectModel?: (model: { id: string; name: string }) => void;
  onNewChat?: () => void;
  onCancelStream?: () => void;
  onAnswerQuestion?: (requestId: string, selectedAnswer: string) => void;
  onCompactSession?: () => void;
  isCompacting?: boolean;
  isCompacted?: boolean;
  activeChatId?: string;
  onSelectSession?: (chatId: string) => void;
  onImportImageToSketch?: (image: { name: string; url: string }) => void;
}

export const WorkstationRightChat = memo(function WorkstationRightChat({
  collapsed,
  onClose,
  chatMessages,
  optimisticMessages,
  subagentTracks = [],
  liveStatus,
  messagesEndRef,
  onChatScrollPosition,
  isStreaming,
  onSendMessage,
  width = 320,
  files = [],
  queuedPrompts = [],
  onRemoveQueuedPrompt,
  onInjectQueuedPrompt,
  onSearchSection,
  reasoningEffort = "",
  setReasoningEffort,
  effortOptions = [] as string[],
  activeModel,
  modelOptions = [] as Array<{ id: string; name: string }>,
  onSelectModel,
  onNewChat,
  onCancelStream,
  onAnswerQuestion,
  onCompactSession,
  isCompacting,
  isCompacted,
  activeChatId,
  onSelectSession,
  onImportImageToSketch,
}: WorkstationRightChatProps) {
  // CRITICAL: React Rules of Hooks - all hooks declared unconditionally at top
  const [lightboxUrl, setLightboxUrl] = useState<string | null>(null);
  const [visibleLimit, setVisibleLimit] = useState<number>(INITIAL_VISIBLE_CHAT_MESSAGES);
  const messagesContainerRef = useRef<HTMLDivElement>(null);
  const pendingPrependScrollHeightRef = useRef<number | null>(null);
  const [showThinking, setShowThinking] = useState<boolean>(() => {
    const saved = localStorage.getItem("aetheria_show_thinking");
    if (saved !== null) return saved === "true";
    return true;
  });

  useStudioMarkupFeedback(onSendMessage);

  // Reset visible window to 20 whenever user switches chat sessions
  useEffect(() => {
    setVisibleLimit(INITIAL_VISIBLE_CHAT_MESSAGES);
  }, [activeChatId]);

  const handlePreviewImage = useCallback((url: string) => {
    setLightboxUrl(url);
  }, []);

  const handleResend = useCallback(
    (content: string) => {
      onSendMessage(content);
    },
    [onSendMessage]
  );

  const allMessages = useMemo(() => {
    if (!optimisticMessages || optimisticMessages.length === 0) {
      return chatMessages;
    }
    const result: Message[] = [...chatMessages];
    const seenIds = new Set(chatMessages.map((m) => m.id));

    const lastPersistedUser = [...chatMessages].reverse().find((m) => m.role === "user");
    const lastPersistedAsst = [...chatMessages].reverse().find((m) => m.role === "assistant");

    for (const opt of optimisticMessages) {
      if (seenIds.has(opt.id)) continue;
      const optText = (opt.content || "").trim();
      const optReasoning = (opt.reasoning || "").trim();

      // 1. User message: deduplicate only if the latest persisted user message matches exact content
      if (opt.role === "user") {
        const lastUserText = (lastPersistedUser?.content || "").trim();
        if (optText.length > 0 && lastUserText === optText) continue;
        result.push(opt);
        continue;
      }

      // 2. Assistant message: while actively streaming, ALWAYS keep the active assistant bubble so thinking and tokens stream live!
      if (isStreaming) {
        result.push(opt);
        continue;
      }

      // 3. When streaming has finished, deduplicate if the latest persisted assistant message has matching content or reasoning
      const lastAsstText = (lastPersistedAsst?.content || "").trim();
      const lastAsstReasoning = (lastPersistedAsst?.reasoning || "").trim();
      if (lastAsstText.length > 0) {
        if (optText.length > 0 && lastAsstText === optText) continue;
        if (optReasoning.length > 0 && lastAsstReasoning.length > 0 && lastAsstReasoning === optReasoning) continue;
      }

      result.push(opt);
    }
    return result;
  }, [chatMessages, optimisticMessages, isStreaming]);

  const hiddenCount = Math.max(0, allMessages.length - visibleLimit);
  const visibleMessages = useMemo(() => {
    if (allMessages.length <= visibleLimit) return allMessages;
    return allMessages.slice(allMessages.length - visibleLimit);
  }, [allMessages, visibleLimit]);

  const handleLoadOlderMessages = useCallback(() => {
    const container = messagesContainerRef.current;
    if (container && pendingPrependScrollHeightRef.current === null) {
      pendingPrependScrollHeightRef.current = container.scrollHeight;
    }
    setVisibleLimit((prev) => prev + LOAD_OLDER_STEP);
  }, []);

  useLayoutEffect(() => {
    const prevHeight = pendingPrependScrollHeightRef.current;
    const container = messagesContainerRef.current;
    if (prevHeight === null || !container) return;
    pendingPrependScrollHeightRef.current = null;
    const heightDelta = container.scrollHeight - prevHeight;
    if (heightDelta > 0) {
      container.scrollTop += heightDelta;
    }
  }, [visibleLimit]);

  const handleScrollContainer = useCallback(
    (e: React.UIEvent<HTMLDivElement>) => {
      const el = e.currentTarget;
      onChatScrollPosition?.({
        scrollHeight: el.scrollHeight,
        scrollTop: el.scrollTop,
        clientHeight: el.clientHeight,
      });
      if (hiddenCount <= 0) return;
      if (el.scrollTop <= 48) {
        handleLoadOlderMessages();
      }
    },
    [hiddenCount, onChatScrollPosition, handleLoadOlderMessages]
  );

  if (collapsed) {
    return (
      <aside className="w-10 bg-[var(--bg-panel)] border-l border-[var(--border-color)] flex flex-col items-center py-2.5 shrink-0 select-none transition-colors duration-150">
        <button
          type="button"
          onClick={onClose}
          className="w-6 h-6 rounded-md bg-[var(--bg-card)] border border-[var(--border-color)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center justify-center transition-colors cursor-pointer"
          title="Open Chat Panel"
        >
          <PanelRightOpen className="w-3.5 h-3.5 text-[var(--text-primary)]" strokeWidth={1.8} />
        </button>
        <button
          type="button"
          onClick={onClose}
          className="mt-2 w-6 h-6 rounded-md bg-[var(--bg-card)] border border-[var(--border-color)] text-[#f97316] hover:bg-[var(--bg-hover)] flex items-center justify-center transition-colors cursor-pointer"
          title="AI Video Agent"
        >
          <SleekRobotIcon className="w-3.5 h-3.5" />
        </button>
      </aside>
    );
  }

  return (
    <aside
      className="relative bg-[var(--bg-panel)] border-l border-[var(--border-color)] flex flex-col h-full shrink-0 select-text overflow-hidden transition-colors duration-150"
      style={{ width: width || 320 }}
    >
      {/* Panel Header */}
      <WorkstationRightChatHeader
        activeChatId={activeChatId}
        onSelectSession={onSelectSession}
        onNewChat={onNewChat}
        onCompactSession={onCompactSession}
        isCompacting={isCompacting}
        isCompacted={isCompacted}
        onClose={onClose}
      />

      {/* Messages List Area */}
      <div
        ref={messagesContainerRef}
        onScroll={handleScrollContainer}
        className="flex-1 overflow-y-auto overflow-x-hidden py-1 font-sans text-xs min-w-0"
      >
        {allMessages.length === 0 && !isStreaming ? (
          <div className="h-full flex flex-col items-center justify-center text-center p-4 select-none">
            <div className="w-10 h-10 rounded-full bg-[var(--bg-card)] flex items-center justify-center mb-3 border border-[var(--border-color)]">
              <AetheriaLogo size={20} className="text-[var(--text-muted)]" />
            </div>
            <p className="text-xs font-medium text-[var(--text-primary)] mb-1">Nexus Video Agent</p>
            <p className="text-[11px] text-[var(--text-muted)] max-w-[200px]">
              Describe the video composition, layers, or animations you want to generate.
            </p>
          </div>
        ) : (
          <>
            {hiddenCount > 0 && (
              <div className="flex justify-center pt-1 pb-2">
                <button
                  type="button"
                  onClick={handleLoadOlderMessages}
                  className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full text-[11px] font-medium text-[var(--text-muted)] hover:text-[var(--text-primary)] bg-[var(--bg-card)] hover:bg-[var(--bg-hover)] border border-[var(--border-color)] transition-colors cursor-pointer"
                >
                  <ChevronUp className="w-3.5 h-3.5" />
                  <span>
                    Show {Math.min(LOAD_OLDER_STEP, hiddenCount)} older messages ({hiddenCount} hidden)
                  </span>
                </button>
              </div>
            )}
            {visibleMessages.map((msg, idx) => {
              const isUser = msg.role === "user";
              const isMsgStreaming = isStreaming && !isUser && idx === visibleMessages.length - 1;

              return (
                <ChatMessageBubble
                  key={msg.id || idx}
                  msg={msg}
                  isUser={isUser}
                  isStreaming={isMsgStreaming}
                  showThinking={showThinking}
                  onPreviewImage={handlePreviewImage}
                  onImportImageToSketch={onImportImageToSketch}
                  onResend={handleResend}
                  onAnswerQuestion={onAnswerQuestion}
                />
              );
            })}
          </>
        )}

        {/* Live Execution Telemetry & Mirror Card */}
        {isStreaming && (
          <div className="w-full px-3 py-2.5 space-y-2 border-b border-[var(--border-color)]">
            <LiveExecutionBadge status={liveStatus} />
            <LiveDocumentPreview status={liveStatus} />
            <LiveMirrorCard
              screenshotUrl={liveStatus?.screenshot || ""}
              timestamp={liveStatus?.timestamp}
            />
          </div>
        )}

        <div ref={messagesEndRef} />
      </div>

      {/* Input Prompt Box & Queued Messages Card Area */}
      <div className="p-3 bg-[var(--bg-panel)] border-t border-[var(--border-color)] shrink-0 select-none transition-colors duration-150">
        <SubagentActivityBar tracks={subagentTracks} />
        <ChatQueuedPrompts
          queuedPrompts={queuedPrompts}
          onRemoveQueuedPrompt={onRemoveQueuedPrompt}
          onInjectQueuedPrompt={onInjectQueuedPrompt}
        />

        <ChatInputBox
          files={files}
          isStreaming={isStreaming}
          onSendMessage={onSendMessage}
          onCancelStream={onCancelStream}
          onSearchSection={onSearchSection}
          onNewChat={onNewChat}
          reasoningEffort={reasoningEffort}
          setReasoningEffort={setReasoningEffort}
          effortOptions={effortOptions}
          activeModel={activeModel}
          modelOptions={modelOptions}
          onSelectModel={onSelectModel}
          showThinking={showThinking}
          setShowThinking={setShowThinking}
          onPreviewImage={handlePreviewImage}
          onCompactSession={onCompactSession}
        />
      </div>

      {/* Scoped Chat-Only Image Preview Modal */}
      <ChatImageLightbox url={lightboxUrl} onClose={() => setLightboxUrl(null)} />
    </aside>
  );
});
