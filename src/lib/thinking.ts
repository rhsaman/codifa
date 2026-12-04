import type { ProviderKind, ThinkingLevel } from '../types'

/**
 * Heuristic detection of whether a model id exposes a reasoning mode the UI can
 * steer (via thinking level / reasoning effort). Local adapters (ollama, custom
 * = llama.cpp/vLLM/LM Studio) are conservative: a model must clearly look like a
 * reasoning model to be flagged. Cloud gateways get a broader net since the
 * underlying model families are known to support reasoning effort.
 */

const REASONING_PATTERNS: RegExp[] = [
  /\b(qwen3|qwq)\b/i,
  /deepseek[-_.]?(r1|v4|v3\.1)\b/i,
  /\b(o1|o3|o4)([-._-]|$)/i,
  /\bgpt[-_.]?5/i,
  /\breason(er|ing)?\b/i,
  /\bthinking\b/i,
  /glm[-_.]?4\.(5|6)/i,
  /kimi[-_.]?k2[-_.]?thinking/i,
  /\bturbo[-_.]?reasoning/i,
  /\bexp\b.*\breason/i,
]

export function supportsReasoning(
  modelId: string,
  kind: ProviderKind = 'openrouter',
  reasoning?: boolean | null,
): boolean {
  const id = (modelId || '').trim()
  if (!id) return false
  if (typeof reasoning === 'boolean') return reasoning
  // Gemini negotiates a thinking budget on every model it serves (`thinking` in
  // its native payload), and its `/models` list rarely carries a reasoning flag.
  // Reading that silence as "no reasoning" hid the thinking picker for the whole
  // provider, so the kind itself is the signal here.
  if (kind === 'google') return true
  return REASONING_PATTERNS.some((re) => re.test(id))
}

/** Thinking ladder a provider KIND fixes itself, for the kinds whose `/models`
 *  payload never grades its effort. `null` = levels are advertised per model.
 *
 *  Gemini is the only such kind: its scale is decided by the endpoint (`low` /
 *  `medium` / `high` reach the compat wire verbatim, `xhigh` folds onto `high`
 *  there, and the native one takes a token budget). Mirrors
 *  `kind_thinking_levels` in src-tauri/src/models.rs. */
export function kindThinkingLevels(
  kind: ProviderKind | undefined | null,
): ThinkingLevel[] | null {
  return kind === 'google' ? ['low', 'medium', 'high', 'xhigh'] : null
}
