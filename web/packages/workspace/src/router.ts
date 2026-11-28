// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// A small history router: paths under /ws/. In the demo (WS-DEMO) the path is in the fragment
// (`#/c/<id>`), so the static site serves every page from one index.html.

import { useEffect, useState } from "react";
import { DEMO } from "./api";

const listeners = new Set<() => void>();

export function go(path: string, replace = false) {
  const p = path.replace(/^\/ws(?=\/|$)/, "") || "/";
  const url = DEMO ? `${location.pathname}${location.search}#${p}` : `/ws${p}`;
  if (replace) history.replaceState(null, "", url);
  else history.pushState(null, "", url);
  listeners.forEach((l) => l());
  window.scrollTo(0, 0);
}

/** The app path from the URL: `/ws/c/1` (or `#/c/1` in the demo) is `/c/1`. */
export function readPath(): string {
  if (DEMO) {
    const h = location.hash.slice(1).split("#")[0]!;
    return h.startsWith("/") ? h : "/";
  }
  return location.pathname.replace(/^\/ws/, "") || "/";
}

export function usePath(): string {
  const [p, setP] = useState(readPath);
  useEffect(() => {
    const on = () => setP(readPath());
    listeners.add(on);
    window.addEventListener("popstate", on);
    if (DEMO) window.addEventListener("hashchange", on);
    return () => {
      listeners.delete(on);
      window.removeEventListener("popstate", on);
      window.removeEventListener("hashchange", on);
    };
  }, []);
  return p;
}

/** An in-app link's href: `/ws/c/1`, or `#/c/1` in the demo. */
export const link = (path: string) => (DEMO ? `#${path}` : `/ws${path}`);

/** The full URL of an in-app path, to copy or share. */
export const absUrl = (path: string) => new URL(link(path), location.href).href;

/** After signing out: the sign-in page (the demo starts over, signed in again). */
export function signOutTo() {
  location.assign(link("/signin"));
  if (DEMO) location.reload();
}

/** Plain left clicks on in-app links navigate without a reload. */
export function onLink(e: React.MouseEvent, path: string) {
  if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
  e.preventDefault();
  go(path);
}
