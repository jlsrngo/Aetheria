import { Message, MessagePart, QuestionData, QuestionInfo, SubagentNoticeItem } from "./types";
import { resolveSubagentDisplayTitle } from "./studioTrackUtils";
import { StepItem, formatToolStepLabel } from "../LiveExecutionBadge";

interface RawEngineTime {
  created?: number;
  updated?: number;
  completed?: number;
  start?: number;
  end?: number;
}

interface RawToolState {
  status?: string;
  input?: Record<string, unknown>;
  error?: unknown;
  metadata?: { blocked?: boolean };
  structured?: { answers?: string[][] };
  content?: Array<{ text?: string }>;
}

interface RawEnginePart {
  id?: string;
  type?: string;
  text?: string;
  name?: string;
  tool?: string;
  input?: Record<string, unknown>;
  args?: Record<string, unknown>;
  error?: unknown;
  time?: RawEngineTime;
  time_created?: number;
  time_updated?: number;
  state?: RawToolState;
  toolInvocation?: {
    toolName?: string;
    args?: Record<string, unknown>;
  };
}

interface RawQuestionOption {
  label?: string;
  text?: string;
  name?: string;
  value?: string;
  description?: string;
}

interface RawQuestionInput {
  header?: string;
  question?: string;
  multiple?: boolean;
  custom?: boolean;
  options?: Array<string | RawQuestionOption>;
}

interface RawFileAttachment {
  name?: string;
  filename?: string;
  uri?: string;
  url?: string;
  mime?: string;
  mediaType?: string;
  description?: string;
}

export interface RawEngineMessage {
  id?: string;
  isRustMapped?: boolean;
  type?: string;
  role?: string;
  agent?: string;
  mode?: string;
  summary?: boolean;
  info?: { summary?: boolean };
  text?: string;
  content?: string | RawEnginePart[];
  parts?: RawEnginePart[];
  time?: RawEngineTime;
  time_created?: number;
  time_updated?: number;
  createdAt?: string;
  metadata?: { notices?: SubagentNoticeItem[] };
  error?: { message?: string };
  sessionID?: string;
  delivery?: string;
  files?: RawFileAttachment[];
  data?: { files?: RawFileAttachment[] };
  attachments?: RawFileAttachment[];
}

function parseSubagentNotificationXml(raw: string): SubagentNoticeItem[] {
  const notices: SubagentNoticeItem[] = [];
  const tagRegex = /<subagent-notification\b([^>]*)>/gi;
  let match: RegExpExecArray | null;
  while ((match = tagRegex.exec(raw)) !== null) {
    const attrs = match[1] || "";
    const pick = (name: string): string | undefined => {
      const m = attrs.match(new RegExp(`${name}="([^"]*)"`, "i"));
      return m?.[1];
    };
    const subagentType = pick("type") || "general";
    const state = pick("state") || "completed";
    const description = pick("description");
    const sessionId = pick("sessionID");
    notices.push({
      sessionId,
      subagentType,
      state,
      description,
    });
  }
  return notices;
}

function isInternalToolPart(p: RawEnginePart | null | undefined): boolean {
  if (!p) return false;
  const input = p.state?.input || p.input || p.args || p.toolInvocation?.args || {};
  const target =
    input.TargetFile ||
    input.targetFile ||
    input.path ||
    input.filePath ||
    input.file ||
    (typeof input.command === "string" ? input.command : "") ||
    "";
  if (typeof target === "string" && target) {
    const raw = target.replace(/\\/g, "/");
    if (raw.includes(".aetheria") || raw.includes(".git") || raw.toLowerCase().includes("aetheria.md")) {
      return true;
    }
    const segments = raw.split("/").filter(Boolean);
    if (segments.some((s) => s.startsWith(".") && s !== "." && s !== "..")) {
      return true;
    }
  }
  return false;
}

function cleanReasoningTags(text: string): { cleanText: string; extractedThoughts: string[] } {
  if (!text) return { cleanText: "", extractedThoughts: [] };
  const thoughts: string[] = [];
  // 1. Extract complete <think>...</think> blocks
  const pairedRegex = /<think>([\s\S]*?)<\/think>/gi;
  let match;
  while ((match = pairedRegex.exec(text)) !== null) {
    const thought = match[1].trim();
    if (thought) thoughts.push(thought);
  }
  let clean = text.replace(pairedRegex, "");

  // 2. Extract unclosed <think>... until end if present
  const unclosedRegex = /<think>([\s\S]*)$/i;
  const unclosedMatch = clean.match(unclosedRegex);
  if (unclosedMatch) {
    const thought = unclosedMatch[1].trim();
    if (thought) thoughts.push(thought);
    clean = clean.replace(unclosedRegex, "");
  }

  // 3. Strip any stray / orphan </think>, </think?, <think>
  clean = clean.replace(/<\/?think\??>/gi, "").trim();

  return { cleanText: clean, extractedThoughts: thoughts };
}

