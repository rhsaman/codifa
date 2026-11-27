import { useMemo } from "react";
import { useStore } from "../lib/store";
import { ownerQuestionKey, pendingOwnerQuestions } from "../lib/ownerQuestions";
import { fmtClock } from "../lib/time";

/** Customer threads where the agent escalated a question to the BUSINESS OWNER
 *  and no answer has been relayed yet.
 *
 *  This list is the NOTIFICATION half only: it exists so an escalation is never
 *  lost while the owner is looking at another chat. Answering happens INSIDE the
 *  customer's own thread, in that chat's composer, so a click here just opens
 *  the thread — the owner writes the reply next to the conversation it answers
 *  instead of in a side panel that knows nothing about it. */
export function OwnerQuestions() {
  const chats = useStore((s) => s.chats);
  const seen = useStore((s) => s.ownerQuestionsSeen);
  const pending = useMemo(() => pendingOwnerQuestions(chats, seen), [chats, seen]);

  if (pending.length === 0) return null;

  const openChat = (q: (typeof pending)[number]) => {
    // Reading it IS answering it in progress: drop the notification first so the
    // card cannot come back on the next chat-index merge. `setActiveChat` marks
    // it seen too, from inside its own reducer, so the badge stays honest.
    useStore.getState().markOwnerQuestionSeen(ownerQuestionKey(q));
    useStore.getState().setActiveChat(q.chatId);
  };

  return (
    <div className="owner-questions">
      <div className="owner-questions-head">
        <span className="owner-questions-title">Customer questions</span>
        <span className="schedule-inbox-badge">{pending.length} waiting</span>
      </div>
      {pending.map((q) => {
        const key = ownerQuestionKey(q);
        return (
          <button
            key={key}
            type="button"
            className="owner-question-card"
            onClick={() => openChat(q)}
            title="Open this customer's chat and answer there"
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
            <span className="owner-question-foot">
              <span
                className={`schedule-grid-status ${q.mode === "auto" ? "done" : "partial"}`}
                title={
                  q.mode === "auto"
                    ? "Auto — the agent phrases the customer's reply from your answer"
                    : "Manual — your answer goes to the customer verbatim"
                }
              >
                {q.mode === "auto" ? "Auto" : "Manual"}
              </span>
              {q.platform && (
                <span className="owner-question-platform" dir="ltr">
                  {q.platform}
                </span>
              )}
              <span className="owner-question-open-hint">Answer in the chat →</span>
            </span>
          </button>
        );
      })}
    </div>
  );
}
