/**
 * Renderer side of the editor's native tools: the formatter and the language
 * server (Rust commands in `editor_tools.rs`).
 *
 * Desktop only. The web build has no native process to run, so every call there
 * rejects with "unavailable" and callers simply treat the feature as absent.
 */
import { isWebMode, webCall } from "./webBridge";

type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

let invokeP: Promise<Invoke | null> | null = null;
function invokeFn(): Promise<Invoke | null> {
  if (isWebMode()) return Promise.resolve(null);
  invokeP ??= import("@tauri-apps/api/core")
    .then((m) => m.invoke as Invoke)
    .catch(() => null);
  return invokeP;
}

async function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  // Serve mode has no Tauri IPC, but the language servers run on that same
  // machine: route through `/web/call`, whose `editor_*` arms wrap the very
  // functions the Tauri commands do. Without this every language reported
  // "unavailable" in the browser.
  if (isWebMode()) return webCall<T>(cmd, args);
  const invoke = await invokeFn();
  if (!invoke) throw new Error("unavailable");
  return invoke<T>(cmd, args);
}

export type FormatResult =
  | { status: "formatted"; tool: string; text: string }
  | { status: "unchanged"; tool: string }
  | { status: "unavailable"; reason?: string }
  | { status: "error"; tool?: string; error: string };

export interface LspStatus {
  /** Absent when no language server exists for this file type. */
  language?: string;
  server?: string | null;
  /** The server binary is installed. */
  available: boolean;
  /** A recipe exists to install this server automatically. */
  installable?: boolean;
  /** A server for this language holds a whole-project index (GBs of memory). */
  heavy?: boolean;
  /** A server for this project and language is already running. */
  warm?: boolean;
  reason?: string;
}

export interface LspCompletionItem {
  label: string;
  labelDetails?: { detail?: string; description?: string } | null;
  kind?: number | null;
  detail?: string | null;
  insertText?: string | null;
  /** 1 = plain text, 2 = snippet. */
  insertTextFormat?: number | null;
  filterText?: string | null;
  sortText?: string | null;
  textEdit?: {
    newText: string;
    range?: LspRange;
    insert?: LspRange;
    replace?: LspRange;
  } | null;
  documentation?: string | null;
}

export interface LspRange {
  start: { line: number; character: number };
  end: { line: number; character: number };
}

export interface LspLocation {
  /** Absolute path of the target file. */
  path: string;
  /** 0-based. */
  line: number;
  character: number;
}

export interface LspDiagnostic {
  line: number;
  character: number;
  endLine: number;
  endCharacter: number;
  /** 1 error, 2 warning, 3 info, 4 hint. */
  severity: number;
  message: string;
  source?: string | null;
  code?: string | null;
}

export type LocationKind = "definition" | "typeDefinition" | "implementation" | "references";

export const formatText = (root: string, rel: string, text: string) =>
  call<FormatResult>("editor_format", { root, rel, text });

export interface InstallResult {
  /** `present`: already installed (a background refresh may have started). */
  status: "present" | "installed" | "unsupported" | "error";
  error?: string;
}

/** Install the language server for this file, or refresh it when it exists. */
export const lspInstall = (root: string, rel: string) =>
  call<InstallResult>("editor_lsp_install", { root, rel });

export const lspStatus = (root: string, rel: string) =>
  call<LspStatus>("editor_lsp_status", { root, rel });

export const lspSync = (root: string, rel: string, text: string, allowCold: boolean) =>
  call<boolean>("editor_lsp_sync", { root, rel, text, allowCold });

export const lspCompletion = (
  root: string,
  rel: string,
  line: number,
  character: number,
  trigger?: string,
) =>
  call<{ items: LspCompletionItem[]; isIncomplete: boolean }>("editor_lsp_completion", {
    root,
    rel,
    line,
    character,
    trigger: trigger ?? null,
  });

export const lspHover = (root: string, rel: string, line: number, character: number) =>
  call<{ text: string }>("editor_lsp_hover", { root, rel, line, character });

export const lspLocations = (
  root: string,
  rel: string,
  kind: LocationKind,
  line: number,
  character: number,
) => call<LspLocation[]>("editor_lsp_locations", { root, rel, kind, line, character });

export const lspDiagnostics = (root: string, rel: string, waitMs: number) =>
  call<{ pending: boolean; items: LspDiagnostic[] }>("editor_lsp_diagnostics", {
    root,
    rel,
    waitMs,
  });

export const lspClose = (root: string, rel: string) =>
  call<boolean>("editor_lsp_close", { root, rel });
