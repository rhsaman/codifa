import type { CSSProperties } from "react";
import type { LiveVoiceState } from "../lib/liveVoiceState";

const BARS = 41;
const MID = (BARS - 1) / 2;

/**
 * Per-bar look, computed once: a bell-shaped height envelope (tall in the
 * middle, soft at the edges), a small deterministic jitter, and a phase that
 * grows with the distance from the centre — so the motion radiates outward
 * from the middle and stays mirrored left/right instead of looking random.
 * CSS does all the animation.
 */
const BAR_STYLES: CSSProperties[] = Array.from({ length: BARS }, (_, i) => {
  const x = (i - MID) / MID;
  const envelope = Math.exp(-(x * x) * 2.6);
  const jitter = 0.8 + 0.2 * Math.sin(i * 12.9898);
  const phase = Math.abs(x) * 0.7 + ((i * 53) % 7) * 0.03;
  return {
    "--a": (0.16 + 0.84 * envelope * jitter).toFixed(3),
    "--d": `${(1.1 + ((i * 37) % 11) * 0.05).toFixed(2)}s`,
    "--o": `${(-phase).toFixed(2)}s`,
  } as CSSProperties;
});

type Mode = "connecting" | "listening" | "speaking";

const LABELS: Record<Mode, string> = {
  connecting: "Connecting",
  listening: "Listening",
  speaking: "Speaking",
};

function modeOf(state: LiveVoiceState): Mode {
  if (state === "speaking") return "speaking";
  if (state === "connecting") return "connecting";
  return "listening";
}

/**
 * Live voice indicator shown above the composer while a live session runs:
 * a mirrored equaliser that is calm while the user is being listened to,
 * energetic while the model speaks, and a dim pulse while connecting.
 */
export function LiveVoiceBar({ state }: { state: LiveVoiceState }) {
  const mode = modeOf(state);
  return (
    <div
      className={`live-voice-bar ${mode}`}
      role="status"
      aria-live="polite"
      aria-label={LABELS[mode]}
    >
      <div className="live-voice-bars" aria-hidden="true">
        {BAR_STYLES.map((style, i) => (
          <span key={i} style={style} />
        ))}
      </div>
    </div>
  );
}
