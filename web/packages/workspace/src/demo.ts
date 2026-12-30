// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// WS-DEMO: the Workspace API answered in this browser, for the website's demo
// (canvas.casualoffice.org/workspace-demo/). Acme, Priya signed in, two workspaces with folders,
// one file of each type, members, teams and Trash. State lives in memory and starts over on a
// reload: nothing is saved. Files open in the editor's own `#demo` (a local Y.Doc), next to this
// page at ../app/ on the site, or /app/ on a server; typed files open in app mode with the
// Workspace's header (`chrome=host`), and new files start empty, of their type.

import { ApiError, type Card, type FileType, type Me, type Space } from "./api";
import { absUrl } from "./router";

const H = 3_600_000;
const D = 24 * H;
const now = Date.now();

/** Where the editor is: built next to this page on the site, or the server's /app/. */
const EDITOR = new URL(import.meta.env.VITE_WS_DEMO === "1" ? "../app/" : "/app/", location.href).href;

interface DemoUser {
  id: string;
  name: string;
  email: string;
  role: "owner" | "admin" | "member" | "guest";
  color: string;
  status: string;
  lastActiveAt: number | null;
  signIn: string;
  teams: string[];
}

interface DemoFile {
  id: string;
  name: string;
  type: FileType;
  workspaceId: string;
  folderId: string | null;
  updatedAt: number;
  updatedBy: string;
  size: number;
  version: number;
  star: boolean;
  isTemplate: boolean;
  /** Opens the editor's sample of its type; otherwise it starts empty. */
  sample: boolean;
  /** What search finds in it besides its name. */
  text: string;
  shared: boolean;
  createdAt?: number;
  deletedAt?: number;
  grants: { principalKind: "user" | "team"; principalId: string; role: string }[];
  link: { access: string; role: string; expiresAt: number | null; password: string; token: string };
}

interface DemoFolder {
  id: string;
  workspaceId: string;
  parentId: string | null;
  name: string;
  deletedAt?: number;
}

const USERS: DemoUser[] = [
  { id: "u_priya", name: "Priya Shah", email: "priya@acme.example", role: "owner", color: "#2a5ad7", status: "active", lastActiveAt: now, signIn: "Password and passkey", teams: ["Product"] },
  { id: "u_asha", name: "Asha Rao", email: "asha@acme.example", role: "admin", color: "#7a45f0", status: "active", lastActiveAt: now - 2 * H, signIn: "Passkey", teams: ["Design", "Product"] },
  { id: "u_ravi", name: "Ravi Menon", email: "ravi@acme.example", role: "member", color: "#e5602a", status: "active", lastActiveAt: now - 5 * H, signIn: "Password", teams: ["Engineering"] },
  { id: "u_lin", name: "Lin Zhou", email: "lin@acme.example", role: "member", color: "#0e9a78", status: "active", lastActiveAt: now - D, signIn: "Password", teams: ["Engineering"] },
  { id: "u_sam", name: "Sam Ortiz", email: "sam@partner.example", role: "guest", color: "#d63f78", status: "active", lastActiveAt: now - 3 * D, signIn: "Password", teams: [] },
];

const TEAMS = [
  { id: "t_product", name: "Product" },
  { id: "t_design", name: "Design" },
  { id: "t_eng", name: "Engineering" },
];

const ME = USERS[0]!;
let seq = 100;
const id = (p: string) => `${p}${(++seq).toString(36)}${Math.random().toString(36).slice(2, 6)}`;
const token = () => Math.random().toString(36).slice(2, 12);

