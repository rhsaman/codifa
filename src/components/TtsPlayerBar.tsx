import { useEffect, useState } from "react";
import { getTtsSnapshot, pauseTts, resumeTts, stopTts, subscribeTts, type TtsStatus } from "../lib/tts";

/**
 * Playback bar shown ABOVE the composer (outside it, next to LiveVoiceBar)
 * while a message is read aloud from its footer speaker icon.
 *
 * Every speak surface rides the ONE global single-player stack in lib/tts.ts,
 * so the bar only mirrors that stack: pause/resume continues in place, stop
 * dismisses it. Multi-window: the same global player is visible from every
 * chat window, so the bar shows itself only in the window that owns the
 * playing bubble — the bubble carries `data-tts-owner` inside its
 * `data-chat-id` panel (the same scoping the live highlight uses), and this
 * bar receives its own panel's chat id; any other window renders nothing.
 */
export function TtsPlayerBar({ chatId }: { chatId: string | null }) {
  const [status, setStatus] = useState<TtsStatus>(() => getTtsSnapshot().status);
  const [excerpt, setExcerpt] = useState(() => getTtsSnapshot().excerpt);
  const [mine, setMine] = useState(false);

  useEffect(() => {
    const sync = () => {
      const snap = getTtsSnapshot();
      setStatus(snap.status);
      setExcerpt(snap.excerpt);
      if (snap.status === "idle" || !chatId) {
        setMine(false);
        return;
      }
      const bubble = document.querySelector(`[data-tts-owner="${snap.owner}"]`);
      const bubbleChat = bubble?.closest("[data-chat-id]")?.getAttribute("data-chat-id") ?? null;
      setMine(bubbleChat === chatId);
    };
    sync();
    const unsubscribe = subscribeTts(sync);
    // نقشه‌ی ایمنی: هر اعلان گم‌شده (هر جا که notifyTts جا افتاده باشد) با
    // همگام‌سازی دوره‌ای جبران می‌شود؛ هزینه‌اش ناچیز است و React برای مقادیر
    // تغییریافته‌ی صفر re-render نمی‌کند.
    const iv = setInterval(sync, 250);
    return () => {
      clearInterval(iv);
      unsubscribe();
    };
  }, [chatId]);

  if (status === "idle" || !mine) return null;

  const loading = status === "loading";
  const speaking = status === "speaking";
  return (
    <div className={`tts-player-bar ${status}`} role="group" aria-label="Message playback">
      <span className="tts-player-state" aria-hidden="true">
        {loading ? (
          <svg
            className="tts-spinner"
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2.5"
            strokeLinecap="round"
            strokeLinejoin="round"
          >
            <path d="M21 12a9 9 0 1 1-6.2-8.56" />
          </svg>
        ) : (
          <span className="tts-player-eq">
            <span />
            <span />
            <span />
          </span>
        )}
      </span>
      <span className="tts-player-text" dir="auto" title={excerpt}>
        {loading ? "در حال ساخت صدا…" : excerpt || "در حال پخش پاسخ"}
      </span>
      <span className="tts-player-actions">
        <button
          type="button"
          className="tts-player-btn"
          onClick={() => (speaking ? pauseTts() : resumeTts())}
          disabled={loading}
          title={speaking ? "توقف موقت" : "ادامه پخش"}
          aria-label={speaking ? "Pause" : "Resume"}
        >
          {speaking ? (
            <svg
              width="16"
              height="16"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="2.2"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="M9 5v14" />
              <path d="M15 5v14" />
            </svg>
          ) : (
            <svg
              width="16"
              height="16"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="2.2"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="M7 4.5v15l13-7.5Z" />
            </svg>
          )}
        </button>
        <button
          type="button"
          className="tts-player-btn"
          onClick={() => stopTts()}
          title="توقف پخش"
          aria-label="Stop"
        >
          <svg
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2.2"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
          >
            <rect x="7" y="7" width="10" height="10" rx="1.5" />
          </svg>
        </button>
      </span>
    </div>
  );
}
