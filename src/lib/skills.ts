// Skill @mention extraction for the chat composer.
//
// A skill is referenced in a prompt with an `@` token. We support two token
// shapes:
//   1. The canonical slug, e.g. `@anthropic-frontend-design` — unambiguous, no
//      spaces, matched with a simple `@([\w-]+)` regex. This is what the picker
//      inserts and what users should type/paste.
//   2. A legacy display name with spaces, e.g. `@Anthropic Frontend Design` —
//      kept only for backward compatibility with text that was pasted before
//      the slug-based flow existed. Matching a multi-word name is inherently
//      fuzzy (where does the name end and the rest of the sentence begin?), so
//      it is only a fallback and the slug form is preferred.
//
// The backend resolves mentions by skill *name* (see graph._build_skills_section
// -> by_name keyed on s["name"].lower()), so we return the matched skill's
// display name, not the slug, and strip the @token from the prompt text.

import type { SkillRow } from "./api";
import { forgetCommands } from "./slash";

// Module-level skill list cache, shared between the chat composer (mention
// matching) and the settings panel (skill CRUD). Lives here — not in a React
// component — so it survives chat switches and can be invalidated from anywhere
// (e.g. right after a skill is saved in Settings) without prop-drilling.
//
// The actual backend fetch is injected (see setSkillsFetcher) rather than
// imported directly, so this module stays free of the Electron/window-bound
// `api` layer and remains trivially testable under plain Node.
let skillsCache: SkillRow[] | null = null;
let skillsFetcher: () => Promise<SkillRow[]> = async () => [];

// Second cache: EVERY skill the agent can load — the standalone store PLUS the
// skills of enabled plugins (backend `/skills/available`). Kept apart from
// `skillsCache` on purpose, because that one backs Settings' edit/delete list
// and a plugin's skill belongs to its bundle (it must not be editable there).
// This list is what turns a shipped plugin skill into a `/`-command, so the
// name a plugin advertises actually resolves in the composer.
let availableCache: SkillRow[] | null = null;
let availableFetcher: () => Promise<SkillRow[]> = async () => [];

/** Inject the function used to load the skill list (call once at startup). */
export function setSkillsFetcher(fn: () => Promise<SkillRow[]>): void {
  skillsFetcher = fn;
}

/** Synchronous read of the cached list (empty array until first load). */
export function getSkillsList(): SkillRow[] {
  return skillsCache ?? [];
}

/** Fetch the list from the backend if not already cached, then return it.
 *
 *  Retries on an empty result (not just `null`): a cold-boot fetch that
 *  raced the sidecar becoming healthy, or any other transient failure in
 *  `listSkills()`, would otherwise permanently cache `[]` for the rest of
 *  the session even though skills exist on disk (skillsCache !== null once
 *  set, so the old `=== null` guard never retried). */
export async function ensureSkillsList(): Promise<SkillRow[]> {
  if (skillsCache === null || skillsCache.length === 0) {
    skillsCache = await skillsFetcher();
  }
  return skillsCache;
}

/** Drop the cache so the next read/ensure refetches from the backend. */
export function invalidateSkillsList(): void {
  skillsCache = null;
  void ensureSkillsList();
}

/** Inject the loader for the FULL catalog (store + enabled-plugin skills). */
export function setAvailableSkillsFetcher(fn: () => Promise<SkillRow[]>): void {
  availableFetcher = fn;
}

/** Synchronous read of the full catalog (empty until the first load). */
export function getAvailableSkills(): SkillRow[] {
  return availableCache ?? [];
}

/** Fetch the full catalog if not cached yet, then return it (retries an empty
 *  result like `ensureSkillsList`: a cold-boot fetch that raced the backend
 *  must not cache `[]` for the rest of the session). */
export async function ensureAvailableSkills(): Promise<SkillRow[]> {
  if (availableCache === null || availableCache.length === 0) {
    availableCache = await availableFetcher();
  }
  return availableCache;
}

/** Drop the full catalog so the next read/ensure refetches. Called after the
 *  agent installs/edits a plugin, whose skills become new commands. */
export function invalidateAvailableSkills(): void {
  availableCache = null;
}

/** Drop the full catalog AND fetch it again.
 *
 *  The refetch has to read `availableCache` AFTER it was cleared, so it cannot
 *  be folded into the invalidator: doing both in one call read the cache before
 *  the reset and cached the pre-install list again, which is why a freshly
 *  installed bundle's skills stayed missing from `/` and `@` until a reload. */
export async function refreshAvailableSkills(): Promise<SkillRow[]> {
  availableCache = null;
  return ensureAvailableSkills();
}

/** The list `@mention` matches against: every ATTACHABLE skill — the store plus
 *  the skills of enabled plugins — falling back to the store list until the
 *  wider fetch resolves, so a mention typed in the first seconds still matches.
 *
 *  Settings keeps using `getSkillsList()`: a plugin's skill belongs to its
 *  bundle and must not appear in that panel's edit/delete list. */
