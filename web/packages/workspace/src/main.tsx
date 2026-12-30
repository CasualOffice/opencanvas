// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// OpenCanvas Workspace web app (ADR-085, docs/40; prototype docs/prototypes/workspace).

import "@fontsource/geist/400.css";
import "@fontsource/geist/500.css";
import "@fontsource/geist/600.css";
import "@fontsource/geist/700.css";
import "./proto.css";
import "./app.css";
import { PanelLeftOpen } from "lucide-react";
import { StrictMode, useCallback, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { api, ApiError, DEMO, installFake, type Card, type Me, type Space } from "./api";
import { InviteSignup, LinkVisit, Reset, Setup, SignIn } from "./auth";
import { FilePage, ShareDialog, VisitorPage } from "./file";
import { MePage } from "./account";
import { Inbox, Members, SearchDialog, SettingsPage, TrashPage } from "./pages";
import { go, usePath } from "./router";
import { AppCtx, Browse, defaultPlace, Dock, NewMenu, PhoneTop, Sidebar, TemplateDialog, type AppData } from "./shell";
import { DialogHost, MenuHost, ToastHost } from "./ui";

type Boot = { kind: "loading" } | { kind: "setup"; codeRequired: boolean; publicUrl: string | null } | { kind: "signin" } | { kind: "in"; me: Me };

function Shell({ me, path, onSignedOut }: { me: Me; path: string; onSignedOut: () => void }) {
  const [home, setHome] = useState<{ spaces: Space[]; recent: Card[]; favourites: number }>({ spaces: [], recent: [], favourites: 0 });
  const [meNow, setMe] = useState(me);
  const [search, setSearch] = useState(false);
  const [newAt, setNewAt] = useState<{ workspaceId: string; folderId?: string | null } | null>(null);
  const [tplAt, setTplAt] = useState<{ workspaceId: string; folderId?: string | null } | null>(null);
  const [sbHidden, setSbHidden] = useState(false);
  // WSUX-10 (13c, 13d): spreadsheet and whiteboard files open with the sidebar collapsed; leaving puts it back.
  const autoHid = useRef<{ id: string; prev: boolean } | null>(null);
  const gAt = useRef(0);
  const [here, setHere] = useState<{ workspaceId: string; folderId: string | null } | null>(null);
  const onFileType = useCallback((id: string, type: string, place?: { workspaceId: string; folderId: string | null }) => {
    if (place) setHere(place);
    if ((type !== "spreadsheet" && type !== "whiteboard") || autoHid.current?.id === id) return;
    setSbHidden((prev) => ((autoHid.current = { id, prev }), true));
  }, []);
  useEffect(() => {
    const a = autoHid.current;
    if (a && !path.startsWith(`/c/${a.id}`)) {
      autoHid.current = null;
      setSbHidden(a.prev);
    }
  }, [path]);
  const [sheet, setSheet] = useState(false);
  const [shareOf, setShareOf] = useState<Card | null>(null);
  const reload = useCallback(async () => {
    try {
      const [h, m] = await Promise.all([api.get<{ workspaces: Space[]; recent: Card[]; favourites: number }>("/home"), api.get<Me>("/me")]);
      setHome({ spaces: h.workspaces, recent: h.recent, favourites: h.favourites });
      setMe(m);
    } catch (e) {
      if (e instanceof ApiError && e.status === 401) onSignedOut();
    }
  }, [onSignedOut]);
  useEffect(() => {
    reload();
  }, [reload, path]);
  // Branding (Settings › Branding): the organisation's accent colour.
  useEffect(() => {
    // The default (#2a5ad7) is the theme's own accent, which has a lighter dark-mode variant;
    // forcing it in dark mode put dark text on a dark blue (axe, WS-DEMO).
    if (/^#[0-9a-f]{6}$/i.test(meNow.org.accent) && meNow.org.accent.toLowerCase() !== "#2a5ad7") document.documentElement.style.setProperty("--accent", meNow.org.accent);
    else document.documentElement.style.removeProperty("--accent");
  }, [meNow.org.accent]);
  const openNew = useCallback(
    (where?: { workspaceId: string; folderId?: string | null }) => {
      const p = where ?? defaultPlace(home.spaces, path);
      if (p) setNewAt(p);
    },
    [home.spaces, path],
  );
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const typing = /input|textarea|select/i.test((e.target as HTMLElement)?.tagName) || (e.target as HTMLElement)?.isContentEditable;
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setSearch(true);
      }
      if ((e.metaKey || e.ctrlKey) && e.key === "\\") {
        e.preventDefault();
        setSbHidden((h) => !h);
      }
      // Single keys (12) only when nothing is being typed and no dialog or menu is open.
      if (typing || e.metaKey || e.ctrlKey || e.altKey || document.querySelector("[role=dialog],[role=menu]")) return;
      const k = e.key.toLowerCase();
      if (gAt.current && Date.now() - gAt.current < 1200) {
        gAt.current = 0;
        const to = { h: "/", r: "/recent", f: "/favourites", t: "/trash" }[k];
        if (to) {
          e.preventDefault();
          go(to);
        }
        return;
      }
      if (k === "g" && !e.shiftKey) return void (gAt.current = Date.now());
      if (k === "s" && !e.shiftKey) {
        // S on a focused card or row stars it.
        const star = (e.target as HTMLElement)?.closest?.(".card, tr.rw")?.querySelector<HTMLButtonElement>("button.star");
        if (star) {
          e.preventDefault();
          star.click();
        }
        return;
      }
      if (k === "c" && !e.shiftKey && !path.startsWith("/c/")) {
        const p = defaultPlace(home.spaces, path);
        if (p) setTplAt(p);
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [home.spaces, path]);
  const data: AppData = { me: meNow, spaces: home.spaces, recent: home.recent, favourites: home.favourites, reload, openSearch: () => setSearch(true), openNew, openTemplates: setTplAt, openShare: setShareOf, here };
  const file = path.match(/^\/c\/([\w-]+)/)?.[1];
  let main: React.ReactNode;
  if (file) main = <FilePage id={file} onToggleSidebar={() => setSbHidden((h) => !h)} onType={onFileType} />;
  else if (path === "/trash") main = <TrashPage />;
  else if (path === "/inbox") main = <Inbox />;
  else if (path === "/me" || path.startsWith("/me/")) main = <MePage path={path} />;
  else if (path === "/admin/members") main = <Members />;
  else if (path === "/admin/settings") main = <SettingsPage />;
  else main = <Browse path={path} />;
  return (
    <AppCtx.Provider value={data}>
      <div className={`ws app ${sbHidden ? "sb-hidden" : ""} ${file ? "on-file" : ""}`}>
        {!file && <PhoneTop onMenu={() => setSheet(true)} />}
        <Sidebar path={path} onCollapse={() => setSbHidden(true)} />
        {sbHidden && !file ? (
          <button className="btn ic sb-open hide-s" aria-label="Show the sidebar" title="Show the sidebar (⌘\\)" onClick={() => setSbHidden(false)}>
            <PanelLeftOpen size={16} />
          </button>
        ) : null}
        <main className="mn" id="main">
          {main}
        </main>
        {!file && <Dock path={path} />}
        {newAt && (
          <div className="newm-host">
            <NewMenu place={newAt} onClose={() => setNewAt(null)} onTemplate={() => setTplAt(newAt)} />
          </div>
        )}
        {tplAt && <TemplateDialog place={tplAt} onClose={() => setTplAt(null)} />}
        {search && <SearchDialog onClose={() => setSearch(false)} />}
        {shareOf && <ShareDialog file={shareOf} onClose={() => (setShareOf(null), void reload())} />}
        {sheet && (
          <div className="mask app-mask phone-sheet" onMouseDown={(e) => e.target === e.currentTarget && setSheet(false)}>
            <div className="sheet-side" role="dialog" aria-label="Workspaces">
              <Sidebar path={path} onNavigate={() => setSheet(false)} />
            </div>
          </div>
        )}
      </div>
    </AppCtx.Provider>
  );
}

function App() {
  const path = usePath();
  const [boot, setBoot] = useState<Boot>({ kind: "loading" });
  const [visit, setVisit] = useState<{ token: string; type: string; name: string; role: string } | null>(null);
  const check = useCallback(async () => {
    const st = await api.get<{ needsSetup: boolean; codeRequired: boolean; publicUrl: string | null }>("/setup");
    if (st.needsSetup) return setBoot({ kind: "setup", codeRequired: st.codeRequired, publicUrl: st.publicUrl });
    try {
      setBoot({ kind: "in", me: await api.get<Me>("/me") });
    } catch {
      setBoot({ kind: "signin" });
    }
  }, []);
  useEffect(() => {
    check();
  }, [check]);
  const invite = path.match(/^\/invite\/([\w-]+)/)?.[1];
  const reset = path.match(/^\/reset\/([\w-]+)/)?.[1];
  const link = path.match(/^\/l\/([\w-]+)/)?.[1];
  if (link) return visit ? <VisitorPage launch={visit} /> : <LinkVisit token={link} onOpen={setVisit} />;
  if (invite) return <InviteSignup token={invite} onDone={(next) => (go(next.replace(/^\/ws/, ""), true), check())} />;
  if (reset) return <Reset token={reset} />;
  if (boot.kind === "loading") return <div className="loading" aria-busy="true" />;
  if (boot.kind === "setup") return <Setup codeRequired={boot.codeRequired} publicUrl={boot.publicUrl} onDone={() => (go("/", true), check())} />;
  if (boot.kind === "signin" || path === "/signin") {
    if (boot.kind === "in") {
      go("/", true);
      return null;
    }
    return <SignIn onDone={() => (go(path === "/signin" ? "/" : path, true), check())} />;
  }
  return <Shell me={boot.me} path={path} onSignedOut={() => setBoot({ kind: "signin" })} />;
}

/** WS-DEMO: says what this is, on every page of the demo. */
function DemoBanner() {
  return (
    <div className="banner demo-banner" role="region" aria-label="Demo">
      <span className="hide-s">
        <b>Demo: runs in your browser, nothing is saved.</b> Run your own with <code>docker run -p 8080:8080 -v opencanvas:/data ghcr.io/casualoffice/opencanvas-workspace</code>
      </span>
      <span className="show-s">
        <b>Demo:</b> nothing is saved.
      </span>
      {import.meta.env.VITE_WS_DEMO === "1" && <a href="../workspace.html">About the Workspace</a>}
    </div>
  );
}

const render = () =>
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <ToastHost>
        <DialogHost>
        <MenuHost>
        {DEMO ? (
          <div className="demo-wrap">
            <DemoBanner />
            <App />
          </div>
        ) : (
          <App />
        )}
        </MenuHost>
        </DialogHost>
      </ToastHost>
    </StrictMode>,
  );

// WS-DEMO: the in-browser API is its own chunk, loaded only in the demo.
if (DEMO) void import("./demo").then((m) => (installFake(m.demoApi()), render()));
else render();
