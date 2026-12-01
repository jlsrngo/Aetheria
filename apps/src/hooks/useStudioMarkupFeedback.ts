import { useEffect } from "react";
import { toast } from "sonner";
import {
  MARKUP_FEEDBACK_EVENT,
  type StudioMarkupFeedbackDetail,
} from "../components/studio/preview/studioMarkupExport";

type SendChatFn = (
  prompt?: string,
  files?: Array<{ name: string; uri: string; mime?: string }>,
  mode?: "queue" | "inject"
) => void;

/**
 * Listens for dual-image visual markup feedback dispatched from StudioPreview
 * and forwards `[cleanPng, markedPng]` + structured pin coordinates into chat.
 */
export function useStudioMarkupFeedback(onSendMessage: SendChatFn): void {
  useEffect(() => {
    const handler = (ev: Event) => {
      const custom = ev as CustomEvent<StudioMarkupFeedbackDetail>;
      const detail = custom.detail;
      if (!detail || !detail.text) return;
      const files = Array.isArray(detail.files) ? detail.files : [];
      onSendMessage(detail.text, files);
      toast.success(`Markup visual (${files.length} gambar) dikirim ke Agent.`);
    };
    window.addEventListener(MARKUP_FEEDBACK_EVENT, handler);
    return () => window.removeEventListener(MARKUP_FEEDBACK_EVENT, handler);
  }, [onSendMessage]);
}
