/** Social (Telegram) marker for chats the bot created — the bridge mints
 *  `tg-…` chat ids, and the sidebar/tab rows show this chip next to the title
 *  so a Telegram conversation reads at a glance. `iconOnly` shrinks it to the
 *  bare paper-plane for the tighter tab space. Pure props, no store access. */
export function TelegramSourceBadge({ iconOnly = false }: { iconOnly?: boolean }) {
  return (
    <span
      className="chat-item-src"
      title="Telegram — this chat continues on the phone"
      aria-label="Telegram chat"
    >
      <svg
        width="10"
        height="10"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden="true"
      >
        <path d="M22 2 11 13" />
        <path d="M22 2 15 22l-4-9-9-4z" />
      </svg>
      {!iconOnly && <span className="chat-item-src-label">Social</span>}
    </span>
  );
}
