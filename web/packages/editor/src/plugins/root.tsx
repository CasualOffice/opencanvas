// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// The plugin marketplace and manager (PLUG-05, ADR-083), to the approved prototype
// docs/prototypes/v05-approved/plugin-marketplace.html: browse with categories, search and
// filters (1a, 1b), details with Overview, Permissions, Security and Versions (2a, 2b), install
// consent (3a) and where to find it (3b toast), the installed list with on/off, roll back, pin
// and uninstall (3c), updates that add a permission (3d), policy (4a), requests (4b), blocked
// states with one banner that says why and who can change it (5a-5d), the phone layout (6) and
// the keyboard model (7). A lazy chunk: nothing here is in the editor's initial JS (PLUG-A5).
// The server decides every rule; this explains it and never offers "install anyway".
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  AlertTriangle, BadgeCheck, Blocks, ChevronLeft, Columns3, Download, Edit3, FileText, Globe, Inbox, KeyRound, Lock, MoreHorizontal,
  Package, Plug, Puzzle, RefreshCw, Rows3, Search, Server, Settings2, ShieldCheck, Terminal, Upload, Users, X, Zap,
} from "lucide-react";
import { api, type PluginError } from "./api";
import {
  actionLabel, ago, blockedTitle, CATEGORIES, categoryCounts, day, filterItems, flat, hostOf, initials, kindsLabel, NO_FILTERS, permDiff,
  permWords, size, tone, whereToFind, whoWords, type Details, type Filters, type Installed, type Item, type Kind, type Overview,
  type Policy, type Request,
} from "./model";
import "./plugins.css";

export interface PluginsRootProps {
  ticket: string;
  /** The organisation (host) name, as people know it. */
  hostName: string;
  compact: boolean;
  onClose(): void;
  /** Opens on a view: browse (default), installed, requests or policy. */
  initial?: "browse" | "installed" | "requests" | "policy";
}

type View =
  | { k: "browse" }
  | { k: "details"; registry: string; id: string; tab: "overview" | "permissions" | "security" | "versions" }
  | { k: "installed" }
  | { k: "requests" }
  | { k: "policy" };

type Dialog =
  | { k: "install"; item: Item; perms: string[]; requestId?: string; err?: string }
  | { k: "update"; inst: Installed; err?: string }
  | { k: "request"; item: Item; reason: string; err?: string }
  | { k: "decline"; req: Request; reason: string };

const KIND_ICON: Record<Kind, typeof Puzzle> = { block: Blocks, view: Columns3, command: Terminal, importer: Download, exporter: Upload, action: Zap, provider: Plug };
const PERM_ICON = { file: FileText, edit: Edit3, rows: Rows3, users: Users, globe: Globe, server: Server, key: KeyRound, upload: Upload };

function Tile({ id, kinds, big }: { id: string; kinds: Kind[] | null | undefined; big?: boolean }) {
  const I = KIND_ICON[(kinds ?? [])[0] as Kind] ?? Puzzle;
  return (
    <span className={`pt t-${tone(id)}`} aria-hidden="true" style={big ? undefined : undefined}>
      <I />
    </span>
  );
}

function Switch({ on, label, onChange, disabled }: { on: boolean; label: string; onChange(v: boolean): void; disabled?: boolean }) {
  return <button type="button" className="sw" role="switch" aria-checked={on} aria-label={label} disabled={disabled} onClick={() => onChange(!on)} />;
}

function Verified({ on }: { on: boolean }) {
  return on ? (
    <span className="vf" style={{ display: "inline-flex", alignItems: "center", gap: ".2rem" }}>
      <BadgeCheck /> Verified
    </span>
  ) : (
    <span>Community</span>
  );
}

function PermList({ keys, org, allowed, added }: { keys: string[]; org: string; allowed: string[]; added?: string[] }) {
  if (!keys.length) return <p className="hint">It asks for no permissions: it works only with what people give it in the canvas.</p>;
  return (
    <div role="list">
      {keys.map((k) => {
        const w = permWords(k, org, allowed);
        const I = PERM_ICON[w.icon];
        const isNew = added?.includes(k);
        return (
          <div key={k} className={`perm${isNew ? " add" : ""}`} role="listitem">
            <span className="pi">
              <I />
            </span>
            <div>
              <b>{isNew ? `New: ${w.title.charAt(0).toLowerCase()}${w.title.slice(1)}` : w.title}</b>
              <span>{added && !isNew ? "Unchanged" : w.detail}</span>
            </div>
          </div>
        );
      })}
    </div>
  );
}

function Banner({ tone: t, icon, title, children }: { tone: "red" | "amber" | "blue" | "green" | "gray"; icon: ReactNode; title: string; children?: ReactNode }) {
  return (
    <div className={`banner ${t}`} role={t === "red" ? "alert" : undefined}>
      {icon}
      <div>
        <b>{title}</b>
        {children ? <span className="t">{children}</span> : null}
      </div>
    </div>
  );
}

function BlockedBanner({ item }: { item: Item }) {
  const s = item.standing;
  if (s.state === "blocked") {
    return (
      <Banner tone="red" icon={<Lock />} title={blockedTitle(s.code)}>
        {s.reason} {whoWords(s.who)}
      </Banner>
    );
  }
  if (s.state === "approval") {
    const net = s.needs.filter((n) => n.startsWith("network:")).map((n) => hostOf(n.slice(8)));
    return (
      <Banner tone="amber" icon={<AlertTriangle />} title={net.length ? "Connects to an address your organisation doesn't allow" : "Needs an admin's approval"}>
        {net.length ? `It connects to ${net.join(", ")}. An admin can allow that for this plugin when approving a request.` : "It asks for a permission your policy wants an admin to approve."}
      </Banner>
    );
  }
  return null;
}