function demoState() {
  const spaces: (Omit<Space, "folders" | "role" | "member"> & { members: string[] })[] = [
    { id: "w_general", name: "General", icon: "", color: "blue", visibility: "open", personal: false, description: "Everyone at Acme.", members: USERS.map((u) => u.id) },
    { id: "w_welcome", name: "Welcome", icon: "", color: "green", visibility: "open", personal: false, description: "Start here: one file of each type.", members: USERS.map((u) => u.id) },
  ];
  const folders: DemoFolder[] = [
    { id: "f_planning", workspaceId: "w_general", parentId: null, name: "Planning" },
    { id: "f_design", workspaceId: "w_general", parentId: null, name: "Design" },
    { id: "f_q4", workspaceId: "w_general", parentId: "f_planning", name: "Q4" },
    { id: "f_start", workspaceId: "w_welcome", parentId: null, name: "Getting started" },
    { id: "f_archive", workspaceId: "w_general", parentId: null, name: "Archive 2025", deletedAt: now - 4 * D },
  ];
  const file = (f: Partial<DemoFile> & Pick<DemoFile, "id" | "name" | "type" | "workspaceId">): DemoFile => ({
    folderId: null, updatedAt: now - H, updatedBy: "Priya Shah", size: 24_000, version: 12, star: false, isTemplate: false, sample: true, text: "", shared: false,
    grants: [{ principalKind: "user", principalId: ME.id, role: "full" }],
    link: { access: "org", role: "view", expiresAt: null, password: "", token: token() },
    ...f,
  });
  const files: DemoFile[] = [
    file({ id: "c_sprint", name: "Sprint 42 planning", type: "document", workspaceId: "w_general", folderId: "f_planning", updatedAt: now - 12 * 60_000, updatedBy: "Lin Zhou", version: 18, star: true, isTemplate: true,
      text: "Sprint goal: ship the embed SDK beta to two internal hosts, a meeting app and a chat app. Decisions: the file stays in the host; autosave runs every 60 seconds. Notes from Monday. Backlog. How a session flows.",
      grants: [{ principalKind: "user", principalId: ME.id, role: "full" }, { principalKind: "team", principalId: "t_eng", role: "edit" }, { principalKind: "user", principalId: "u_sam", role: "comment" }] }),
    file({ id: "c_budget", name: "Launch budget", type: "spreadsheet", workspaceId: "w_general", folderId: "f_planning", updatedAt: now - 40 * 60_000, updatedBy: "Asha Rao", version: 9,
      text: "Item Total Qty Price. Venue hire 4200. Catering lunch 120 × 38. Lanyards 400 × 2.4. Stage AV 1850. Total." }),
    file({ id: "c_board", name: "Launch plan board", type: "whiteboard", workspaceId: "w_general", folderId: "f_design", updatedAt: now - 3 * H, updatedBy: "Ravi Menon", version: 7,
      text: "How a session flows: the host app launches the editor, people edit together, autosave writes the file back to the host." }),
    file({ id: "c_backlog", name: "Product backlog", type: "database", workspaceId: "w_welcome", folderId: "f_start", updatedAt: now - D - 2 * H, updatedBy: "Asha Rao", version: 23, shared: true,
      text: "Tasks with status, owner, start, estimate and blocked by. Table, board, calendar and timeline views." }),
    file({ id: "c_old", name: "Old roadmap", type: "document", workspaceId: "w_general", folderId: null, updatedAt: now - 20 * D, version: 31, deletedAt: now - 2 * D, text: "The 2025 roadmap." }),
    file({ id: "c_retro", name: "Retro notes", type: "document", workspaceId: "w_general", folderId: "f_archive", updatedAt: now - 30 * D, version: 6, deletedAt: now - 4 * D, text: "What went well." }),
  ];
  const invites = [{ id: "i_1", kind: "org", role: "member", email: "noor@acme.example" as string | null, expiresAt: now + 6 * D }];
  const notes = [
    { id: "n_1", kind: "mention", canvasId: "c_sprint", excerpt: "@Priya can you review the mention list redesign by Dec 6?", at: now - 25 * 60_000, read: false, canvasName: "Sprint 42 planning", byName: "Asha Rao" },
    { id: "n_3", kind: "joined", excerpt: "Lin Zhou joined Acme from your invite.", at: now - 3 * D, read: true, byName: "Lin Zhou", canvasId: undefined as string | undefined, canvasName: undefined as string | undefined },
    { id: "n_2", kind: "share", canvasId: "c_backlog", excerpt: "Asha shared “Product backlog” with you", at: now - D, read: true, canvasName: "Product backlog", byName: "Asha Rao" },
  ];
  const settings = {
    orgName: "Acme", publicUrl: "https://canvas.acme.example",
    publicLinks: { allowed: true, maxRole: "edit", defaultExpiryDays: 0, requirePassword: false },
    trashDays: 30, history: { allHours: 24, hourlyDays: 7, dailyDays: 90 }, signupDomains: ["acme.example"], membersCreateWorkspaces: true,
    accent: "#2a5ad7", signInMessage: "",
    smtp: { enabled: false, host: "", port: 587, security: "starttls", username: "", password: "", hasPassword: false, from: "" },
    backups: { enabled: true, schedule: "daily", hour: 2, keep: 14 },
  };
  return { spaces, folders, files, invites, notes, settings, users: USERS.map((u) => ({ ...u, teams: [...u.teams] })), checklist: { account: true, invite: true, signIn: true, email: false, backup: false, dismissed: false } };
}

