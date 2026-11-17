import { useEffect, useState } from "react";
import type { ChatMessage, PluginInfo } from "../types";
import type { SkillRow } from "../lib/api";
import { ensureSidecar } from "../lib/api";
import { ensureChatTail, useStore } from "../lib/store";
import { listPlugins } from "../lib/plugins";
import { PanelChevron, ToolsIcon } from "./PanelIcons";
import { ensureSkillsList, getSkillsList } from "../lib/skills";
import {
  pluginDisplayName,
  turnUsage,
  usagePlugins,
  type TurnUsage,
} from "../lib/turnUsage";

/** Plugin glyph (the box) — the card lists plugins only. */
function TuPluginIcon() {
  return (
    <svg
      width={14}
      height={14}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.9}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M12 3l8 4.5v9L12 21l-8-4.5v-9z" />
      <path d="M12 12l8-4.5M12 12v9M12 12L4 7.5" />
    </svg>
  );
}

/** Plugins the CURRENT turn used — the same per-chat window the Todos card
 *  uses (newest user message → end of the transcript). Only plugins are listed,
 *  never the skills or connectors inside them: a plugin shows up when the agent
 *  loaded it (`load_plugin` / `plugin run`) or used one of its skills or
 *  connectors in this turn. A plugin merely attached to the turn, or used only
 *  in an earlier turn, is not listed.
 *
 *  Always LTR: plugin names are English identifiers, so the card must not
 *  mirror inside an RTL locale (the plan card below keeps the app dir). */
export function TurnUsageSection({
  messages,
}: {
  messages: ChatMessage[];
}) {
  const [catalog, setCatalog] = useState<SkillRow[]>(getSkillsList);
  const [plugins, setPlugins] = useState<PluginInfo[]>([]);
  const [collapsed, setCollapsed] = useState(false);

  // The catalog fetches over the sidecar, which may not be up yet on first
  // paint — read the cache straight away and refresh once it resolves. A bridge
  // without a backend (web preview, tests) must not reject into the effect.
  useEffect(() => {
    let alive = true;
    void ensureSkillsList()
      .then((rows) => {
        if (alive) setCatalog(rows);
      })
      .catch(() => {});
    void ensureSidecar()
      .then((url) => {
        if (!alive || !url) return;
        void listPlugins().then((out) => {
          if (alive && !("error" in out)) setPlugins(out);
        });
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  const usage: TurnUsage = turnUsage(messages);
  const owners = usagePlugins(usage, catalog, plugins);
  // A plugin the agent LOADED this turn (load_plugin / plugin run) reads
  // "Loaded this turn"; one whose skill or connector was used reads "In use".
  const loadedPlugins = new Set(
    (usage.plugins ?? []).map((p) => pluginDisplayName(p.name, plugins)),
  );

  // No plugin used this turn → NO card.
  if (owners.length === 0) return null;

  return (
    <div
      className={`sidebar-panel usage-docked${collapsed ? " collapsed" : ""}`}
      dir="ltr"
    >
      <div
        className="sidebar-panel-head"
        role="button"
        tabIndex={0}
        title="Click to collapse"
        onClick={() => setCollapsed((v) => !v)}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            setCollapsed((v) => !v);
          }
        }}
      >
        <span className="sidebar-panel-chevron">
          <PanelChevron collapsed={collapsed} />
        </span>
        <span className="sidebar-panel-icon">
          <ToolsIcon />
        </span>
        <span className="sidebar-panel-title">This turn's tools</span>
        <span className="sidebar-panel-count">{owners.length}</span>
      </div>
      {!collapsed && (
        <div className="tu-body">
          <ul className="tu-list">
            {owners.map((name) => {
              const loaded = loadedPlugins.has(name);
              return (
                <li
                  key={`plugin-${name}`}
                  className="tu-row used"
                  title={
                    loaded
                      ? "Loaded by the agent this turn"
                      : "Its skill or connector was used this turn"
                  }
                >
                  <span className="tu-icon plugin" aria-hidden="true">
                    <TuPluginIcon />
                  </span>
                  <span className="tu-main">
                    <span className="tu-name">{name}</span>
                    <span className="tu-sub">
                      {loaded ? "Loaded this turn" : "In use this turn"}
                    </span>
                  </span>
                  <span className="tu-state used">Used</span>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </div>
  );
}

/** Docked "This turn's tools" card — the right panel's variant. It reads the
 *  ACTIVE chat and dir from the store exactly like TodosSection does, so the
 *  panel never pipes messages through and switching chats switches both cards
 *  at once. */
export function TurnUsagePanel() {
  const chat = useStore(
    (s) => s.chats.find((c) => c.id === s.activeChatId) ?? null,
  );
  // The index row carries no `messages` — the transcript panel hydrates the
  // active chat, but this card can mount first (panel reopened, chat just
  // switched) and would then report an empty turn. Ask for the NEWEST page
  // only: this card describes the current turn, which is always in the tail,
  // and a full hydration here would load the entire history on every switch.
  const needsBody = chat?.hydrated === false;
  const chatId = chat?.id ?? "";
  useEffect(() => {
    if (chatId && needsBody) void ensureChatTail(chatId);
  }, [chatId, needsBody]);
  return <TurnUsageSection messages={needsBody ? [] : (chat?.messages ?? [])} />;
}
