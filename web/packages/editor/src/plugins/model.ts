// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// The marketplace's data and words (PLUG-05, ADR-083), to the approved prototype
// docs/prototypes/v05-approved/plugin-marketplace.html. Pure functions: what the server answered
// for this person, turned into categories, counts, plain-word permissions and diffs. Every rule
// (who may install, what is blocked) is decided by the server; this only explains it.

export type Kind = "block" | "view" | "command" | "importer" | "exporter" | "action" | "provider";

export interface Permissions {
  canvas?: "none" | "read" | "write";
  "view.rows"?: boolean;
  members?: boolean;
  network?: string[];
  server?: boolean;
  connections?: string[];
  "files.input"?: boolean;
}

export interface Standing {
  state: "ok" | "approval" | "blocked";
  code?: string;
  reason?: string;
  who?: string;
  needs: string[];
}

export type Action = "install" | "request" | "requested" | "ask-admin" | "installed" | "blocked";

export interface Item {
  id: string;
  version: string;
  title: string;
  summary: string;
  description?: string | null;
  publisher: { id: string; name: string; url?: string };
  categories?: string[];
  kinds: Kind[];
  permissions: Permissions;
  registry: string;
  registryTitle: string;
  verified: boolean;
  reviewed?: boolean;
  signed?: boolean;
  server?: boolean;
  updated?: number;
  size?: number;
  license?: string | null;
  source?: string | null;
  engines?: string;
  contributes?: Record<string, unknown[]>;
  standing: Standing;
  action: Action;
  installed: { version: string; enabled: boolean; state: string } | null;
}

export interface Details extends Item {
  publisherInfo: { name: string; verified: boolean; url?: string | null; keys: string[] } | null;
  versions: { version: string; updated?: number; engines?: string; manifest?: string; sha256?: string; revoked?: string | null }[];
  index: { registry: string; version: number; issued: number; expires: number; signatures: string; fresh: boolean };
  verdict?: { signed: boolean; reviewed: boolean; publisherKey?: string; marketplaceKey?: string; verifiedPublisher: boolean; indexVersion?: number };
  files?: { path: string; size: number }[];
}

export interface Installed {
  id: string;
  registry: string;
  version: string;
  previous: string;
  enabled: boolean;
  pinned: boolean;
  state: "active" | "revoked" | "refused";
  reason: string;
  approved: string[];
  title?: string | null;
  publisher?: { id: string; name: string } | null;
  kinds?: Kind[] | null;
  permissions?: Permissions | null;
  server?: boolean;
  update: { version: string; added: string[]; permissions: Permissions; needsApproval: boolean } | null;
}

export interface Policy {
  install: "admins" | "request" | "anyone-allowed-list";
  allowed: string[];
  sourcesOff: string[];
  server: boolean;
  network: string[];
  ceilings: { members: "never" | "ask" | "allow"; connections: "never" | "ask" | "allow" };
  autoUpdate: boolean;
}

export interface Overview {
  admin: boolean;
  operator: { serverCode: boolean; uploads: boolean; members: boolean; connections: boolean; registries: { name: string; title: string; signatures: string; allowUnsigned: boolean }[] };
  policy: Policy;
  installed: Installed[];
  indexes: { registry: string; title: string; version: number | null; expires: number | null; fresh: boolean; error: string | null }[];
  checkedAt: number;
  openRequests: number;
}

export interface Request {
  id: string;
  registry: string;
  pluginId: string;
  user: { id: string; name: string };
  reason: string;
  state: "open" | "approved" | "declined" | "closed";
  answer: string;
  createdAt: number;
  plugin?: { title: string; publisher: { id: string; name: string }; version: string; server?: boolean; verified?: boolean };
  standing?: Standing;
  installed?: string | null;
}

// ---------- categories ----------

export const CATEGORIES: { id: string; label: string; kinds: Kind[] }[] = [
  { id: "all", label: "All plugins", kinds: [] },
  { id: "blocks", label: "Blocks", kinds: ["block"] },
  { id: "views", label: "Database views", kinds: ["view"] },
  { id: "commands", label: "Commands", kinds: ["command"] },
  { id: "import-export", label: "Import and export", kinds: ["importer", "exporter"] },
  { id: "automation", label: "Automation", kinds: ["action"] },
  { id: "integrations", label: "Integrations", kinds: ["provider"] },
];

