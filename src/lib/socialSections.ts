// Which section of a support-business card is expanded.
//
// ONE at a time, on purpose. The card used to hold three independent ids
// (prompt / knowledge / greeting), so opening Greeting left Prompt open too and
// every header button read "Close" at once — the owner could not tell which
// panel belonged to which button, and the card grew into a stack of textareas.
// The rule lives here, away from the component, so it has one name and a test.

export type SocialSection = 'prompt' | 'knowledge' | 'greeting' | 'owner'

export interface OpenSection {
  botId: string
  section: SocialSection
}

/** Is this exact section of this business the one currently expanded? */
export function isSectionOpen(
  current: OpenSection | null,
  botId: string,
  section: SocialSection,
): boolean {
  return current?.botId === botId && current.section === section
}

/**
 * Clicking a section's own tab collapses it; clicking another section — of the
 * SAME business or a different one — replaces whatever was open, so the page
 * never shows two expanded panels.
 */
export function nextOpenSection(
  current: OpenSection | null,
  botId: string,
  section: SocialSection,
): OpenSection | null {
  return isSectionOpen(current, botId, section) ? null : { botId, section }
}
