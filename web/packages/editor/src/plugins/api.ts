// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// `/v1/plugins…?ticket=` (PLUG-05/06): the marketplace and manager as this session's person.
// The server decides everything (perms.plugins, policy, signatures); errors carry its code and
// sentence, which the UI shows as they are.
import type { Details, Item, Overview, Policy, Request } from "./model";

export interface PluginError extends Error {
  status: number;
  code: string;
  /** PLUGIN_CONSENT_REQUIRED: every permission to accept. */
  permissions?: string[];
  who?: string;
}

async function call<T>(ticket: string, method: string, path: string, body?: unknown, raw?: Blob): Promise<T> {
  const sep = path.includes("?") ? "&" : "?";
  const r = await fetch(`/v1/plugins${path}${sep}ticket=${encodeURIComponent(ticket)}`, {
    method,
    headers: raw ? { "content-type": "application/octet-stream" } : body ? { "content-type": "application/json" } : undefined,
    body: raw ?? (body ? JSON.stringify(body) : undefined),
  });
  const j = (await r.json().catch(() => ({}))) as Record<string, unknown>;
  if (!r.ok) {
    throw Object.assign(new Error(String(j.detail ?? `HTTP ${r.status}`)), {
      status: r.status,
      code: String(j.code ?? ""),
      permissions: Array.isArray(j.permissions) ? (j.permissions as string[]) : undefined,
      who: typeof j.who === "string" ? j.who : undefined,
    }) as PluginError;
  }
  return j as T;
}

export const api = {
  overview: (t: string) => call<Overview>(t, "GET", ""),
  catalog: (t: string, q = "") => call<{ items: Item[]; admin: boolean; install: string }>(t, "GET", `/catalog${q ? `?q=${encodeURIComponent(q)}` : ""}`),
  details: (t: string, registry: string, id: string) => call<Details>(t, "GET", `/catalog/${encodeURIComponent(registry)}/${encodeURIComponent(id)}`),
  install: (t: string, b: { registry: string; id: string; version?: string; accept: string[]; requestId?: string }) => call<{ installed: { id: string; version: string } }>(t, "POST", "/install", b),
  update: (t: string, id: string, version: string, accept: string[]) => call<unknown>(t, "POST", `/${encodeURIComponent(id)}/update`, { version, accept }),
  rollback: (t: string, id: string) => call<{ installed: { version: string } }>(t, "POST", `/${encodeURIComponent(id)}/rollback`),
  patch: (t: string, id: string, b: { enabled?: boolean; pinned?: boolean }) => call<unknown>(t, "PATCH", `/${encodeURIComponent(id)}`, b),
  remove: (t: string, id: string) => call<unknown>(t, "DELETE", `/${encodeURIComponent(id)}`),
  refresh: (t: string) => call<Overview>(t, "POST", "/refresh"),
  upload: (t: string, file: Blob) => call<{ registry: string; id: string; version: string; permissions: string[] }>(t, "POST", "/upload", undefined, file),
  putPolicy: (t: string, p: Policy) => call<{ policy: Policy }>(t, "PUT", "/policy", p),
  requests: (t: string) => call<{ items: Request[] }>(t, "GET", "/requests"),
  request: (t: string, registry: string, id: string, reason: string) => call<{ request: Request }>(t, "POST", "/requests", { registry, id, reason }),
  decline: (t: string, rid: string, reason: string) => call<unknown>(t, "POST", `/requests/${encodeURIComponent(rid)}/decline`, { reason }),
  close: (t: string, rid: string) => call<unknown>(t, "POST", `/requests/${encodeURIComponent(rid)}/close`),
};