export interface Filters {
  category: string;
  q: string;
  verifiedOnly: boolean;
  browserOnly: boolean;
}

export const NO_FILTERS: Filters = { category: "all", q: "", verifiedOnly: false, browserOnly: false };

function inCategory(it: Item, cat: string): boolean {
  const c = CATEGORIES.find((x) => x.id === cat);
  return !c || c.kinds.length === 0 || it.kinds.some((k) => c.kinds.includes(k));
}

function passes(it: Item, f: Filters): boolean {
  if (f.verifiedOnly && !it.verified) return false;
  if (f.browserOnly && it.permissions.server) return false;
  const q = f.q.trim().toLowerCase();
  if (q && !`${it.title} ${it.summary} ${it.id} ${it.publisher.name}`.toLowerCase().includes(q)) return false;
  return true;
}

/** The items a category shows under the other filters. */
export function filterItems(items: Item[], f: Filters): Item[] {
  return items.filter((it) => inCategory(it, f.category) && passes(it, f));
}

/** Per category, how many items the other filters leave (the side list follows the filters). */
export function categoryCounts(items: Item[], f: Filters): Record<string, number> {
  const out: Record<string, number> = {};
  for (const c of CATEGORIES) out[c.id] = items.filter((it) => inCategory(it, c.id) && passes(it, f)).length;
  return out;
}

// ---------- words ----------

export const KIND_WORDS: Record<Kind, { label: string; where: string }> = {
  block: { label: "Block", where: "the / menu" },
  view: { label: "Database view", where: "Add view on any database" },
  command: { label: "Command", where: "the command menu" },
  importer: { label: "Importer", where: "Import" },
  exporter: { label: "Exporter", where: "Export" },
  action: { label: "Automation action", where: "the rule editor, under Then" },
  provider: { label: "Integration", where: "Settings, Connections" },
};

export function kindsLabel(kinds: Kind[] | null | undefined): string {
  return (kinds ?? []).map((k) => KIND_WORDS[k]?.label ?? k).join(", ");
}

/** Where people find what an installed plugin adds (the install toast names the place). */
export function whereToFind(kinds: Kind[]): string {
  const places = [...new Set(kinds.map((k) => KIND_WORDS[k]?.where).filter(Boolean))];
  return places.length ? places.join(", ") : "the editor";
}

