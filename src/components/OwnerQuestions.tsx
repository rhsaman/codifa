import { useMemo } from "react";
import { useStore } from "../lib/store";
import { ownerQuestionKey, pendingOwnerQuestions } from "../lib/ownerQuestions";
import { fmtClock } from "../lib/time";
import { focusChatInputSoon } from "../lib/chatFocus";

/** Customer threads where the agent escalated a question to the BUSINESS OWNER
 *  and no answer has been relayed yet.
 *
 *  The Inbox is a panel beside the chat, so clicking a card navigates the chat
 *  column to that customer and leaves the panel in place — with several
 *  questions pending the owner answers them one after another without losing
 *  the list. Opening a card marks that question read, so it leaves the panel and
 *  the badge at once — the question itself stays in the customer thread. */
export function OwnerQuestions() {
  const chats = useStore((s) => s.chats);
  const seen = useStore((s) => s.ownerQuestionsSeen);
  const pending = useMemo(() => pendingOwnerQuestions(chats, seen), [chats, seen]);
  if (pending.length === 0) return null;

  const openChat = (q: (typeof pending)[number]) => {
    // Reading it IS answering it in progress: drop the notification first so the
    // card cannot come back on the next chat-index merge.
    useStore.getState().markOwnerQuestionSeen(ownerQuestionKey(q));
    // `setActiveChat` also switches to the chat's own bucket, so a customer
    // thread opens even when the owner is currently in a project workspace.
    useStore.getState().setActiveChat(q.chatId);
    // Land the caret in that chat's composer: the whole point of the card is
    // to answer the question, not to read it again.
    focusChatInputSoon(q.chatId);
  };

  return (
    <div className="owner-questions">
      <div className="owner-questions-head">
        <span className="owner-questions-title">Customer questions</span>
        <span className="schedule-inbox-badge">{pending.length} waiting</span>
      </div>
      {pending.map((q) => (
        <button
          key={`${q.chatId}:${q.at}`}
          type="button"
          className="owner-question-card"
          onClick={() => openChat(q)}
          title="Open this customer's chat and answer"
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
                  ? "Auto — your reply goes to the agent, which answers the customer"
                  : "Manual — your reply goes straight to the customer"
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
        </button>
      ))}
    </div>
  );
}