const fail = (status: number, message: string, code = "DEMO"): never => {
  throw new ApiError(status, code, message);
};

/** The editor launch for a file: `#demo`, typed and named, with the Workspace's header. */
function launchUrl(f: DemoFile, role = "edit"): string {
  const p = new URLSearchParams({ chrome: "host", name: f.name });
  if (f.type !== "document") p.set("app", f.type);
  if (!f.sample) p.set("new", "1");
  if (role !== "edit") p.set("role", role);
  return `${EDITOR}#demo&${p}`;
}

export function demoApi() {
  const st = demoState();
  const space = (wid: string) => st.spaces.find((s) => s.id === wid);
  const folder = (fid: string | null) => (fid ? st.folders.find((f) => f.id === fid && !f.deletedAt) : undefined);
  const live = () => st.files.filter((f) => !f.deletedAt && !(f.folderId && st.folders.find((x) => x.id === f.folderId)?.deletedAt));
  const get = (cid: string) => live().find((f) => f.id === cid) ?? fail(404, "This file doesn't exist, or you don't have access to it.", "NOT_FOUND");
  const card = (f: DemoFile): Card => ({
    id: f.id, name: f.name, type: f.type, workspaceId: f.workspaceId, workspace: space(f.workspaceId)?.name, folderId: f.folderId, folder: folder(f.folderId)?.name ?? null,
    updatedAt: f.updatedAt, createdAt: f.createdAt ?? f.updatedAt - f.version * 3 * H, updatedBy: f.updatedBy, size: f.size, version: f.version, star: f.star, role: "full", isTemplate: f.isTemplate,
  });
  const recent = () => live().sort((a, b) => b.updatedAt - a.updatedAt).map(card);
  const location_ = (f: DemoFile) => [space(f.workspaceId)?.name, folder(f.folderId)?.name].filter(Boolean).join(" › ");
  const me = (): Me => ({ id: ME.id, name: st.users[0]!.name, email: ME.email, role: ME.role, color: ME.color, org: { name: st.settings.orgName, accent: st.settings.accent, publicLinks: true }, unread: st.notes.filter((n) => !n.read).length });
  const userName = (uid: string) => st.users.find((u) => u.id === uid)?.name ?? uid;
  const create = (b: { type?: FileType; templateId?: string; workspaceId: string; folderId?: string }) => {
    const tpl = b.templateId ? get(b.templateId) : null;
    const type = (tpl?.type ?? b.type ?? "document") as FileType;
    const label = { document: "document", spreadsheet: "spreadsheet", whiteboard: "whiteboard", database: "database" }[type];
    const f: DemoFile = {
      id: id("c_"), name: tpl ? tpl.name : `Untitled ${label}`, type, workspaceId: b.workspaceId, folderId: b.folderId ?? null, updatedAt: Date.now(), updatedBy: st.users[0]!.name,
      size: 0, version: 1, star: false, isTemplate: false, sample: !!tpl?.sample, text: tpl?.text ?? "", shared: false,
      grants: [{ principalKind: "user", principalId: ME.id, role: "full" }], link: { access: "org", role: "view", expiresAt: null, password: "", token: token() },
    };
    st.files.push(f);
    return f;
  };
  const shares = (f: DemoFile) => ({
    canEdit: true,
    direct: f.grants.map((g) => ({ ...g, name: g.principalKind === "team" ? TEAMS.find((t) => t.id === g.principalId)?.name ?? "" : userName(g.principalId), detail: g.principalKind === "team" ? "Team" : st.users.find((u) => u.id === g.principalId)?.email ?? "" })),
    inherited: [{ from: space(f.workspaceId)?.name ?? "", fromKind: "workspace", fromId: f.workspaceId, grant: { principalKind: "team" as const, principalId: "everyone", name: "Everyone at Acme", detail: "Workspace members", role: "edit" } }],
    link: { access: f.link.access, role: f.link.role, expiresAt: f.link.expiresAt, hasPassword: !!f.link.password, url: f.link.access === "public" ? absUrl(`/l/${f.link.token}`) : absUrl(`/c/${f.id}`), publicAllowed: st.settings.publicLinks.allowed, publicMaxRole: st.settings.publicLinks.maxRole, requirePassword: false, defaultExpiryDays: 0 },
  });
  const versions = (f: DemoFile) => {
    const out: { version: number; at: number; kind: string; name: string | null; authors: string[] }[] = [];
    const who = [f.updatedBy, "Asha Rao", "Ravi Menon"];
    for (let i = 0; i < Math.min(f.version, 6); i++) out.push({ version: f.version - i, at: f.updatedAt - i * 47 * 60_000 - (i > 2 ? D : 0), kind: i === 3 ? "named" : "auto", name: i === 3 ? "Before the review" : null, authors: [who[i % 3]!] });
    return { versions: f.sample ? out : out.slice(0, 1) };
  };
  const search = (q: URLSearchParams) => {
    const words = (q.get("q") ?? "").toLowerCase().split(/\W+/).filter(Boolean);
    const type = q.get("type");
    const ws = q.get("workspace");
    const items = live()
      .filter((f) => (!type || f.type === type) && (!ws || f.workspaceId === ws))
      .filter((f) => words.length && words.every((w) => `${f.name} ${f.text}`.toLowerCase().includes(w)))
      .map((f) => {
        const at = Math.max(0, f.text.toLowerCase().indexOf(words[0]!) - 40);
        return { fileId: f.id, title: f.name, path: location_(f), snippet: f.text ? (at ? "…" : "") + f.text.slice(at, at + 140) : "", type: f.type };
      });
    return { items };
  };
  const trash = () => ({
    days: st.settings.trashDays,
    items: [
      ...st.folders.filter((f) => f.deletedAt).map((f) => ({ kind: "folder" as const, id: f.id, name: f.name, location: space(f.workspaceId)?.name, deletedByName: "Asha Rao", deletedAt: f.deletedAt!, purgeAt: f.deletedAt! + 30 * D, files: st.files.filter((x) => x.folderId === f.id).length })),
      ...st.files.filter((f) => f.deletedAt).map((f) => ({ kind: "canvas" as const, id: f.id, name: f.name, type: f.type, location: location_(f) || space(f.workspaceId)?.name, deletedByName: st.users[0]!.name, deletedAt: f.deletedAt!, purgeAt: f.deletedAt! + 30 * D })),
    ].sort((a, b) => b.deletedAt - a.deletedAt),
  });

  let aiApps = [
    { id: "t_laptop", name: "Laptop assistant", readOnly: false, createdAt: now - 12 * D, expiresAt: now + 78 * D, lastUsedAt: now - 5 * 60_000 },
    { id: "t_notes", name: "Meeting notes", readOnly: true, createdAt: now - 85 * D, expiresAt: now + 5 * D, lastUsedAt: now - D },
    { id: "t_old", name: "Old desktop", readOnly: false, createdAt: now - 102 * D, expiresAt: now - 12 * D, lastUsedAt: now - 40 * D },
  ];
  type Route = [string, RegExp, (m: string[], body: any, q: URLSearchParams) => unknown];
  const routes: Route[] = [
    ["GET", /^\/setup$/, () => ({ needsSetup: false, codeRequired: false, publicUrl: null })],
    ["GET", /^\/me$/, () => me()],
    ["PATCH", /^\/me$/, (_, b) => void (b?.name && (st.users[0]!.name = String(b.name)))],
    ["POST", /^\/me\/password$/, () => fail(400, "Demo: passwords need a server")],
    ["GET", /^\/branding$/, () => ({ orgName: st.settings.orgName, accent: st.settings.accent, signInMessage: "This is the demo: any e-mail and password sign you in." })],
    ["POST", /^\/auth\/login$/, () => ({})],
    ["POST", /^\/auth\/logout$/, () => ({})],
    ["DELETE", /^\/auth\/sessions\/others$/, () => ({ signedOut: 0 })],
    ["GET", /^\/passkeys$/, () => ({ passkeys: [] })],
    ["GET", /^\/me\/ai-tokens$/, () => ({ enabled: true, tokens: aiApps.map((a) => ({ ...a, expired: a.expiresAt <= Date.now() })) })],
    ["POST", /^\/me\/ai-tokens$/, () => fail(400, "Demo: connecting an app needs a server")],
    ["DELETE", /^\/me\/ai-tokens\/([\w-]+)$/, ([, id]) => void (aiApps = aiApps.filter((a) => a.id !== id))],
    ["POST", /^\/passkeys\//, () => fail(400, "Demo: passkeys need a server")],
    ["GET", /^\/home$/, () => ({ workspaces: spaces(), recent: recent().slice(0, 12), favourites: live().filter((f) => f.star).length })],
    ["GET", /^\/canvases$/, (_, __, q) => {
      const view = q.get("view"), fid = q.get("folder"), wid = q.get("workspace"), type = q.get("type");
      let l = live();
      if (view === "favourites") l = l.filter((f) => f.star);
      if (view === "shared") l = l.filter((f) => f.shared);
      if (fid) l = l.filter((f) => f.folderId === fid);
      else if (wid) l = l.filter((f) => f.workspaceId === wid);
      if (type) l = l.filter((f) => f.type === type);
      return { canvases: l.sort((a, b) => b.updatedAt - a.updatedAt).map(card) };
    }],
    ["POST", /^\/canvases$/, (_, b) => ({ id: create(b).id })],
    ["GET", /^\/canvases\/([\w-]+)$/, ([, c]) => {
      const f = get(c!);
      return { canvas: card(f), location: location_(f) };
    }],
    ["PATCH", /^\/canvases\/([\w-]+)$/, ([, c], b) => {
      const f = get(c!);
      if (typeof b?.name === "string" && b.name.trim()) f.name = b.name.trim().slice(0, 200);
      if (typeof b?.isTemplate === "boolean") f.isTemplate = b.isTemplate;
      // Move: a folder id, or "" for the workspace's top level (WSUX-02).
      if (typeof b?.workspaceId === "string" || typeof b?.folderId === "string") {
        const ws = b.workspaceId ?? f.workspaceId;
        if (!space(ws)) fail(404, "That workspace doesn't exist.", "NOT_FOUND");
        if (b.folderId && folder(b.folderId)?.workspaceId !== ws) fail(404, "That folder doesn't exist.", "NOT_FOUND");
        f.workspaceId = ws;
        f.folderId = b.folderId || null;
      }
    }],
    ["DELETE", /^\/canvases\/([\w-]+)$/, ([, c]) => void (get(c!).deletedAt = Date.now())],
    ["POST", /^\/canvases\/([\w-]+)\/duplicate$/, ([, c]) => {
      const f = get(c!);
      const n = { ...f, id: id("c_"), name: `${f.name} (copy)`, star: false, isTemplate: false, version: 1, updatedAt: Date.now(), grants: [...f.grants], link: { ...f.link, access: "org", token: token() } };
      st.files.push(n);
      return { id: n.id };
    }],
    ["PUT", /^\/canvases\/([\w-]+)\/star$/, ([, c]) => void (get(c!).star = true)],
    ["DELETE", /^\/canvases\/([\w-]+)\/star$/, ([, c]) => void (get(c!).star = false)],
    ["POST", /^\/canvases\/([\w-]+)\/launch$/, ([, c]) => {
      const f = get(c!);
      return { token: launchUrl(f) };
    }],
    ["GET", /^\/canvases\/([\w-]+)\/versions$/, ([, c]) => versions(get(c!))],
    ["GET", /^\/canvases\/([\w-]+)\/shares$/, ([, c]) => shares(get(c!))],
    ["PUT", /^\/canvases\/([\w-]+)\/shares$/, ([, c], b) => {
      const f = get(c!);
      f.grants = f.grants.filter((g) => !(g.principalKind === b.principalKind && g.principalId === b.principalId));
      if (b.role) f.grants.push({ principalKind: b.principalKind, principalId: b.principalId, role: b.role });
    }],
    ["PUT", /^\/canvases\/([\w-]+)\/link$/, ([, c], b) => {
      const f = get(c!);
      if (b.access) f.link.access = b.access;
      if (b.role) f.link.role = b.role;
      if (typeof b.expiresDays === "number") f.link.expiresAt = b.expiresDays ? Date.now() + b.expiresDays * D : null;
      if (typeof b.password === "string") f.link.password = b.password;
    }],
    ["GET", /^\/links\/([\w-]+)$/, ([, t]) => {
      const f = live().find((x) => x.link.token === t && x.link.access === "public") ?? fail(404, "This link was turned off or has expired.", "NOT_FOUND");
      return { name: f.name, type: f.type, role: f.link.role, needsPassword: !!f.link.password, org: st.settings.orgName };
    }],
    ["POST", /^\/links\/([\w-]+)\/open$/, ([, t], b) => {
      const f = live().find((x) => x.link.token === t && x.link.access === "public") ?? fail(404, "This link was turned off or has expired.", "NOT_FOUND");
      if (f.link.password && b?.password !== f.link.password) fail(403, "That password isn't right.", "PASSWORD");
      return { token: launchUrl(f, f.link.role), type: f.type, name: f.name, role: f.link.role };
    }],
    ["POST", /^\/folders$/, (_, b) => {
      const f = { id: id("f_"), workspaceId: b.workspaceId, parentId: b.parentId ?? null, name: String(b.name).slice(0, 120) };
      st.folders.push(f);
      return { id: f.id };
    }],
    ["PATCH", /^\/folders\/([\w-]+)$/, ([, i], b) => {
      const f = folder(i!) ?? fail(404, "That folder doesn't exist.", "NOT_FOUND");
      if (typeof b?.name === "string" && b.name.trim()) f.name = b.name.trim().slice(0, 120);
      if (typeof b?.parentId === "string") {
        for (let c: string | null = b.parentId || null; c; c = folder(c)?.parentId ?? null) if (c === f.id) fail(400, "A folder can't go inside itself.", "CYCLE");
        f.parentId = b.parentId || null;
      }
    }],
    ["DELETE", /^\/folders\/([\w-]+)$/, ([, i]) => void ((folder(i!) ?? fail(404, "That folder doesn't exist.", "NOT_FOUND")).deletedAt = Date.now())],
    ["POST", /^\/workspaces$/, (_, b) => {
      const name = String(b?.name ?? "").trim().slice(0, 80) || fail(400, "Give it a name.", "NAME");
      if (st.spaces.some((s) => s.name.toLowerCase() === name.toLowerCase())) fail(409, "There is a workspace with that name.", "NAME");
      const s = { id: id("w_"), name, icon: "", color: "purple", visibility: "open" as const, personal: false, description: "", members: [ME.id] };
      st.spaces.push(s);
      return { id: s.id };
    }],
    ["PATCH", /^\/workspaces\/([\w-]+)$/, ([, w], b) => {
      const s = space(w!) ?? fail(404, "That workspace doesn't exist.", "NOT_FOUND");
      if (typeof b?.name === "string" && b.name.trim()) s.name = b.name.trim().slice(0, 80);
    }],
    ["POST", /^\/workspaces\/([\w-]+)\/join$/, ([, w]) => void space(w!)?.members.push(ME.id)],
    ["GET", /^\/search$/, (_, __, q) => search(q)],
    ["GET", /^\/people$/, (_, __, q) => {
      const s = (q.get("q") ?? "").toLowerCase();
      return {
        people: st.users.filter((u) => u.id !== ME.id && (u.name + u.email).toLowerCase().includes(s)).map(({ id, name, email, role, color }) => ({ id, name, email, role, color })),
        teams: TEAMS.filter((t) => t.name.toLowerCase().includes(s)),
      };
    }],
    ["GET", /^\/trash$/, () => trash()],
    ["POST", /^\/trash\/(canvas|folder)\/([\w-]+)\/restore$/, ([, k, i]) => {
      const x = k === "canvas" ? st.files.find((f) => f.id === i) : st.folders.find((f) => f.id === i);
      if (x) delete x.deletedAt;
      return {};
    }],
    ["DELETE", /^\/trash\/(canvas|folder)\/([\w-]+)$/, ([, k, i]) => {
      if (k === "canvas") st.files = st.files.filter((f) => f.id !== i);
      else (st.folders = st.folders.filter((f) => f.id !== i)), (st.files = st.files.filter((f) => f.folderId !== i));
    }],
    ["GET", /^\/notifications$/, () => ({ items: [...st.notes] })],
    ["POST", /^\/notifications\/read$/, () => void st.notes.forEach((n) => (n.read = true))],
    ["GET", /^\/admin\/checklist$/, () => ({ ...st.checklist })],
    ["POST", /^\/admin\/checklist\/dismiss$/, () => void (st.checklist.dismissed = true)],
    ["GET", /^\/admin\/users$/, () => ({ users: st.users })],
    ["PATCH", /^\/admin\/users\/([\w-]+)$/, ([, u], b) => {
      const x = st.users.find((y) => y.id === u) ?? fail(404, "Nobody by that id", "NOT_FOUND");
      if (x.id === ME.id) fail(400, "You can't change your own role or status.");
      if (b.role) x.role = b.role;
      if (b.status) x.status = b.status;
    }],
    ["POST", /^\/admin\/users\/([\w-]+)\/reset-link$/, () => ({ url: absUrl(`/reset/${token()}`) })],
    ["GET", /^\/admin\/teams$/, () => ({ teams: TEAMS.map((t) => { const m = st.users.filter((u) => u.teams.includes(t.name)); return { ...t, count: m.length, members: m.map(({ id, name }) => ({ id, name })) }; }) })],
    ["POST", /^\/admin\/teams$/, (_, b) => void TEAMS.push({ id: id("t_"), name: String(b.name).slice(0, 80) })],
    ["PUT", /^\/admin\/teams\/([\w-]+)\/members\/([\w-]+)$/, ([, t, u]) => {
      const team = TEAMS.find((x) => x.id === t), user = st.users.find((x) => x.id === u);
      if (team && user && !user.teams.includes(team.name)) user.teams.push(team.name);
    }],
    ["GET", /^\/invites$/, () => ({ invites: st.invites })],
    ["POST", /^\/invites$/, (_, b) => {
      const i = { id: id("i_"), kind: b.kind, role: b.role, email: b.email ?? null, expiresAt: Date.now() + 7 * D };
      if (b.kind === "org") st.invites.push(i);
      return { url: absUrl(`/invite/${token()}`) };
    }],
    ["DELETE", /^\/invites\/([\w-]+)$/, ([, i]) => void (st.invites = st.invites.filter((x) => x.id !== i))],
    ["GET", /^\/admin\/settings$/, () => ({ settings: structuredClone(st.settings), locked: { publicUrl: false, publicLinksAllowed: false, publicLinksMaxRole: false } })],
    // Settings › Save says "Demo: not saved" (pages.tsx); the organisation keeps its settings.
    ["PUT", /^\/admin\/settings$/, () => ({})],
    ["GET", /^\/admin\/about$/, () => ({ version: "0.4.5", license: "Apache-2.0", database: "In this browser (demo)", storage: "Nothing is stored", canvases: live().length, users: st.users.length })],
    ["GET", /^\/admin\/backups$/, () => ({ backups: [], dir: "backups/", last: null, next: null, database: "sqlite" })],
    ["POST", /^\/admin\/backups$/, () => fail(400, "Demo: backups need a server")],
  ];

  function spaces(): Space[] {
    return st.spaces.map(({ members, ...s }) => ({
      ...s, role: members.includes(ME.id) ? "member" : null, member: members.includes(ME.id),
      folders: st.folders.filter((f) => f.workspaceId === s.id && !f.deletedAt).map(({ id, parentId, name }) => ({ id, parentId, name })),
    }));
  }

  return async (method: string, path: string, body?: unknown): Promise<unknown> => {
    const [p, qs] = path.split("?") as [string, string | undefined];
    const q = new URLSearchParams(qs ?? "");
    // A real request takes a moment; keep the app's loading states honest, but quick.
    await new Promise((r) => setTimeout(r, 15));
    for (const [m, re, fn] of routes) {
      const hit = m === method ? p.match(re) : null;
      if (hit) return structuredClone(fn(hit, body, q) ?? {});
    }
    return fail(404, "That isn't available in the demo.", "NOT_IN_DEMO");
  };
}