export function hostOf(origin: string): string {
  return origin.replace(/^https:\/\//, "");
}

/** Every permission as the server names it (`canvas.read`, `network:https://…`): the list an
 *  install must accept. Mirrors `oc_plugin::manifest::Permissions::flat`. */
export function flat(p: Permissions | null | undefined): string[] {
  if (!p) return [];
  const s = new Set<string>();
  if (p.canvas === "read" || p.canvas === "write") s.add("canvas.read");
  if (p.canvas === "write") s.add("canvas.write");
  if (p["view.rows"]) s.add("view.rows");
  if (p.members) s.add("members");
  if (p.server) s.add("server");
  if (p["files.input"]) s.add("files.input");
  for (const o of p.network ?? []) s.add(`network:${o}`);
  for (const c of p.connections ?? []) s.add(`connections:${c}`);
  return [...s].sort();
}

export interface PermWords {
  key: string;
  icon: "file" | "edit" | "rows" | "users" | "globe" | "server" | "key" | "upload";
  title: string;
  detail: string;
}

/** A permission in plain words, as the details page and the consent dialog show it. */
export function permWords(key: string, org: string, allowed: string[] = []): PermWords {
  if (key.startsWith("network:")) {
    const origin = key.slice(8);
    return {
      key,
      icon: "globe",
      title: `Connect to ${hostOf(origin)}`,
      detail: allowed.includes(origin) ? "Already on your organisation's allowed list. No other address." : "Not on your allowed list yet; approving adds it for this plugin only.",
    };
  }
  if (key.startsWith("connections:")) {
    const p = key.slice(12);
    return { key, icon: "key", title: `Keep a ${p} sign-in for each person who connects`, detail: "Stored encrypted on the OpenCanvas server; disconnect any time." };
  }
  switch (key) {
    case "canvas.read":
      return { key, icon: "file", title: "Read the canvas it runs in", detail: `Only what the person using it can see in ${org}.` };
    case "canvas.write":
      return { key, icon: "edit", title: "Change the canvas it runs in", detail: "Checked like your own edits." };
    case "view.rows":
      return { key, icon: "rows", title: "See the rows shown in its view", detail: "Only rows you can see, and only the fields the view names." };
    case "members":
      return { key, icon: "users", title: "See the people on a canvas", detail: "Names and avatars of members." };
    case "server":
      return { key, icon: "server", title: "Run on the OpenCanvas server", detail: "In the sandbox: 10 s, 256 MB per call." };
    case "files.input":
      return { key, icon: "upload", title: "Read the file you choose", detail: "Only when you import it." };
    default:
      return { key, icon: "file", title: key, detail: "" };
  }
}

/** The permissions `next` adds over `prev`, and the ones it keeps. */
export function permDiff(prev: Permissions | null | undefined, next: Permissions | null | undefined): { added: string[]; kept: string[] } {
  const a = new Set(flat(prev));
  const b = flat(next);
  return { added: b.filter((k) => !a.has(k)), kept: b.filter((k) => a.has(k)) };
}

/** Who can change a blocked state, in words. */
export function whoWords(who: string | undefined): string {
  switch (who) {
    case "operator":
      return "Ask whoever runs OpenCanvas for your organisation.";
    case "admin":
      return "Your organisation's admins can change this in Policy.";
    case "publisher":
      return "A newer version from the publisher may work here.";
    default:
      return who ? `Decided by ${who}.` : "";
  }
}

/** The blocked banner's title for a standing code. */
export function blockedTitle(code: string | undefined): string {
  switch (code) {
    case "PLUGIN_UNSIGNED":
      return "This package is not signed";
    case "PLUGIN_REVOKED":
      return "Revoked and switched off";
    case "PLUGIN_INCOMPATIBLE":
      return "Needs another version of OpenCanvas";
    case "PLUGIN_SERVER_OFF":
      return "Plugins that run on the server are off";
    case "PLUGIN_SOURCE_OFF":
      return "This source is switched off";
    case "PLUGIN_CEILING":
      return "Asks for more than your policy allows";
    default:
      return "Not available";
  }
}

/** A short, honest label for the card's action button. */
export function actionLabel(a: Action): string {
  switch (a) {
    case "install":
      return "Install";
    case "request":
      return "Request";
    case "requested":
      return "Requested";
    case "ask-admin":
      return "Ask your admin";
    case "installed":
      return "Installed";
    case "blocked":
      return "Not available";
  }
}

/** "12 minutes ago", "2 hours ago", "Nov 22". */
export function ago(secs: number, now = Date.now() / 1000): string {
  if (!secs) return "never";
  const d = Math.max(0, now - secs);
  if (d < 60) return "just now";
  if (d < 3600) return `${Math.round(d / 60)} minute${Math.round(d / 60) === 1 ? "" : "s"} ago`;
  if (d < 86400) return `${Math.round(d / 3600)} hour${Math.round(d / 3600) === 1 ? "" : "s"} ago`;
  if (d < 2 * 86400) return "yesterday";
  return day(secs);
}

export function day(secs: number): string {
  return new Date(secs * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

export function size(bytes: number | undefined): string {
  if (!bytes) return "";
  return bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** Initials for an avatar. */
export function initials(name: string): string {
  const w = name.trim().split(/\s+/).filter(Boolean);
  return ((w[0]?.[0] ?? "") + (w.length > 1 ? w[w.length - 1][0] : "")).toUpperCase() || "?";
}

/** A stable tile tone per plugin (prototype tiles). */
export function tone(id: string): string {
  const tones = ["blue", "purple", "teal", "amber", "pink", "green"];
  let h = 0;
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return tones[h % tones.length];
}