export function mentionCatalog(): SkillRow[] {
  // ONLY the catalog of ENABLED bundles. The `/skills` list is every bundle's
  // skills, including the ones the user switched OFF — falling back to it put a
  // disabled plugin's skills back into `@` and into mention matching.
  return availableCache ?? [];
}

/** Test-only: reset the module cache between cases. */
export function resetSkillsCacheForTest(): void {
  skillsCache = null;
}

/** Test-only: reset the full-catalog cache between cases. */
export function resetAvailableSkillsCacheForTest(): void {
  availableCache = null;
}

/** One `/`-command per ENABLED PLUGIN.
 *
 *  A plugin is the unit the user installs, switches and deletes, so it is the
 *  unit the `/`-menu names. A command per SKILL buried every real command: the
 *  shipped library alone holds 26 of them, so the popup was one long list of
 *  skills and no bundle anywhere. The bundle's skills are its SECOND level —
 *  `/<plugin> <skill>` — which the palette offers once the plugin is chosen. */
export interface PluginCommand {
  /** Command word without the leading slash: the bundle's folder slug. */
  name: string
  hint: string
  /** The bundle's skills, in the order the catalog listed them. */
  skills: Array<{ word: string; skill: string; hint: string }>
  /** Connector count, for a bundle that ships none of the skills above: its
   *  `/`-row still has to say what it carries. Set by
   *  `mergeConnectorOnlyPlugins`. */
  connectors?: number
}

/** The fields of a plugin record this module reads, kept structural so
 *  `src/lib/skills` stays free of the plugin store. */
export interface PluginCommandSource {
  name: string
  slug: string
  enabled: boolean
  description?: string | null
  mcp?: string[]
}

/** Add a command for every ENABLED plugin `pluginCommands` could not see.
 *
 *  That builder reads skill rows, so a bundle shipping NO skill of its own — a
 *  connector-only plugin such as `docker-mcp` — produced no row anywhere and
 *  was missing from `/`, even though the user had switched it on. The menu is
 *  one row per PLUGIN, so the plugin list is the authority on which ones exist;
 *  the skill rows only fill in each one's second level. */
export function mergeConnectorOnlyPlugins(
  cmds: PluginCommand[],
  plugins: PluginCommandSource[],
): PluginCommand[] {
  const known = new Set(cmds.map((c) => c.name));
  const added: PluginCommand[] = [];
  for (const p of plugins) {
    if (!p.enabled) continue;
    const word = (p.slug || p.name).trim().toLowerCase();
    if (!word || known.has(word)) continue;
    known.add(word);
    added.push({
      name: word,
      hint: (p.description || '').trim() || p.name,
      skills: [],
      connectors: (p.mcp ?? []).length,
    });
  }
  return added.length > 0 ? [...cmds, ...added] : cmds;
}

export function pluginCommands(rows: SkillRow[]): PluginCommand[] {
  const bySlug = new Map<string, PluginCommand>();
  for (const row of rows) {
    if (!row.plugin) continue;
    const word = (row.plugin_slug || row.plugin).trim().toLowerCase();
    if (!word) continue;
    let cmd = bySlug.get(word);
    if (!cmd) {
      cmd = { name: word, hint: row.plugin, skills: [] };
      bySlug.set(word, cmd);
    }
    // `skill` is the display name, which is what the backend attaches by
    // (case-insensitive on `name`), not the slug.
    const skillWord = skillCommandWord(row);
    if (skillWord && !cmd.skills.some((s) => s.word === skillWord)) {
      cmd.skills.push({
        word: skillWord,
        skill: row.name,
        hint: (row.description || '').trim() || row.name,
      });
    }
  }
  return [...bySlug.values()];
}

/** The `/`-command word a plugin's skill answers to.
 *
 *  ONE definition, used both when the palette is built and when the commands
 *  are forgotten after a delete — drifting apart would leave the composer
 *  looking for a name the history no longer matches. */
export function skillCommandWord(row: SkillRow): string {
  return (row.slug || row.name).trim().toLowerCase();
}

/** Forget one bundle's `/`-command.
 *
 *  The command word was remembered in the prompt history, the pins and the menu
 *  order. Deleting the bundle drops it from the palette but NOT from those
 *  stores, so the dead name kept coming back as a pin and as a history row. */
export function forgetPluginCommands(pluginSlug?: string): void {
  const word = (pluginSlug || '').trim().toLowerCase();
  if (word) forgetCommands([word]);
}

export interface SkillMention {
  /** Display name of the skill (what the backend resolves). */
  name: string
  /** Canonical slug of the skill. */
  slug: string
}
export interface ExtractResult {
  /** Display names of the matched skills (backend-facing). */
  skills: string[]
  /** Prompt with every @mention stripped out. */
  cleaned: string
}