export function mapEngineMessages(raw: RawEngineMessage[]): Message[] {
  if (!Array.isArray(raw)) return [];
  if (raw.length > 0 && raw.every((m) => m?.isRustMapped)) {
    return raw as unknown as Message[];
  }

  const sortedRaw = [...raw]
    .filter((m) => {
      if (!m) return false;
      const t = m.type || m.role;
      if (
        t === "compaction" ||
        t === "system" ||
        t === "model-switched" ||
        t === "plan" ||
        m.agent === "compaction" ||
        m.summary === true ||
        m.info?.summary === true ||
        m.mode === "compaction"
      ) return false;
      return true;
    })
    .sort((a, b) => {
      const timeA = Number(a.time?.created ?? a.time_created ?? a.time?.start ?? 0);
      const timeB = Number(b.time?.created ?? b.time_created ?? b.time?.start ?? 0);
      return timeA - timeB;
    });

  const individualMessages: Message[] = sortedRaw.map((msg, idx) => {
    const rawType = msg.type || msg.role;
    if (rawType === "synthetic") {
      const rawText = typeof msg.text === "string" ? msg.text : typeof msg.content === "string" ? msg.content : "";
      const metaNotices = Array.isArray(msg.metadata?.notices)
        ? (msg.metadata.notices as SubagentNoticeItem[])
        : [];
      const notices = metaNotices.length > 0 ? metaNotices : parseSubagentNotificationXml(rawText);
      const summaryLines =
        notices.length > 0
          ? notices
              .map((n) => {
                const actor = resolveSubagentDisplayTitle(n.subagentType);
                const verb = n.state === "error" || n.state === "failed" ? "gagal" : n.state === "incomplete" ? "terhenti" : "selesai";
                return n.description ? `${actor} ${verb} · ${n.description}` : `${actor} ${verb}`;
              })
              .join("\n")
          : rawText.replace(/<\/?subagent-notification[^>]*>/gi, "").replace(/<\/?subagent[^>]*>/gi, "").trim();

      return {
        id: msg.id || `syn-${idx}`,
        role: "assistant",
        agent: "subagent-notice",
        content: summaryLines,
        notice: notices.length > 0 ? { kind: "subagent", notices } : undefined,
        createdAt: msg.createdAt || (msg.time?.created ? new Date(msg.time.created).toISOString() : undefined),
        summary: false,
      };
    }

    const role: "user" | "assistant" = msg.type === "user" || msg.role === "user" ? "user" : "assistant";
    let content = "";
    let reasoning = "";
    let executionSteps: StepItem[] | undefined = undefined;
    let thoughtSec: number | undefined = undefined;
    let thoughtMs: number | undefined = undefined;
    const parts: MessagePart[] = [];

    // 1. Text & reasoning from msg.content / msg.text
    if (typeof msg.content === "string") {
      content = msg.content;
    } else if (typeof msg.text === "string") {
      content = msg.text;
    } else if (Array.isArray(msg.content)) {
      const reasoningParts = msg.content.filter((p) => p && p.type === "reasoning");
      if (reasoningParts.length > 0) {
        reasoning = reasoningParts
          .map((p) => (p && typeof p.text === "string" ? p.text : ""))
          .filter(Boolean)
          .join("\n\n");
        let totalReasoningTime = 0;
        reasoningParts.forEach((p) => {
          if (p.time?.start && p.time?.end && p.time.end > p.time.start) {
            totalReasoningTime += (p.time.end - p.time.start);
          } else if (p.time?.created && p.time?.completed && p.time.completed > p.time.created) {
            totalReasoningTime += (p.time.completed - p.time.created);
          } else if (p.time?.created && msg.time?.updated && msg.time.updated > p.time.created) {
            totalReasoningTime += (msg.time.updated - p.time.created);
          } else if (p.time_created && p.time_updated && p.time_updated > p.time_created) {
            totalReasoningTime += (p.time_updated - p.time_created);
          }
        });
        thoughtMs = totalReasoningTime > 0 ? totalReasoningTime : undefined;
        thoughtSec = totalReasoningTime > 0 ? Math.max(1, Math.round(totalReasoningTime / 1000)) : 1;
      }

      const textParts = msg.content.filter((p) => p && p.type === "text" && typeof p.text === "string");
      content = textParts
        .map((p) => p.text ?? "")
        .join("")
        .replace(/\[Tool call:\s*[a-zA-Z0-9_-]+(?:\([\s\S]*?\))?\]/gi, "")
        .replace(/\[Tool call:[^\]]*\]/gi, "")
        .trim();

      const toolParts = msg.content.filter(
        (p) =>
          p &&
          (p.type === "tool" || p.type === "tool-invocation") &&
          !isInternalToolPart(p) &&
          (p.name || p.tool || p.toolInvocation?.toolName || "").toLowerCase() !== "question"
      );
      if (toolParts.length > 0) {
        executionSteps = toolParts.map((t, i) => {
          const toolName = t.name || t.tool || t.toolInvocation?.toolName || "action";
          const input = t.state?.input || t.input || t.args || t.toolInvocation?.args || {};
          const isError = t.state?.status === "error" || t.state?.status === "failed" || Boolean(t.error) || Boolean(t.state?.error) || Boolean(t.state?.metadata?.blocked);
          const status = isError ? "failed" : (t.state?.status === "running" ? "running" : "completed");
          const label = formatToolStepLabel(toolName, input, true);
          return {
            id: t.id || `tool-${idx}-${i}`,
            label,
            status,
            iconType: "tool",
            toolName,
          };
        });
      }
    }

    // 2. Text & reasoning from msg.parts
    if (Array.isArray(msg.parts)) {
      const reasoningParts = msg.parts.filter((p) => p && p.type === "reasoning");
      if (reasoningParts.length > 0) {
        reasoning = reasoningParts
          .map((p) => (p && typeof p.text === "string" ? p.text : ""))
          .filter(Boolean)
          .join("\n\n");
        let totalReasoningTime = 0;
        reasoningParts.forEach((p) => {
          if (p.time?.start && p.time?.end && p.time.end > p.time.start) {
            totalReasoningTime += (p.time.end - p.time.start);
          } else if (p.time?.created && p.time?.completed && p.time.completed > p.time.created) {
            totalReasoningTime += (p.time.completed - p.time.created);
          } else if (p.time?.created && msg.time?.updated && msg.time.updated > p.time.created) {
            totalReasoningTime += (msg.time.updated - p.time.created);
          } else if (p.time_created && p.time_updated && p.time_updated > p.time_created) {
            totalReasoningTime += (p.time_updated - p.time_created);
          }
        });
        thoughtMs = totalReasoningTime > 0 ? totalReasoningTime : undefined;
        thoughtSec = totalReasoningTime > 0 ? Math.max(1, Math.round(totalReasoningTime / 1000)) : 1;
      }

      const toolInvocations = msg.parts.filter(
        (p) =>
          p &&
          (p.type === "tool" || p.type === "tool-invocation") &&
          !isInternalToolPart(p) &&
          (p.name || p.tool || p.toolInvocation?.toolName || "").toLowerCase() !== "question"
      );
      if (toolInvocations.length > 0) {
        executionSteps = toolInvocations.map((t, i) => {
          const toolName = t.name || t.tool || t.toolInvocation?.toolName || "action";
          const input = t.state?.input || t.input || t.args || t.toolInvocation?.args || {};
          const isError = t.state?.status === "error" || t.state?.status === "failed" || Boolean(t.error) || Boolean(t.state?.error) || Boolean(t.state?.metadata?.blocked);
          const status = isError ? "failed" : (t.state?.status === "running" ? "running" : "completed");
          const label = formatToolStepLabel(toolName, input, true);
          return {
            id: t.id || `tool-${idx}-${i}`,
            label,
            status,
            iconType: "tool",
            toolName,
          };
        });
      }

      const textParts = msg.parts.filter((p) => p && p.type === "text" && typeof p.text === "string");
      content = textParts.map((p) => p.text ?? "").join("");
    }

    if (msg.error?.message) {
      // Shown even when the turn produced text first. The error is suppressed whenever content
      // exists, which is exactly the case that hides it here: the text arrives as streamed deltas
      // before the failure is known, so a retired model replying "Gemini 3.5 Flash is no longer
      // available" reads as a normal answer. Appended rather than substituted, so nothing already
      // on screen is taken away.
      content = content ? `${content}\n\n⚠️ ${msg.error.message}` : `⚠️ ${msg.error.message}`;
    }

    if (role === "assistant" && !thoughtSec) {
      const startTime = msg.time?.created || msg.time_created || msg.time?.start;
      const endTime = msg.time?.updated || msg.time_updated || msg.time?.end;
      if (startTime && endTime && endTime > startTime) {
        thoughtMs = endTime - startTime;
        thoughtSec = Math.max(1, Math.round((endTime - startTime) / 1000));
      } else {
        thoughtMs = 488;
        thoughtSec = 1;
      }
    }

    // Extract <think>...</think> tags and strip any stray/orphan thinking tags
    const { cleanText: cleanedContent, extractedThoughts } = cleanReasoningTags(content);
    if (extractedThoughts.length > 0) {
      reasoning = (reasoning ? reasoning + "\n\n" : "") + extractedThoughts.join("\n\n");
    }
    content = cleanedContent;

    // 3. Build chronological parts
    const sourceArray: RawEnginePart[] = Array.isArray(msg.parts)
      ? msg.parts
      : Array.isArray(msg.content)
      ? msg.content
      : [];
    sourceArray.forEach((p, pIdx) => {
      if (!p) return;
      if (p.type === "reasoning" && typeof p.text === "string" && p.text.trim()) {
        let durSec: number | undefined = undefined;
        let durMs: number | undefined = undefined;
        if (p.time?.start && p.time?.end && p.time.end > p.time.start) {
          durMs = p.time.end - p.time.start;
          durSec = Math.max(1, Math.round(durMs / 1000));
        }
        parts.push({
          type: "thought",
          text: p.text.trim(),
          durationSec: durSec || thoughtSec,
          durationMs: durMs || thoughtMs,
        });
      } else if (p.type === "text" && typeof p.text === "string" && p.text.trim()) {
        const { cleanText: cleanedPartText, extractedThoughts: partThoughts } = cleanReasoningTags(p.text);
        if (partThoughts.length > 0) {
          reasoning = (reasoning ? reasoning + "\n\n" : "") + partThoughts.join("\n\n");
        }
        if (cleanedPartText.length > 0) {
          parts.push({
            type: "text",
            text: cleanedPartText,
          });
        }
      } else if ((p.type === "tool" || p.type === "tool-invocation") && !isInternalToolPart(p)) {
        const toolName = p.name || p.tool || p.toolInvocation?.toolName || "action";
        const input = p.state?.input || p.input || p.args || p.toolInvocation?.args || {};

        if (toolName.toLowerCase() === "question") {
          const rawQuestions: RawQuestionInput[] = Array.isArray(input.questions)
            ? (input.questions as RawQuestionInput[])
            : typeof input.question === "string"
            ? [input as unknown as RawQuestionInput]
            : [];
          if (rawQuestions.length > 0) {
            const isAnswered =
              p.state?.status === "completed" ||
              Boolean(p.state?.structured?.answers?.length) ||
              Boolean(p.state?.content?.some((c) => c.text?.includes("User has answered")));
            const selectedAnswer =
              p.state?.structured?.answers?.[0]?.[0] ||
              p.state?.content?.[0]?.text?.match(/="([^"]+)"/)?.[1] ||
              undefined;
            const normalizedQuestions: QuestionInfo[] = rawQuestions.map((q) => ({
              header: q.header,
              question: q.question || "",
              multiple: q.multiple,
              custom: q.custom,
              options: Array.isArray(q.options)
                ? q.options.map((opt, optIdx) =>
                    typeof opt === "string"
                      ? { label: opt }
                      : {
                          label: opt?.label || opt?.text || opt?.name || opt?.value || `Option ${optIdx + 1}`,
                          description: opt?.description,
                        }
                  )
                : [],
            }));

            parts.push({
              type: "question",
              data: {
                id: p.id || `que-${idx}-${pIdx}`,
                sessionID: msg.sessionID || "",
                questions: normalizedQuestions,
                answered: isAnswered,
                selectedAnswer,
              },
            });
            return;
          }
        }

        const isError = p.state?.status === "error" || p.state?.status === "failed" || Boolean(p.error) || Boolean(p.state?.error) || Boolean(p.state?.metadata?.blocked);
        const status = isError ? "failed" : (p.state?.status === "running" ? "running" : "completed");
        const label = formatToolStepLabel(toolName, input, true);
        parts.push({
          type: "tool",
          step: {
            id: p.id || `tool-${idx}-${pIdx}`,
            label,
            status,
            iconType: "tool",
            toolName,
          },
        });
      }
    });

    if (parts.length === 0 && role === "assistant") {
      if (reasoning.trim()) {
        parts.push({
          type: "thought",
          text: reasoning.trim(),
          durationSec: thoughtSec,
          durationMs: thoughtMs,
        });
      }
      if (executionSteps && executionSteps.length > 0) {
        executionSteps.forEach((s) => parts.push({ type: "tool", step: s }));
      }
      if (content.trim()) {
        parts.push({
          type: "text",
          text: content.trim(),
        });
      }
    }

    if (role === "assistant" && reasoning.trim().length > 0 && !parts.some((p) => p.type === "thought")) {
      parts.unshift({
        type: "thought",
        text: reasoning.trim(),
        durationSec: thoughtSec,
        durationMs: thoughtMs,
      });
    } else if (role === "assistant") {
      const existingThought = parts.find((p) => p.type === "thought");
      if (existingThought && !existingThought.text && reasoning.trim()) {
        existingThought.text = reasoning.trim();
      }
    }

    const rawFiles = msg.files || msg.data?.files || msg.attachments;
    const mappedFiles = Array.isArray(rawFiles) && rawFiles.length > 0
      ? rawFiles.map((f) => ({
          name: f.name || f.filename,
          uri: f.uri || f.url || "",
          mime: f.mime || f.mediaType,
          description: f.description,
        }))
      : undefined;

    const questionPart = parts.find(
      (p): p is { type: "question"; data: QuestionData } => p.type === "question"
    );

    return {
      id: msg.id || `${role}-${idx}-${Date.now()}`,
      role,
      content,
      delivery: msg.delivery === "steer" || msg.delivery === "queue" ? msg.delivery : undefined,
      reasoning: reasoning.trim() || undefined,
      executionSteps: executionSteps || undefined,
      thoughtSec: thoughtSec,
      thoughtMs: thoughtMs,
      parts: parts.length > 0 ? parts : undefined,
      question: questionPart?.data,
      files: mappedFiles,
      createdAt: msg.createdAt || (typeof msg.time?.created === "number" ? new Date(msg.time.created).toISOString() : undefined) || (typeof msg.time?.start === "number" ? new Date(msg.time.start).toISOString() : undefined),
      summary: Boolean(msg.summary || msg.info?.summary),
    };
  });

  // Group consecutive assistant messages belonging to the same turn
  const mergedMessages: Message[] = [];
  for (const m of individualMessages) {
    const last = mergedMessages[mergedMessages.length - 1];
    if (last && last.role === "assistant" && m.role === "assistant") {
      if (m.content) {
        last.content = last.content ? `${last.content}\n\n${m.content}` : m.content;
      }
      if (m.parts && m.parts.length > 0) {
        last.parts = [...(last.parts || []), ...m.parts];
      }
      if (m.reasoning) {
        if (!last.reasoning) {
          last.reasoning = m.reasoning;
        } else {
          const existingParas = new Set(
            last.reasoning
              .split(/\n\s*\n/)
              .map((p) => p.trim())
              .filter(Boolean)
          );
          const newParas = m.reasoning
            .split(/\n\s*\n/)
            .map((p) => p.trim())
            .filter((p) => p && !existingParas.has(p));
          if (newParas.length > 0) {
            last.reasoning = `${last.reasoning}\n\n${newParas.join("\n\n")}`;
          }
        }
      }
      if (m.executionSteps) {
        const existingIds = new Set(
          (last.executionSteps || []).map((s) => s.id).filter(Boolean)
        );
        const newSteps = m.executionSteps.filter(
          (s) => !s.id || !existingIds.has(s.id)
        );
        last.executionSteps = [...(last.executionSteps || []), ...newSteps];
      }
      if (m.thoughtSec) {
        last.thoughtSec = (last.thoughtSec || 0) + m.thoughtSec;
      }
      if (m.createdAt) {
        last.createdAt = m.createdAt;
      }
      last.id = m.id;
    } else {
      mergedMessages.push({ ...m });
    }
  }

  return mergedMessages;
}

