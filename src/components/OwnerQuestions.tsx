import { useMemo, useState } from "react";
import { useStore } from "../lib/store";
import { api } from "../lib/fs";
import { ownerQuestionKey, pendingOwnerQuestions } from "../lib/ownerQuestions";
import { fmtClock } from "../lib/time";

/** Customer threads where the agent escalated a question to the BUSINESS OWNER
 *  and no answer has been relayed yet.
 *
 *  This is the ASK CARD: the answer is written ON the card and delivered from
 *  there — Auto hands it to the agent (which phrases the customer's reply),
 *  Manual sends it verbatim — so the owner's words NEVER pass through the
 *  customer chat's composer and can never leak into a customer message.
 *  Clicking the card's header still opens the customer thread for context. */
export function OwnerQuestions() {
  const chats = useStore((s) => s.chats);
  const seen = useStore((s) => s.ownerQuestionsSeen);
  const pending = useMemo(() => pendingOwnerQuestions(chats, seen), [chats, seen]);
  // One buffered answer per card, keyed by the question — hooks stay
  // unconditional (they run before the empty check below).
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [sending, setSending] = useState<string | null>(null);

  if (pending.length === 0) return null;

  const openChat = (q: (typeof pending)[number]) => {
    // Reading it IS answering it in progress: drop the notification first so the
    // card cannot come back on the next chat-index merge. Context only — the
    // answer itself is written right here on the card.
    useStore.getState().markOwnerQuestionSeen(ownerQuestionKey(q));
    useStore.getState().setActiveChat(q.chatId);
  };

  const send = async (q: (typeof pending)[number]) => {
    const key = ownerQuestionKey(q);
    const text = (drafts[key] ?? "").trim();
    if (!text || sending !== null) return;
    setSending(key);
    try {
      const ok = await api.socialAnswerQuestion(q.chatId, text);
      if (ok) {
        setDrafts((d) => ({ ...d, [key]: "" }));
        // Delivered (Auto: the agent is phrasing it now) — the card clears.
        useStore.getState().markOwnerQuestionSeen(key);
      }
    } finally {
      setSending(null);
    }
  };

  return (
    <div className="owner-questions">
      <div className="owner-questions-head">
        <span className="owner-questions-title">Customer questions</span>
        <span className="schedule-inbox-badge">{pending.length} waiting</span>
      </div>
      {pending.map((q) => {
        const key = ownerQuestionKey(q);
        const draft = drafts[key] ?? "";
        return (
          <div key={key} className="owner-question-card">
            <button
              type="button"
              className="owner-question-open"
              onClick={() => openChat(q)}
              title="Open this customer's chat for context"
            >
              <span className="owner-question-top">
                <span className="owner-question-who" dir="auto">
                  {q.customerName || "Customer"}
                  {q.businessName ? ` · ${q.businessName}` : ""}
                </span>
                {q.at > 0 && (
                  <span className="owner-question-at" dir="ltr">
                    {fmtClock(q.at)}
                  </span>
                )}
              </span>
              {/* dir="auto" like the transcript: the question may be Persian or
                  English, and a fixed parent direction flips its "?" to the front. */}
              <span className="owner-question-text" dir="auto">
                {q.question}
              </span>
            </button>
            <div className="owner-question-answer">
              <input
                value={draft}
                onChange={(e) => setDrafts((d) => ({ ...d, [key]: e.target.value }))}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void send(q);
                }}
                placeholder={
                  q.mode === "auto"
                    ? "پاسخ — ایجنت برای مشتری می‌نویسد…"
                    : "پاسخ — مستقیم برای مشتری…"
                }
                dir="auto"
                aria-label={`Answer to ${q.customerName || "customer"}`}
              />
              <button
                type="button"
                className="owner-question-send"
                onClick={() => void send(q)}
                disabled={sending === key || draft.trim() === ""}
                title="Deliver this answer"
              >
                {sending === key ? "…" : "ارسال"}
              </button>
            </div>
            <span className="owner-question-foot">
              <span
                className={`schedule-grid-status ${q.mode === "auto" ? "done" : "partial"}`}
                title={
                  q.mode === "auto"
                    ? "Auto — the agent phrases the customer's reply from this answer"
                    : "Manual — this answer goes to the customer verbatim"
                }
              >
                {q.mode === "auto" ? "Auto" : "Manual"}
              </span>
              {q.platform && (
                <span className="owner-question-platform" dir="ltr">
                  {q.platform}
                </span>
              )}
            </span>
          </div>
        );
      })}
    </div>
  );
}