export default function PluginsRoot(p: PluginsRootProps) {
  const org = p.hostName || "your organisation";
  const [view, setView] = useState<View>({ k: p.initial ?? "browse" } as View);
  const [items, setItems] = useState<Item[] | null>(null);
  const [admin, setAdmin] = useState(false);
  const [ov, setOv] = useState<Overview | null>(null);
  const [reqs, setReqs] = useState<Request[]>([]);
  const [details, setDetails] = useState<Details | null>(null);
  const [f, setF] = useState<Filters>(NO_FILTERS);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [toast, setToast] = useState<{ text: string; undo?: () => void } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const search = useRef<HTMLInputElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  const lastCard = useRef<string | null>(null);

  const say = useCallback((text: string, undo?: () => void) => {
    setToast({ text, undo });
    window.setTimeout(() => setToast((t) => (t && t.text === text ? null : t)), 6000);
  }, []);

  const load = useCallback(async () => {
    try {
      const [c, o] = await Promise.all([api.catalog(p.ticket), api.overview(p.ticket)]);
      setItems(c.items);
      setAdmin(c.admin);
      setOv(o);
      setErr(null);
      api.requests(p.ticket).then((r) => setReqs(r.items)).catch(() => undefined);
    } catch (e) {
      setErr((e as PluginError).message);
      setItems([]);
    }
  }, [p.ticket]);
  useEffect(() => {
    load();
  }, [load]);

  useEffect(() => {
    if (view.k !== "details") return;
    setDetails(null);
    api.details(p.ticket, view.registry, view.id).then(setDetails).catch((e) => setErr((e as PluginError).message));
  }, [view, p.ticket]);

  const closeDialog = useCallback(() => {
    setDialog(null);
    window.setTimeout(() => opener.current?.focus(), 0);
  }, []);

  // Keyboard (frame 7): "/" search, Esc closes a dialog, then details, then the marketplace.
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName);
      if (e.key === "/" && !typing && !dialog && view.k === "browse") {
        e.preventDefault();
        search.current?.focus();
      } else if (e.key === "Escape" || (e.altKey && e.key === "ArrowLeft")) {
        if (dialog) {
          if (e.key === "Escape") closeDialog();
        } else if (view.k === "details") {
          backToBrowse();
        } else if (e.key === "Escape") {
          p.onClose();
        }
      }
    };
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  });

  const backToBrowse = () => {
    setView({ k: "browse" });
    window.setTimeout(() => {
      const el = lastCard.current ? document.querySelector<HTMLElement>(`[data-card="${CSS.escape(lastCard.current)}"] .pc-n`) : null;
      el?.focus();
    }, 0);
  };

  const shown = useMemo(() => filterItems(items ?? [], f), [items, f]);
  const counts = useMemo(() => categoryCounts(items ?? [], f), [items, f]);
  const installedN = ov?.installed.length ?? 0;
  const updatesN = ov?.installed.filter((i) => i.update).length ?? 0;
  const openReqs = reqs.filter((r) => r.state === "open").length;

  // ---------- actions ----------

  const act = (it: Item, from: HTMLElement) => {
    opener.current = from;
    lastCard.current = it.id;
    switch (it.action) {
      case "install":
        setDialog({ k: "install", item: it, perms: flat(it.permissions) });
        break;
      case "request":
        setDialog({ k: "request", item: it, reason: "" });
        break;
      case "installed":
        setView({ k: "installed" });
        break;
      case "ask-admin":
        say(`${org}'s admins choose plugins. Ask them directly.`);
        break;
      case "requested":
        say(`You asked for ${it.title}. You'll get a notification when an admin answers.`);
        break;
      case "blocked":
        setView({ k: "details", registry: it.registry, id: it.id, tab: "overview" });
        break;
    }
  };

  const doInstall = async (d: Extract<Dialog, { k: "install" }>) => {
    setBusy(true);
    try {
      await api.install(p.ticket, { registry: d.item.registry, id: d.item.id, version: d.item.version, accept: d.perms, requestId: d.requestId });
      closeDialog();
      say(`${d.item.title} is on for ${org}. Find it in ${whereToFind(d.item.kinds)}.`, async () => {
        await api.remove(p.ticket, d.item.id).catch(() => undefined);
        load();
      });
      await load();
    } catch (e) {
      const pe = e as PluginError;
      // The server's list is the one to accept (it is never shorter than what was shown).
      setDialog({ ...d, perms: pe.permissions ?? d.perms, err: pe.message });
    } finally {
      setBusy(false);
    }
  };

  const doRequest = async (d: Extract<Dialog, { k: "request" }>) => {
    setBusy(true);
    try {
      await api.request(p.ticket, d.item.registry, d.item.id, d.reason);
      closeDialog();
      say(`Request sent to ${org}'s admins.`);
      await load();
    } catch (e) {
      setDialog({ ...d, err: (e as PluginError).message });
    } finally {
      setBusy(false);
    }
  };

  const doUpdate = async (d: Extract<Dialog, { k: "update" }>) => {
    if (!d.inst.update) return;
    setBusy(true);
    try {
      await api.update(p.ticket, d.inst.id, d.inst.update.version, flat(d.inst.update.permissions));
      closeDialog();
      say(`${d.inst.title ?? d.inst.id} updated to ${d.inst.update.version}.`);
      await load();
    } catch (e) {
      setDialog({ ...d, err: (e as PluginError).message });
    } finally {
      setBusy(false);
    }
  };

  const mutate = async (fn: () => Promise<unknown>, done: string) => {
    try {
      await fn();
      say(done);
    } catch (e) {
      say((e as PluginError).message);
    }
    await load();
  };

  const savePolicy = async (next: Policy) => {
    if (!ov) return;
    setOv({ ...ov, policy: next });
    try {
      await api.putPolicy(p.ticket, next);
      setSaved(true);
      window.setTimeout(() => setSaved(false), 2000);
    } catch (e) {
      say((e as PluginError).message);
      load();
    }
  };

  // ---------- pieces ----------

  const Card = (it: Item) => {
    const blocked = it.standing.state === "blocked";
    const label = it.action === "install" ? `Install ${it.title} for ${org}` : it.action === "request" ? `Request ${it.title}` : `${actionLabel(it.action)}: ${it.title}`;
    return (
      <div key={`${it.registry}/${it.id}`} className={`pc${blocked ? " dim" : ""}`} role="group" aria-label={it.title} data-card={it.id}>
        <div className="pc-h">
          <Tile id={it.id} kinds={it.kinds} />
          <div style={{ minWidth: 0 }}>
            <button
              type="button"
              className="pc-n"
              onClick={(e) => {
                opener.current = e.currentTarget;
                lastCard.current = it.id;
                setView({ k: "details", registry: it.registry, id: it.id, tab: "overview" });
              }}
            >
              {it.title}
            </button>
            <div className="pc-p">
              {it.publisher.name} · <Verified on={it.verified} />
              {it.registry !== "marketplace" ? ` · ${it.registryTitle}` : ""}
            </div>
          </div>
        </div>
        <p className="pc-d">{it.summary}</p>
        <div className="pc-f">
          <span className="pill p-gray">{kindsLabel(it.kinds)}</span>
          {it.permissions.server ? <span className="pill p-amber">Runs on the server</span> : null}
          {it.signed === false ? <span className="pill p-red">Not signed</span> : null}
          {it.standing.state === "blocked" && it.signed !== false ? <span className="pill p-red">{blockedTitle(it.standing.code)}</span> : null}
          <span className="pc-m">{it.updated ? `Updated ${day(it.updated)}` : ""}</span>
          <button
            type="button"
            className={`btn act ${it.action === "install" ? "pri" : it.action === "request" ? "sec" : it.action === "installed" ? "inst" : it.action === "requested" ? "req" : it.action === "blocked" ? "blk" : "sec"}`}
            aria-label={label}
            onClick={(e) => act(it, e.currentTarget)}
          >
            {actionLabel(it.action)}
          </button>
        </div>
      </div>
    );
  };

  const nav = (
    <nav className="mk-nav" aria-label="Plugins">
      <div className="cap">Browse</div>
      {CATEGORIES.map((c, i) => (
        <button
          key={c.id}
          type="button"
          className="nv"
          aria-current={view.k === "browse" && f.category === c.id}
          onClick={() => {
            setView({ k: "browse" });
            setF({ ...f, category: c.id });
          }}
          onKeyDown={(e) => {
            if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
            e.preventDefault();
            const n = CATEGORIES[(i + (e.key === "ArrowDown" ? 1 : CATEGORIES.length - 1)) % CATEGORIES.length];
            setView({ k: "browse" });
            setF({ ...f, category: n.id });
            (e.currentTarget.parentElement?.querySelectorAll<HTMLElement>(".nv")[CATEGORIES.indexOf(n)])?.focus();
          }}
        >
          {c.label}
          <span className="n">{counts[c.id] ?? 0}</span>
        </button>
      ))}
      <div className="cap">Manage</div>
      <button type="button" className="nv" aria-current={view.k === "installed"} onClick={() => setView({ k: "installed" })}>
        Installed
        {updatesN && admin ? <span className="bd" aria-label={`${updatesN} updates`}>{updatesN}</span> : <span className="n">{installedN}</span>}
      </button>
      <button type="button" className="nv" aria-current={view.k === "requests"} onClick={() => setView({ k: "requests" })}>
        {admin ? "Requests" : "My requests"}
        {admin && openReqs ? <span className="bd">{openReqs}</span> : null}
      </button>
      {admin ? (
        <button type="button" className="nv" aria-current={view.k === "policy"} onClick={() => setView({ k: "policy" })}>
          Policy
        </button>
      ) : null}
    </nav>
  );

  const chips = (
    <div className="ph-cats" role="toolbar" aria-label="Categories">
      {CATEGORIES.map((c) => (
        <button key={c.id} type="button" aria-pressed={view.k === "browse" && f.category === c.id} onClick={() => (setView({ k: "browse" }), setF({ ...f, category: c.id }))}>
          {c.label}
        </button>
      ))}
      <button type="button" aria-pressed={view.k === "installed"} onClick={() => setView({ k: "installed" })}>
        Installed
      </button>
      <button type="button" aria-pressed={view.k === "requests"} onClick={() => setView({ k: "requests" })}>
        {admin ? "Requests" : "My requests"}
      </button>
      {admin ? (
        <button type="button" aria-pressed={view.k === "policy"} onClick={() => setView({ k: "policy" })}>
          Policy
        </button>
      ) : null}
    </div>
  );

  const browse = (
    <>
      <div className="mk-hd">
        <h2>{CATEGORIES.find((c) => c.id === f.category)?.label ?? "Plugins"}</h2>
        <label className="inp" style={{ flex: 1, minWidth: "12rem", maxWidth: "26rem" }}>
          <Search aria-hidden="true" />
          <input ref={search} type="search" placeholder="Search plugins" aria-label="Search plugins" value={f.q} onChange={(e) => setF({ ...f, q: e.target.value })} />
          <kbd className="kbd" aria-hidden="true">
            /
          </kbd>
        </label>
        <label className="chk">
          <input type="checkbox" checked={f.verifiedOnly} onChange={(e) => setF({ ...f, verifiedOnly: e.target.checked })} /> Verified publishers
        </label>
        <label className="chk">
          <input type="checkbox" checked={f.browserOnly} onChange={(e) => setF({ ...f, browserOnly: e.target.checked })} /> Browser only
        </label>
      </div>
      <p className="live" role="status" aria-live="polite">
        {items ? `${shown.length} plugin${shown.length === 1 ? "" : "s"}` : ""}
      </p>
      {err ? <p className="err">{err}</p> : null}
      {items === null ? (
        <p className="loading">Loading plugins…</p>
      ) : (
        <div className="grid">
          {shown.length ? shown.map(Card) : <p className="empty">{items.length ? "No plugins match these filters." : "No registry has answered yet. Plugins appear after the next index check."}</p>}
        </div>
      )}
    </>
  );

  const detailsView = (v: Extract<View, { k: "details" }>) => {
    const d = details;
    if (!d) return <p className="loading">{err ?? "Loading…"}</p>;
    const perms = flat(d.permissions);
    const allowed = ov?.policy.network ?? [];
    const contributions = Object.entries(d.contributes ?? {}).filter(([, v]) => Array.isArray(v) && v.length);
    const tabs: [typeof v.tab, string][] = [["overview", "Overview"], ["permissions", "Permissions"], ["security", "Security"], ["versions", "Versions"]];
    const net = d.permissions.network ?? [];
    return (
      <div className="dt">
        <button type="button" className="btn back" onClick={backToBrowse}>
          <ChevronLeft /> Plugins
        </button>
        <div className="dt-hd">
          <Tile id={d.id} kinds={d.kinds} big />
          <div className="dt-t">
            <h2>{d.title}</h2>
            <div className="pc-p">
              {d.publisher.name} · <Verified on={d.verified} /> · Version {d.version}
              {d.updated ? `, updated ${day(d.updated)}` : ""}
            </div>
            <p>{d.summary}</p>
            <div className="chips">
              <span className={`pill ${d.permissions.server ? "p-amber" : "p-gray"}`}>{d.permissions.server ? "Runs on the server" : "Runs in your browser only"}</span>
              <span className="pill p-gray">{net.length ? `Connects to ${net.map(hostOf).join(", ")}` : "No network"}</span>
              <span className={`pill ${d.signed === false ? "p-red" : "p-green"}`}>{d.signed === false ? "Not signed" : d.reviewed === false ? "Signed" : "Signed and reviewed"}</span>
            </div>
          </div>
          <div className="dt-a">
            {d.source ? (
              <a className="btn sec" href={d.source} target="_blank" rel="noreferrer noopener">
                Source
              </a>
            ) : null}
            <button
              type="button"
              className={`btn ${d.action === "install" ? "pri" : d.action === "blocked" ? "blk" : "sec"}`}
              onClick={(e) => (d.action === "blocked" ? say(d.standing.reason ?? "Not available here.") : act(d, e.currentTarget))}
            >
              {d.action === "install" ? `Install for ${org}` : actionLabel(d.action)}
            </button>
          </div>
        </div>
        <div style={{ padding: "0 2rem" }}>
          <BlockedBanner item={d} />
        </div>
        <div className="tabs" role="tablist" aria-label={`${d.title} details`}>
          {tabs.map(([t, l]) => (
            <button key={t} type="button" role="tab" className="tab" aria-selected={v.tab === t} onClick={() => setView({ ...v, tab: t })}>
              {l}
            </button>
          ))}
        </div>
        <div className="dt-b" role="tabpanel">
          <div>
            {v.tab === "overview" ? (
              <>
                <h3>What it adds</h3>
                <div role="list">
                  {contributions.map(([k, list]) => {
                    const kind = (k.endsWith("s") ? k.slice(0, -1) : k) as Kind;
                    const I = KIND_ICON[kind] ?? Puzzle;
                    return (
                      <div key={k} className="perm" role="listitem">
                        <span className="pi">
                          <I />
                        </span>
                        <div>
                          <b>{(list as { title?: string }[]).map((c) => (typeof c === "string" ? kindsLabel([kind]) : c.title)).join(", ")}</b>
                          <span>
                            {kindsLabel([kind])}, in {whereToFind([kind])}.
                          </span>
                        </div>
                      </div>
                    );
                  })}
                </div>
                {d.description ? <p className="hint">{d.description}</p> : null}
                <h3 style={{ marginTop: "1.25rem" }}>It will be able to</h3>
                <p className="hint">Plugins only ever see what the person using them can see in {org}.</p>
                <PermList keys={perms} org={org} allowed={allowed} />
              </>
            ) : v.tab === "permissions" ? (
              <>
                <h3>It will be able to</h3>
                <PermList keys={perms} org={org} allowed={allowed} />
              </>
            ) : v.tab === "security" ? (
              <>
                <h3>Signatures</h3>
                <div className="sig">
                  <ShieldCheck className="ok" />
                  <div>
                    <b>{d.signed === false ? "Not signed by the publisher" : `Signed by ${d.publisherInfo?.name ?? d.publisher.name}`}</b>
                    <div className="mono">{d.publisherInfo?.keys.length ? `Ed25519 key ${d.publisherInfo.keys.join(", ")}` : "No registered key"}</div>
                  </div>
                </div>
                <div className="sig">
                  <ShieldCheck className="ok" />
                  <div>
                    <b>{d.reviewed === false ? `Listed by ${d.registryTitle}` : `Countersigned by ${d.registryTitle}`}</b>
                    <div className="mono">
                      index v{d.index.version.toLocaleString()} · signed {day(d.index.issued)} · expires {day(d.index.expires)} · {d.index.signatures}
                    </div>
                  </div>
                </div>
                <div className="sig">
                  {d.standing.code === "PLUGIN_REVOKED" ? <AlertTriangle /> : <ShieldCheck className="ok" />}
                  <div>
                    <b>{d.standing.code === "PLUGIN_REVOKED" ? "Revoked" : "Not revoked"}</b>
                    <span className="hint">Your server checks the signed index every hour. A revoked plugin is switched off within an hour.</span>
                  </div>
                </div>
                {d.permissions.server ? (
                  <>
                    <h3 style={{ marginTop: "1.25rem" }}>Server sandbox</h3>
                    <p className="hint">The server part is a WebAssembly component. It has no files and no network except the addresses below, through the server.</p>
                    <div className="lim">
                      <div>
                        <b>10 s</b>
                        <span>time per call</span>
                      </div>
                      <div>
                        <b>256 MB</b>
                        <span>memory</span>
                      </div>
                      <div>
                        <b>{net.length}</b>
                        <span>network address{net.length === 1 ? "" : "es"}</span>
                      </div>
                    </div>
                  </>
                ) : null}
                <h3 style={{ marginTop: "1.25rem" }}>Inside the package</h3>
                {d.files ? (
                  <dl className="kv">
                    <dt>Manifest</dt>
                    <dd>plugin.json · engines opencanvas {d.engines}</dd>
                    {d.files.map((x) => (
                      <FileRow key={x.path} path={x.path} size={x.size} />
                    ))}
                  </dl>
                ) : (
                  <p className="hint">The files are listed once the package is on this server.</p>
                )}
              </>
            ) : (
              <>
                <h3>Versions</h3>
                <div role="list">
                  {d.versions.map((x) => (
                    <div key={x.version} className="trow" role="listitem">
                      <span className="ver">{x.version}</span>
                      <span className="tx">
                        <span>
                          {x.updated ? day(x.updated) : ""} {x.engines ? `· needs OpenCanvas ${x.engines}` : ""}
                        </span>
                      </span>
                      {x.revoked ? <span className="pill p-red">Revoked</span> : null}
                    </div>
                  ))}
                </div>
              </>
            )}
          </div>
          <aside>
            <div className="card">
              <h4>Publisher</h4>
              <div className="pubrow">
                <span className={`pt t-${tone(d.publisher.id)}`} aria-hidden="true">
                  {initials(d.publisher.name)}
                </span>
                <div>
                  <b>{d.publisher.name}</b>
                  <div className="pc-p">
                    <Verified on={d.verified} />
                    {d.publisher.url ? ` · ${d.publisher.url.replace(/^https:\/\//, "")}` : ""}
                  </div>
                </div>
              </div>
            </div>
            <div className="card">
              <h4>Package</h4>
              <dl className="kv">
                <dt>ID</dt>
                <dd className="mono">{d.id}</dd>
                <dt>Version</dt>
                <dd>{d.version}</dd>
                <dt>Works with</dt>
                <dd>OpenCanvas {d.engines}</dd>
                {d.size ? (
                  <>
                    <dt>Size</dt>
                    <dd>{size(d.size)}</dd>
                  </>
                ) : null}
                <dt>Licence</dt>
                <dd>{d.license ?? "Not stated"}</dd>
                <dt>Registry</dt>
                <dd>{d.registryTitle}</dd>
              </dl>
            </div>
          </aside>
        </div>
      </div>
    );
  };

  const installedView = () => {
    if (!ov) return <p className="loading">{err ?? "Loading…"}</p>;
    const ix = ov.indexes[0];
    const waiting = ov.installed.filter((i) => i.update);
    return (
      <>
        <div className="mk-hd">
          <h2>Installed {ov.installed.length}</h2>
          <span className="hint">
            {ix?.version ? `Index v${ix.version.toLocaleString()} · ` : ""}checked {ago(ov.checkedAt)}
            {ov.indexes.some((i) => i.error) ? ` · ${ov.indexes.find((i) => i.error)?.error}` : ""}
          </span>
          <span className="sp" />
          {admin ? (
            <>
              <button type="button" className="btn sec" disabled={busy} onClick={() => mutate(() => api.refresh(p.ticket), "Checked the registries.")}>
                <RefreshCw /> Check now
              </button>
              {ov.operator.uploads ? (
                <label className="btn sec">
                  <Upload /> Upload package
                  <input
                    type="file"
                    accept=".ocplugin"
                    hidden
                    onChange={async (e) => {
                      const file = e.target.files?.[0];
                      e.target.value = "";
                      if (!file) return;
                      try {
                        const u = await api.upload(p.ticket, file);
                        say(`${u.id} ${u.version} is checked and ready to install.`);
                      } catch (x) {
                        say((x as PluginError).message);
                      }
                    }}
                  />
                </label>
              ) : null}
            </>
          ) : null}
        </div>
        {admin && waiting.length ? (
          <Banner tone="blue" icon={<RefreshCw />} title={`${waiting.length} update${waiting.length === 1 ? "" : "s"} waiting for you`}>
            {waiting.map((w) => `${w.title ?? w.id} ${w.update!.version}${w.update!.added.length ? " asks for a new permission" : " is a new major version"}`).join(". ")}.{" "}
            <button type="button" className="btn sec" onClick={(e) => ((opener.current = e.currentTarget), setDialog({ k: "update", inst: waiting[0] }))}>
              Review {waiting[0].title ?? waiting[0].id} {waiting[0].update!.version}
            </button>
          </Banner>
        ) : null}
        {ov.installed.length ? (
          <table className="tbl" style={{ marginTop: ".75rem" }}>
            <thead>
              <tr>
                <th>Plugin</th>
                <th>Adds</th>
                <th>Version</th>
                <th>Status</th>
                <th>On</th>
              </tr>
            </thead>
            <tbody>
              {ov.installed.map((i) => (
                <InstalledRow
                  key={i.id}
                  i={i}
                  admin={admin}
                  onToggle={(on) => mutate(() => api.patch(p.ticket, i.id, { enabled: on }), `${i.title ?? i.id} is ${on ? "on" : "off"} for ${org}.`)}
                  onPin={() => mutate(() => api.patch(p.ticket, i.id, { pinned: !i.pinned }), i.pinned ? `${i.title ?? i.id} updates on its own again.` : `${i.title ?? i.id} stays on ${i.version}.`)}
                  onRollback={() => mutate(() => api.rollback(p.ticket, i.id), `${i.title ?? i.id} is back on ${i.previous}, pinned.`)}
                  onRemove={() => mutate(() => api.remove(p.ticket, i.id), `${i.title ?? i.id} is uninstalled.`)}
                  onUpdate={(el) => ((opener.current = el), setDialog({ k: "update", inst: i }))}
                  onDetails={() => setView({ k: "details", registry: i.registry, id: i.id, tab: "overview" })}
                />
              ))}
            </tbody>
          </table>
        ) : (
          <p className="empty">No plugins are installed for {org} yet.</p>
        )}
      </>
    );
  };

  const requestsView = () => (
    <>
      <div className="mk-hd">
        <h2>
          {admin ? "Requests" : "My requests"} {openReqs ? `${openReqs} open` : ""}
        </h2>
      </div>
      {reqs.length ? (
        reqs.map((r) => (
          <div key={r.id} className="rq">
            <span className="pt t-gray" aria-hidden="true" style={{ borderRadius: "50%" }}>
              {initials(r.user.name || r.user.id)}
            </span>
            <div style={{ minWidth: 0 }}>
              <b>{r.plugin?.title ?? r.pluginId}</b>{" "}
              <span className="pc-p" style={{ display: "inline" }}>
                {r.plugin ? `${r.plugin.publisher.name}${r.plugin.verified ? " · verified" : ""}${r.plugin.server ? " · runs on the server" : ""}` : ""}
              </span>
              <div className="hint">
                {r.user.name || r.user.id} asked {ago(r.createdAt)}
                {r.state !== "open" ? ` · ${r.state}${r.answer ? `: ${r.answer}` : ""}` : ""}
              </div>
              {r.reason ? <p className="why">{r.reason}</p> : null}
              {r.state === "open" && r.installed ? (
                <div className="note2">
                  <AlertTriangle /> Already installed ({r.installed}). Close the request to let {r.user.name || "them"} know.
                </div>
              ) : r.state === "open" && r.standing?.needs.some((n) => n.startsWith("network:")) ? (
                <div className="note2">
                  <AlertTriangle /> Needs {r.standing.needs.filter((n) => n.startsWith("network:")).map((n) => hostOf(n.slice(8))).join(", ")}, which is not on your allowed list. Approving adds it for
                  this plugin only.
                </div>
              ) : null}
            </div>
            {admin && r.state === "open" ? (
              <div className="acts">
                {r.installed ? (
                  <button type="button" className="btn pri" onClick={() => mutate(() => api.close(p.ticket, r.id), `Closed. ${r.user.name || "They"} will be told.`)}>
                    Close and notify
                  </button>
                ) : (
                  <>
                    <button type="button" className="btn sec" onClick={(e) => ((opener.current = e.currentTarget), setDialog({ k: "decline", req: r, reason: "" }))}>
                      Decline
                    </button>
                    <button
                      type="button"
                      className="btn pri"
                      onClick={async (e) => {
                        opener.current = e.currentTarget;
                        const it = items?.find((x) => x.id === r.pluginId && x.registry === r.registry);
                        if (it) setDialog({ k: "install", item: it, perms: flat(it.permissions), requestId: r.id });
                        else say("That plugin is no longer in the registry.");
                      }}
                    >
                      Approve and install
                    </button>
                  </>
                )}
              </div>
            ) : null}
          </div>
        ))
      ) : (
        <p className="empty">
          <Inbox aria-hidden="true" /> {admin ? "No requests." : "You haven't asked for any plugins."}
        </p>
      )}
      <p className="hint">Requests are kept 90 days.</p>
    </>
  );

  const policyView = () => {
    if (!ov) return <p className="loading">Loading…</p>;
    const pol = ov.policy;
    const set = (patch: Partial<Policy>) => savePolicy({ ...pol, ...patch });
    const modes: [Policy["install"], string, string][] = [
      ["admins", "Only admins", "People don't see Install or Request; they can ask you directly."],
      ["request", "People request, admins approve", "Recommended. Requests arrive under Requests with a reason."],
      ["anyone-allowed-list", "Anyone, from the allowed list", "People install plugins you have allowed; others need a request."],
    ];
    const sources = [...ov.operator.registries.map((r) => ({ name: r.name, title: r.title, hint: r.signatures === "publisher and marketplace" ? "Signed and reviewed by the marketplace" : r.allowUnsigned ? "Private registry; unsigned packages allowed by your operator" : "Private registry, signed by its own key" })), ...(ov.operator.uploads ? [{ name: "uploads", title: "Uploaded packages", hint: "Signed .ocplugin files uploaded by an admin" }] : [])];
    return (
      <div className="pol">
        <div className="mk-hd">
          <h2>Policy for {org}</h2>
          {saved ? (
            <span className="saved" role="status">
              Saved
            </span>
          ) : null}
        </div>
        <section>
          <h3>Who can install</h3>
          <p className="hint">Plugins are on for the whole organisation once installed.</p>
          <div className="opts" role="radiogroup" aria-label="Who can install">
            {modes.map(([m, t, h]) => (
              <div key={m} className={`opt${pol.install === m ? " on" : ""}`} role="radio" aria-checked={pol.install === m} tabIndex={pol.install === m ? 0 : -1} onClick={() => set({ install: m })} onKeyDown={(e) => (e.key === " " || e.key === "Enter") && set({ install: m })}>
                <span className="rdo" />
                <div>
                  <b>{t}</b>
                  <span>{h}</span>
                </div>
              </div>
            ))}
          </div>
          {pol.install === "anyone-allowed-list" ? (
            <ListEditor label="Allowed plugins" placeholder="publisher.name" values={pol.allowed} onChange={(allowed) => set({ allowed })} />
          ) : null}
        </section>
        <section>
          <h3>Sources</h3>
          <p className="hint">Registries your operator connected to this server.</p>
          {sources.map((s) => (
            <div key={s.name} className="trow">
              <div className="tx">
                <b>{s.title}</b>
                <span>{s.hint}</span>
              </div>
              <Switch on={!pol.sourcesOff.includes(s.name)} label={s.title} onChange={(on) => set({ sourcesOff: on ? pol.sourcesOff.filter((x) => x !== s.name) : [...pol.sourcesOff, s.name] })} />
            </div>
          ))}
        </section>
        <section>
          <h3>
            Signatures{" "}
            <span className="lockt">
              <Lock /> Set by your operator
            </span>
          </h3>
          <div className="trow">
            <div className="tx">
              <b>Only signed plugins</b>
              <span>Unsigned packages are refused. Only the operator can allow them, and only from a private registry.</span>
            </div>
            <Switch on label="Only signed plugins" disabled onChange={() => undefined} />
          </div>
        </section>
        <section>
          <h3>
            Running on the server
            {!ov.operator.serverCode ? (
              <span className="lockt">
                <Lock /> Off on this server
              </span>
            ) : null}
          </h3>
          <div className="trow">
            <div className="tx">
              <b>Allow plugins that run on the server</b>
              <span>
                Importers, exporters, automation actions and integrations.{" "}
                {ov.operator.serverCode ? "Your operator allows this on this server." : "Your operator has not turned on [plugins] server_code."}
              </span>
            </div>
            <Switch on={pol.server && ov.operator.serverCode} label="Allow plugins that run on the server" disabled={!ov.operator.serverCode} onChange={(server) => set({ server })} />
          </div>
        </section>
        <section>
          <h3>Network</h3>
          <p className="hint">Plugins can connect only to these addresses, and only if they declare them.</p>
          <ListEditor label="Allowed addresses" placeholder="https://api.example.com" values={pol.network} mono onChange={(network) => set({ network })} validate={(v) => /^https:\/\/[^/\s?#@*]+$/.test(v)} />
        </section>
        <section>
          <h3>Permission ceilings</h3>
          <p className="hint">Plugins that ask for these cannot be installed, whatever their source.</p>
          {(
            [
              ["members", "See the people on a canvas", "Names and avatars of members", ov.operator.members],
              ["connections", "Keep sign-ins to other services", "OAuth connections per person", ov.operator.connections],
            ] as const
          ).map(([k, t, h, opOk]) => (
            <div key={k} className="trow">
              <div className="tx">
                <b>{t}</b>
                <span>{opOk ? h : `${h}. Your operator does not allow this.`}</span>
              </div>
              <select className="sel" aria-label={t} disabled={!opOk} value={opOk ? pol.ceilings[k] : "never"} onChange={(e) => set({ ceilings: { ...pol.ceilings, [k]: e.target.value as "never" | "ask" | "allow" } })}>
                <option value="never">Never</option>
                <option value="ask">Ask me</option>
                <option value="allow">Allow</option>
              </select>
            </div>
          ))}
          <div className="trow">
            <div className="tx">
              <b>Read other canvases</b>
              <span>Not available to plugins in v0.5</span>
            </div>
            <span className="lockt">Not offered</span>
          </div>
        </section>
        <section>
          <h3>Updates</h3>
          <div className="trow">
            <div className="tx">
              <b>Install patch and minor updates on their own</b>
              <span>Only when permissions do not change. Anything new waits for an admin.</span>
            </div>
            <Switch on={pol.autoUpdate} label="Install patch and minor updates on their own" onChange={(autoUpdate) => set({ autoUpdate })} />
          </div>
        </section>
      </div>
    );
  };

  const dialogView = () => {
    if (!dialog) return null;
    if (dialog.k === "install") {
      const it = dialog.item;
      return (
        <Modal title={`Install ${it.title} for ${org}?`} sub={`${it.publisher.name}${it.verified ? " · verified" : ""} · ${it.version}`} onClose={closeDialog}>
          <div className="dlg-b">
            <p className="hint">Everyone in {org} will be able to use it. It will be able to:</p>
            <PermList keys={dialog.perms} org={org} allowed={ov?.policy.network ?? []} />
            <p className="hint">{ov?.policy.autoUpdate === false ? "Updates wait for an admin." : "Updates automatically when permissions do not change."}</p>
            {dialog.err ? <p className="err" role="alert">{dialog.err}</p> : null}
          </div>
          <div className="dlg-f">
            <button type="button" className="btn sec" onClick={closeDialog}>
              Cancel
            </button>
            <button type="button" className="btn pri" disabled={busy} onClick={() => doInstall(dialog)}>
              Install
            </button>
          </div>
        </Modal>
      );
    }
    if (dialog.k === "update") {
      const i = dialog.inst;
      const u = i.update!;
      const diff = permDiff(i.permissions, u.permissions);
      return (
        <Modal title={`Update ${i.title ?? i.id} to ${u.version}?`} sub={`${i.publisher?.name ?? ""} · you have ${i.version}`} onClose={closeDialog}>
          <div className="dlg-b">
            <Banner tone="amber" icon={<AlertTriangle />} title={diff.added.length ? `This version asks for ${diff.added.length === 1 ? "one new permission" : `${diff.added.length} new permissions`}, so it waits for an admin.` : "A new major version waits for an admin."} />
            <PermList keys={[...diff.added, ...diff.kept]} org={org} allowed={ov?.policy.network ?? []} added={diff.added} />
            {diff.added.length ? (
              <div className="diff" aria-label="Permission changes">
                {diff.added.map((a) => (
                  <div key={a} className="a">
                    {a.startsWith("network:") ? `permissions.network + "${a.slice(8)}"` : `permissions + ${a}`}
                  </div>
                ))}
              </div>
            ) : null}
            {dialog.err ? <p className="err" role="alert">{dialog.err}</p> : null}
          </div>
          <div className="dlg-f">
            <button type="button" className="btn sec" onClick={closeDialog}>
              Stay on {i.version}
            </button>
            <button type="button" className="btn pri" disabled={busy} onClick={() => doUpdate(dialog)}>
              Approve and update
            </button>
          </div>
        </Modal>
      );
    }
    if (dialog.k === "request") {
      const it = dialog.item;
      return (
        <Modal title={`Request ${it.title}`} sub={`Goes to the admins of ${org}`} onClose={closeDialog}>
          <div className="dlg-b">
            <label className="hint" htmlFor="pm-why">
              Why do you need it? (optional)
            </label>
            <textarea id="pm-why" className="ta" maxLength={500} value={dialog.reason} onChange={(e) => setDialog({ ...dialog, reason: e.target.value })} />
            <p className="hint">You'll get a notification when an admin answers.</p>
            {dialog.err ? <p className="err" role="alert">{dialog.err}</p> : null}
          </div>
          <div className="dlg-f">
            <button type="button" className="btn sec" onClick={closeDialog}>
              Cancel
            </button>
            <button type="button" className="btn pri" disabled={busy} onClick={() => doRequest(dialog)}>
              Send request
            </button>
          </div>
        </Modal>
      );
    }
    const r = dialog.req;
    return (
      <Modal title={`Decline ${r.plugin?.title ?? r.pluginId}?`} sub={`${r.user.name || r.user.id} sees your reason on the request`} onClose={closeDialog}>
        <div className="dlg-b">
          <label className="hint" htmlFor="pm-decline">
            Reason (optional)
          </label>
          <textarea id="pm-decline" className="ta" maxLength={500} value={dialog.reason} onChange={(e) => setDialog({ ...dialog, reason: e.target.value })} />
        </div>
        <div className="dlg-f">
          <button type="button" className="btn sec" onClick={closeDialog}>
            Cancel
          </button>
          <button
            type="button"
            className="btn dan"
            onClick={() => {
              closeDialog();
              mutate(() => api.decline(p.ticket, r.id, dialog.reason), "Declined.");
            }}
          >
            Decline
          </button>
        </div>
      </Modal>
    );
  };

  return (
    <div className="pm" role="dialog" aria-modal="true" aria-label="Plugins">
      <div className="oct">
        <span className="crumbs">
          <span className="par">{org}</span>
          <span className="sep">/</span>
          {admin ? (
            <>
              <span className="par">Settings</span>
              <span className="sep">/</span>
            </>
          ) : null}
          <b>Plugins</b>
        </span>
        <span className="sp" />
        {admin ? (
          <span className="pill p-blue role">
            <Settings2 /> Organisation admin
          </span>
        ) : null}
        <button type="button" className="btn ic" aria-label="Close plugins" onClick={p.onClose}>
          <X />
        </button>
      </div>
      {p.compact ? chips : null}
      <div className="mk">
        {p.compact ? null : nav}
        <main className="mk-main">
          {view.k === "browse" ? browse : view.k === "details" ? detailsView(view) : view.k === "installed" ? installedView() : view.k === "requests" ? requestsView() : policyView()}
        </main>
      </div>
      {dialogView()}
      <div className="live" role="status" aria-live="polite">
        {toast?.text ?? ""}
      </div>
      {toast ? (
        <div className="toast" aria-hidden="true">
          <Package /> {toast.text}
          {toast.undo ? (
            <button
              type="button"
              className="btn sec"
              onClick={() => {
                toast.undo?.();
                setToast(null);
              }}
            >
              Undo
            </button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

function FileRow({ path, size: n }: { path: string; size: number }) {
  const kind = path.startsWith("server/") ? "Server" : path.startsWith("ui/") || path.startsWith("blocks/") ? "Browser" : path === "sbom.cdx.json" ? "Bill of materials" : path === "LICENSE" ? "Licence" : "File";
  return (
    <>
      <dt>{kind}</dt>
      <dd>
        <span className="mono">{path}</span> ({size(n) || "0 KB"})
      </dd>
    </>
  );
}

function Modal({ title, sub, onClose, children }: { title: string; sub: string; onClose(): void; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    box.current?.querySelector<HTMLElement>("textarea, .dlg-f .pri, button")?.focus();
  }, []);
  // A Tab trap: focus stays in the dialog until it closes.
  const trap = (e: React.KeyboardEvent) => {
    if (e.key !== "Tab" || !box.current) return;
    const els = [...box.current.querySelectorAll<HTMLElement>("button:not([disabled]), textarea, input, select")];
    if (!els.length) return;
    const [first, last] = [els[0], els[els.length - 1]];
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  };
  return (
    <div className="mask" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="dlg" role="dialog" aria-modal="true" aria-label={title} ref={box} onKeyDown={trap}>
        <div className="dlg-h">
          <div style={{ flex: 1 }}>
            <h3>{title}</h3>
            <p>{sub}</p>
          </div>
          <button type="button" className="btn ic" aria-label="Close" onClick={onClose}>
            <X />
          </button>
        </div>
        {children}
      </div>
    </div>
  );
}

function InstalledRow(p: {
  i: Installed;
  admin: boolean;
  onToggle(on: boolean): void;
  onPin(): void;
  onRollback(): void;
  onRemove(): void;
  onUpdate(el: HTMLElement): void;
  onDetails(): void;
}) {
  const { i } = p;
  const [menu, setMenu] = useState(false);
  const revoked = i.state === "revoked";
  const status = revoked ? <span className="pill p-red">Revoked</span> : i.state === "refused" ? <span className="pill p-red">Refused</span> : i.enabled ? <span className="pill p-green">Active</span> : <span className="pill p-gray">Off</span>;
  return (
    <tr className={revoked ? "rv" : undefined}>
      <td>
        <div className="nm">
          <Tile id={i.id} kinds={i.kinds} />
          <div style={{ minWidth: 0 }}>
            <b>{i.title ?? i.id}</b>
            <small>
              {i.publisher?.name ?? i.registry}
              {i.pinned ? ` · pinned to ${i.version}` : ""}
              {i.state !== "active" && i.reason ? ` · ${i.reason}` : ""}
            </small>
          </div>
        </div>
      </td>
      <td>{kindsLabel(i.kinds)}</td>
      <td>
        <span className="ver">{i.version}</span>
        {i.update ? (
          p.admin ? (
            <button type="button" className="btn sec" style={{ marginLeft: ".375rem" }} onClick={(e) => p.onUpdate(e.currentTarget)}>
              {i.update.version} needs approval
            </button>
          ) : (
            <span className="hint"> · {i.update.version} waits for an admin</span>
          )
        ) : null}
      </td>
      <td>
        {status} {i.server ? <span className="pill p-amber">Server</span> : null}
      </td>
      <td>
        {p.admin ? (
          revoked ? (
            <button type="button" className="btn dan" onClick={p.onRemove}>
              Remove
            </button>
          ) : (
            <span style={{ display: "inline-flex", gap: ".375rem", alignItems: "center" }}>
              <Switch on={i.enabled && i.state === "active"} label={`${i.title ?? i.id} on for everyone`} disabled={i.state !== "active"} onChange={p.onToggle} />
              <span className="rowmenu">
                <button type="button" className="btn ic" aria-label={`More for ${i.title ?? i.id}`} aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu(!menu)}>
                  <MoreHorizontal />
                </button>
                {menu ? (
                  <div className="pop" role="menu" onKeyDown={(e) => e.key === "Escape" && setMenu(false)}>
                    <h4>{i.title ?? i.id}</h4>
                    <button type="button" role="menuitem" className="mi" onClick={() => (setMenu(false), p.onDetails())}>
                      Details and permissions
                    </button>
                    {i.previous ? (
                      <button type="button" role="menuitem" className="mi" onClick={() => (setMenu(false), p.onRollback())}>
                        Roll back to {i.previous}
                      </button>
                    ) : null}
                    <button type="button" role="menuitem" className="mi" onClick={() => (setMenu(false), p.onPin())}>
                      {i.pinned ? "Unpin (update on its own)" : "Pin this version"}
                    </button>
                    <div className="sepl" />
                    <button type="button" role="menuitem" className="mi dan" onClick={() => (setMenu(false), p.onRemove())}>
                      Uninstall
                    </button>
                  </div>
                ) : null}
              </span>
            </span>
          )
        ) : null}
      </td>
    </tr>
  );
}

function ListEditor({ label, placeholder, values, onChange, mono, validate }: { label: string; placeholder: string; values: string[]; onChange(v: string[]): void; mono?: boolean; validate?: (v: string) => boolean }) {
  const [v, setV] = useState("");
  const ok = v.trim() && (!validate || validate(v.trim())) && !values.includes(v.trim());
  return (
    <div>
      <div className="chips" role="list" aria-label={label}>
        {values.map((x) => (
          <span key={x} className="chp" role="listitem" style={mono ? undefined : { fontFamily: "inherit" }}>
            {x.replace(/^https:\/\//, "")}
            <button type="button" aria-label={`Remove ${x}`} onClick={() => onChange(values.filter((y) => y !== x))}>
              <X />
            </button>
          </span>
        ))}
      </div>
      <form
        className="netadd"
        onSubmit={(e) => {
          e.preventDefault();
          if (ok) {
            onChange([...values, v.trim()]);
            setV("");
          }
        }}
      >
        <label className="inp">
          <input aria-label={label} placeholder={placeholder} value={v} onChange={(e) => setV(e.target.value)} />
        </label>
        <button type="submit" className="btn sec" disabled={!ok}>
          Add
        </button>
      </form>
    </div>
  );
}