const SLUG_RE = /(^|\s)@([\w-]+)/g

/**
 * Build a lookup from slug (and lowercased display name) to the skill, so a
 * mention token can be resolved regardless of which shape the user typed.
 */
function buildIndex(skills: SkillMention[]): Map<string, SkillMention> {
  const idx = new Map<string, SkillMention>()
  for (const s of skills) {
    if (s.slug) idx.set(s.slug.toLowerCase(), s)
    if (s.name) idx.set(s.name.toLowerCase(), s)
  }
  return idx
}

/**
 * Extract @skill mentions from `text` and return the matched skill display
 * names plus the prompt with those @mentions stripped.
 *
 * The stored transcript keeps the original text (with @mentions); only the
 * prompt sent to the model is cleaned.
 */
export function extractMentionSkills(
  text: string,
  skills: SkillMention[],
): ExtractResult {
  if (!skills.length) return { skills: [], cleaned: text }

  const idx = buildIndex(skills)
  const found = new Set<string>()
  let out = ""
  let last = 0
  let matchedAny = false

  // Pass 1: canonical slug tokens — unambiguous, greedy-free.
  SLUG_RE.lastIndex = 0
  let m: RegExpExecArray | null
  while ((m = SLUG_RE.exec(text)) !== null) {
    const token = m[2]
    const skill = idx.get(token.toLowerCase())
    if (!skill) continue
    matchedAny = true
    found.add(skill.name)
    out += text.slice(last, m.index) // keep text before the "@"
    last = m.index + m[0].length // skip the "@token"
  }
  if (last > 0) out += text.slice(last)
  if (!matchedAny) out = text

  // Pass 2 (fallback): display names that contain spaces, e.g.
  // "@Anthropic Frontend Design". We try the longest known name first so a
  // substring name can't shadow a longer one.
  const spaced = skills
    .filter((s) => /\s/.test(s.name))
    .sort((a, b) => b.name.length - a.name.length)
  if (spaced.length) {
    // Re-scan the (already slug-cleaned) text for spaced display names.
    let out2 = ""
    let last2 = 0
    let i = 0
    while (i < out.length) {
      // Find the next "@" that begins a mention candidate.
      const at = out.indexOf("@", i)
      if (at === -1) {
        out2 += out.slice(i)
        break
      }
      out2 += out.slice(i, at)
      const rest = out.slice(at + 1)
      let best: SkillMention | null = null
      for (const s of spaced) {
        if (rest.toLowerCase().startsWith(s.name.toLowerCase())) {
          best = s
          break
        }
      }
      if (best) {
        matchedAny = true
        found.add(best.name)
        i = at + 1 + best.name.length // skip "@name"
      } else {
        out2 += "@"
        i = at + 1
      }
    }
    out = out2
  }

  return { skills: Array.from(found), cleaned: out }
}

// Recently used skills (slugs, newest first) — drives the @mention popup
// order so the last used skill stays on top, mirroring commandUsage in
// src/lib/slash.ts. Pure functions + localStorage persistence, unit-testable
// without React.

const SKILL_USAGE_KEY = 'coder:skillUsage'

export const MAX_SKILL_USAGE = 20

function skillStorage(): Storage | null {
  try {
    if (typeof localStorage !== 'undefined') return localStorage
  } catch {
    /* ignore */
  }
  return null
}

/** Load persisted skill usage (slugs, newest first). Empty array when unavailable. */
export function loadSkillUsage(): string[] {
  const s = skillStorage()
  if (!s) return []
  try {
    const raw = s.getItem(SKILL_USAGE_KEY)
    if (!raw) return []
    const arr = JSON.parse(raw)
    if (!Array.isArray(arr)) return []
    return arr
      .filter((x) => typeof x === 'string')
      .map((x) => (x as string).trim().toLowerCase().replace(/^@/, ''))
      .filter((x) => x.length > 0)
      .slice(0, MAX_SKILL_USAGE)
  } catch {
    return []
  }
}

/** Record a skill use at the front (dedupe, cap length). Accepts a slug,
 *  display name, or "@slug" token. Returns the new list. */
export function recordSkillUsage(skill: string, prev?: string[]): string[] {
  const base = prev ?? loadSkillUsage()
  const name = skill.trim().toLowerCase().replace(/^@/, '')
  if (!name) return base
  const next = [name, ...base.filter((x) => x !== name)].slice(0, MAX_SKILL_USAGE)
  const s = skillStorage()
  try {
    s?.setItem(SKILL_USAGE_KEY, JSON.stringify(next))
  } catch {
    /* ignore */
  }
  // Notify every mounted chat panel so its skill popup re-sorts immediately.
  try {
    if (typeof window !== 'undefined' && typeof window.dispatchEvent === 'function') {
      window.dispatchEvent(new CustomEvent('coder:skill-usage'))
    }
  } catch {
    /* ignore */
  }
  return next
}
