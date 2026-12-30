// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// The person's own pages (AP-12, docs/prototypes/ai-tokens), laid out like Settings (9a): Profile,
// Sign-in and security, and AI apps, where they connect their own AI app with a token (ADR-093).

import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { CircleCheck, CloudOff, Copy, Eye, Fingerprint, KeyRound, Lock, LogOut, Monitor, MoreHorizontal, PencilLine, Plug, Plus, RefreshCw, Shield, TriangleAlert, Unplug, User } from "lucide-react";
import { ago, api, DEMO } from "./api";
import { addPasskey, deviceName, passkeysSupported } from "./passkey";
import { link, onLink, signOutTo } from "./router";
import { useApp } from "./shell";
import { Empty, Modal, useMenu, useToast } from "./ui";

const PAGES: [string, string, ReactNode][] = [
  ["/me", "Profile", <User size={16} key="p" />],
  ["/me/security", "Sign-in and security", <KeyRound size={16} key="s" />],
  ["/me/ai-apps", "AI apps", <Plug size={16} key="a" />],
];

export function MePage({ path }: { path: string }) {
  const at = PAGES.find(([p]) => p === path) ?? PAGES[0]!;
  return (
    <>
      <div className="mn-t">
        <span className="crumbs">
          <span className="par">You</span>
          <span className="sep">›</span>
          <span className="cname">{at[1]}</span>
        </span>
      </div>
      <div className="stg">
        <nav className="stg-n" aria-label="Your settings">
          {PAGES.map(([p, label, icon]) => (
            <a key={p} className="nv" href={link(p)} aria-current={p === at[0] ? "true" : undefined} onClick={(e) => onLink(e, p)}>
              {icon}
              <span className="l">{label}</span>
            </a>
          ))}
        </nav>
        <div className="stg-b acct">{at[0] === "/me/security" ? <Security /> : at[0] === "/me/ai-apps" ? <AiApps /> : <Profile />}</div>
      </div>
    </>
  );
}

function Head({ title, sub, children }: { title: string; sub: string; children?: ReactNode }) {
  return (
    <div className="acct-h">
      <div>
        <h3>{title}</h3>
        <p className="hint">{sub}</p>
      </div>
      {children}
    </div>
  );
}

function Profile() {
  const { me, reload } = useApp();
  const toast = useToast();
  const [name, setName] = useState(me.name);
  const save = async () => {
    try {
      await api.patch("/me", { name });
      await reload();
      toast(DEMO ? "Demo: not saved" : "Saved");
    } catch (e) {
      toast((e as Error).message);
    }
  };
  return (
    <>
      <Head title="Profile" sub="How you appear to people you work with." />
      <div className="sec">
        <div className="sec-r">
          <span className="m">
            <b>Name</b>
            <small>Shown to people you work with.</small>
          </span>
          <div className="inp">
            <input value={name} onChange={(e) => setName(e.target.value)} aria-label="Name" />
          </div>
          <button className="btn sec" onClick={save}>
            Save
          </button>
        </div>
        <div className="sec-r">
          <span className="m">
            <b>E-mail</b>
            <small>Used to sign in.</small>
          </span>
          <span className="acct-v">{me.email}</span>
        </div>
      </div>
    </>
  );
}

function Security() {
  const toast = useToast();
  const [pw, setPw] = useState({ current: "", password: "" });
  const [keys, setKeys] = useState<{ id: string; name: string; createdAt: number; lastUsedAt: number | null }[]>([]);
  const loadKeys = useCallback(() => api.get<{ passkeys: typeof keys }>("/passkeys").then((r) => setKeys(r.passkeys), () => {}), []);
  useEffect(() => {
    loadKeys();
  }, [loadKeys]);
  const add = async () => {
    try {
      await addPasskey(deviceName());
      await loadKeys();
      toast("Passkey added");
    } catch (e) {
      if ((e as Error).name !== "NotAllowedError") toast((e as Error).message);
    }
  };
  const change = async () => {
    try {
      await api.post("/me/password", pw);
      setPw({ current: "", password: "" });
      toast("Password changed. Other devices were signed out and AI apps disconnected.");
    } catch (e) {
      toast((e as Error).message);
    }
  };
  const others = () =>
    api.del<{ signedOut: number }>("/auth/sessions/others").then(
      (r) => toast(`Signed out ${r.signedOut} other session${r.signedOut === 1 ? "" : "s"}`),
      (e) => toast((e as Error).message),
    );
  return (
    <>
      <Head title="Sign-in and security" sub="How you get in, and where you are signed in." />
      <div className="sec">
        <div className="sec-h">
          Passkeys
          <span className="sp" />
          {passkeysSupported() && (
            <button className="btn sec" onClick={add}>
              <Plus size={14} />
              Add a passkey
            </button>
          )}
        </div>
        {keys.length ? (
          keys.map((k) => (
            <div className="sec-r" key={k.id}>
              <span className="at">
                <Fingerprint size={16} />
              </span>
              <span className="m">
                <b>{k.name}</b>
                <small>
                  Added {ago(k.createdAt)}
                  {k.lastUsedAt ? ` · last used ${ago(k.lastUsedAt)}` : ""}
                </small>
              </span>
              <button className="btn" aria-label={`Remove ${k.name}`} onClick={() => api.del(`/passkeys/${encodeURIComponent(k.id)}`).then(loadKeys, (e) => toast((e as Error).message))}>
                Remove
              </button>
            </div>
          ))
        ) : (
          <div className="sec-r">
            <span className="m">
              <small>Sign in with Touch ID, Windows Hello, your phone or a security key instead of a password.</small>
            </span>
          </div>
        )}
      </div>
      <div className="sec">
        <div className="sec-h">Password</div>
        <form className="pw-f" onSubmit={(e) => (e.preventDefault(), void change())}>
          <div>
            <label className="lbl" htmlFor="pw-cur">
              Current password
            </label>
            <div className="inp">
              <input id="pw-cur" type="password" value={pw.current} onChange={(e) => setPw({ ...pw, current: e.target.value })} autoComplete="current-password" />
            </div>
          </div>
          <div>
            <label className="lbl" htmlFor="pw-new">
              New password
            </label>
            <div className="inp">
              <input id="pw-new" type="password" value={pw.password} onChange={(e) => setPw({ ...pw, password: e.target.value })} autoComplete="new-password" />
            </div>
          </div>
          <button className="btn sec" disabled={!pw.password}>
            Change
          </button>
        </form>
      </div>
      <div className="sec">
        <div className="sec-r">
          <span className="at">
            <Monitor size={16} />
          </span>
          <span className="m">
            <b>Other sessions</b>
            <small>Signs you out everywhere except here, and disconnects your AI apps.</small>
          </span>
          <button className="btn sec" onClick={others}>
            Sign out others
          </button>
        </div>
        <div className="sec-r">
          <span className="at">
            <LogOut size={16} />
          </span>
          <span className="m">
            <b>This device</b>
            <small>You will need to sign in again.</small>
          </span>
          <button
            className="btn dan"
            onClick={async () => {
              await api.post("/auth/logout");
              signOutTo();
            }}
          >
            Sign out
          </button>
        </div>
      </div>
    </>
  );
}

// ---------- AI apps ----------

interface AiApp {
  id: string;
  name: string;
  readOnly: boolean;
  createdAt: number;
  expiresAt: number;
  expired: boolean;
  lastUsedAt: number | null;
}
interface AiAppList {
  enabled: boolean;
  tokens: AiApp[];
}
interface Made {
  id: string;
  name: string;
  token: string;
  mcpUrl: string;
  config: unknown;
}

const DAY = 86_400_000;
/** The server's limit (ai_tokens.rs MAX_PER_PERSON). */
const MAX_APPS = 10;
const day = (ms: number) => new Date(ms).toLocaleDateString([], { day: "numeric", month: "short", year: "numeric" });

function Ends({ a }: { a: AiApp }) {
  const days = Math.ceil((a.expiresAt - Date.now()) / DAY);
  if (a.expired || days <= 0) return <span className="pill p-red">Ended</span>;
  if (days <= 7) return <span className="pill p-amber">Ends in {days === 1 ? "1 day" : `${days} days`}</span>;
  return (
    <>
      <span className="ap-k">Ends </span>
      {day(a.expiresAt)}
    </>
  );
}

function AiApps() {
  const toast = useToast();
  const menu = useMenu();
  const [d, setD] = useState<AiAppList | "loading" | "failed">("loading");
  const [adding, setAdding] = useState(false);
  const [made, setMade] = useState<Made | null>(null);
  const [gone, setGone] = useState<AiApp | null>(null);
  const page = useRef<HTMLDivElement>(null);
  const load = useCallback(() => api.get<AiAppList>("/me/ai-tokens").then(setD, () => setD((was) => (typeof was === "string" ? "failed" : was))), []);
  useEffect(() => {
    void load();
  }, [load]);

  const list = typeof d === "string" ? null : d;
  const used = made && list?.tokens.find((t) => t.id === made.id)?.lastUsedAt;
  // While the configuration is on screen, look for the app's first call.
  useEffect(() => {
    if (!made || used) return;
    const t = window.setInterval(load, 3000);
    return () => window.clearInterval(t);
  }, [made, used, load]);

  const remove = async (a: AiApp) => {
    try {
      await api.del(`/me/ai-tokens/${encodeURIComponent(a.id)}`);
      toast(`${a.name} disconnected`);
    } catch (e) {
      toast((e as Error).message);
    }
    setGone(null);
    await load();
    // The row that opened the dialog is gone: keep the keyboard on this page.
    page.current?.querySelector<HTMLElement>("[data-connect]")?.focus();
  };

  const full = (list?.tokens.length ?? 0) >= MAX_APPS;
  const connect = (
    <button className="btn pri" data-connect disabled={!list || full} onClick={() => setAdding(true)}>
      <Plus size={16} />
      Connect an app
    </button>
  );
  const empty = list?.enabled && !list.tokens.length;
  return (
    <div ref={page}>
      <Head title="AI apps" sub="Let the AI app you already use read and write files here as you. It can open only what you can open.">
        {d === "loading" || (list?.enabled && !empty) ? connect : null}
      </Head>
      {d === "failed" ? (
        <div className="sec">
          <Empty icon={<CloudOff size={28} />} title="Could not load your apps" text="Check your connection, then try again. Connected apps keep working.">
            <button className="btn sec" onClick={() => (setD("loading"), void load())}>
              <RefreshCw size={14} />
              Try again
            </button>
          </Empty>
        </div>
      ) : list && !list.enabled ? (
        <div className="sec">
          <Empty icon={<Lock size={28} />} title="Turned off on this server" text="Ask an admin if you want to connect your own AI app." />
        </div>
      ) : empty ? (
        <div className="sec">
          <Empty icon={<Plug size={28} />} title="No apps connected" text="Create a token, paste it into your AI app, and what it writes appears on the page as you watch.">
            {connect}
          </Empty>
        </div>
      ) : (
        <>
          {full && (
            <p className="once" role="status">
              <TriangleAlert size={16} />
              <span>You have {MAX_APPS} apps, the most one person can connect. Disconnect one to add another.</span>
            </p>
          )}
          <div className="sec" role="table" aria-label="Connected apps" aria-busy={!list}>
            <div className="ap ap-h" role="row">
              <span role="columnheader">App</span>
              <span role="columnheader">Access</span>
              <span role="columnheader" className="ap-u">
                Last used
              </span>
              <span role="columnheader">Ends</span>
              <span role="columnheader">
                <span className="sr-only">Actions</span>
              </span>
            </div>
            {list
              ? list.tokens.map((a) => (
                  <div className="ap" role="row" key={a.id}>
                    <div className="ap-n" role="cell">
                      <span className="at">{a.readOnly ? <Eye size={16} /> : <PencilLine size={16} />}</span>
                      <span>
                        <b>{a.name}</b>
                        <small>Added {ago(a.createdAt)}</small>
                      </span>
                    </div>
                    <div className="ap-a" role="cell">
                      <span className={`pill ${a.readOnly ? "p-gray" : "p-blue"}`}>{a.readOnly ? "Read only" : "Read and write"}</span>
                    </div>
                    <div className="ap-u" role="cell">
                      {a.lastUsedAt ? ago(a.lastUsedAt) : "Never"}
                    </div>
                    <div className="ap-e" role="cell">
                      <Ends a={a} />
                    </div>
                    <div className="ap-m" role="cell">
                      <button
                        className="btn ic"
                        aria-haspopup="menu"
                        aria-label={`Actions for ${a.name}`}
                        onClick={(e) => menu(e.currentTarget, a.name, [{ label: "Disconnect", icon: <Unplug size={16} />, danger: true, run: () => setGone(a) }])}
                      >
                        <MoreHorizontal size={16} />
                      </button>
                    </div>
                  </div>
                ))
              : [0, 1, 2].map((i) => (
                  <div className="ap" key={i} aria-hidden="true">
                    <div className="ap-n">
                      <span className="at" />
                      <span className="sk" style={{ width: "9rem" }} />
                    </div>
                    <span className="sk" style={{ width: "5rem" }} />
                  </div>
                ))}
          </div>
          <p className="hint acct-ft">
            <Shield size={14} />
            <span>Changing your password or signing out other sessions disconnects every app.</span>
          </p>
        </>
      )}
      {adding && (
        <ConnectDialog
          onClose={() => setAdding(false)}
          onMade={(m) => {
            setAdding(false);
            setMade(m);
            void load();
          }}
        />
      )}
      {made && <TokenDialog made={made} connected={!!used} onClose={() => (setMade(null), void load())} />}
      {gone && (
        <Modal
          title={`Disconnect ${gone.name}?`}
          sub="It loses access within a minute. Everything it wrote stays. To use it again, you connect it again."
          onClose={() => setGone(null)}
          footer={
            <>
              <button className="btn sec" data-autofocus onClick={() => setGone(null)}>
                Cancel
              </button>
              <button className="btn dan" onClick={() => remove(gone)}>
                Disconnect
              </button>
            </>
          }
        />
      )}
    </div>
  );
}

function ConnectDialog({ onClose, onMade }: { onClose: () => void; onMade: (m: Made) => void }) {
  const [name, setName] = useState("");
  const [readOnly, setReadOnly] = useState(false);
  const [days, setDays] = useState(90);
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const make = async () => {
    const n = name.trim();
    if (!n) return setErr("Name the app that will use it.");
    if (busy) return;
    setBusy(true);
    try {
      onMade({ name: n, ...(await api.post<Omit<Made, "name">>("/me/ai-tokens", { name: n, readOnly, days })) });
    } catch (e) {
      setErr((e as Error).message);
      setBusy(false);
    }
  };
  const access = (ro: boolean, icon: ReactNode, title: string, text: string) => (
    <label className={`tp ${readOnly === ro ? "on" : ""}`}>
      <input type="radio" className="sr-only" name="ai-access" checked={readOnly === ro} onChange={() => setReadOnly(ro)} />
      {icon}
      <b>{title}</b>
      <small>{text}</small>
    </label>
  );
  return (
    <Modal
      title="Connect an app"
      sub="It works as you, and can open only what you can open."
      onClose={onClose}
      onSubmit={make}
      footer={
        <>
          <button type="button" className="btn sec" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn pri" disabled={busy}>
            Continue
          </button>
        </>
      }
    >
      <div className="fg">
        <label className="lbl" htmlFor="ai-name">
          Name
        </label>
        <div className={`inp lg ${err ? "bad" : ""}`}>
          <input id="ai-name" value={name} maxLength={60} placeholder="Laptop assistant" autoComplete="off" aria-invalid={!!err} aria-describedby="ai-name-d" onChange={(e) => (setName(e.target.value), setErr(""))} />
        </div>
        {err ? (
          <p className="field-err" id="ai-name-d" role="alert">
            {err}
          </p>
        ) : (
          <p className="hint" id="ai-name-d" style={{ margin: ".375rem 0 0" }}>
            People see this name next to yours when the app writes.
          </p>
        )}
      </div>
      <fieldset className="fg acc-f">
        <legend className="lbl">Access</legend>
        <div className="acc">
          {access(false, <PencilLine size={18} />, "Read and write", "Creates files, writes and comments. Changes to text people wrote arrive as suggestions.")}
          {access(true, <Eye size={18} />, "Read only", "Searches and reads files. Cannot change anything.")}
        </div>
      </fieldset>
      <span className="lbl" id="ai-ends">
        Ends after
      </span>
      <div className="acc-e">
        <div className="seg" role="group" aria-labelledby="ai-ends">
          {([[30, "30 days"], [90, "90 days"], [365, "1 year"]] as const).map(([n, label]) => (
            <button type="button" key={n} aria-pressed={days === n} onClick={() => setDays(n)}>
              {label}
            </button>
          ))}
        </div>
        <span className="hint">Until {day(Date.now() + days * DAY)}</span>
      </div>
    </Modal>
  );
}

/** The configuration, shown once: a click beside the dialog does not close it. */
function TokenDialog({ made, connected, onClose }: { made: Made; connected: boolean; onClose: () => void }) {
  const toast = useToast();
  const [tab, setTab] = useState<"file" | "parts">("file");
  const pre = useRef<HTMLPreElement>(null);
  const config = JSON.stringify(made.config, null, 2);
  const [before, after] = config.split(made.token);
  const copy = async (text: string, el: HTMLElement | null) => {
    try {
      await navigator.clipboard.writeText(text);
      toast("Copied");
    } catch {
      // No clipboard on a plain http address: select it, so Ctrl+C works.
      if (el) window.getSelection()?.selectAllChildren(el);
      toast("Selected. Press Ctrl+C to copy.");
    }
  };
  return (
    <Modal
      title={`Add it to ${made.name}`}
      sub="Paste this into the app’s MCP settings, then restart the app."
      onClose={onClose}
      wide
      sticky
      footer={
        <>
          <span className={`wait ${connected ? "ok" : ""}`} role="status">
            {connected ? <CircleCheck size={16} /> : <i />}
            {connected ? "Connected" : "Waiting for the app to connect"}
          </span>
          <button className={`btn ${connected ? "pri" : "sec"}`} onClick={onClose}>
            Done
          </button>
        </>
      }
    >
      <p className="once">
        <KeyRound size={16} />
        <span>
          <b>Shown only once.</b> Anyone with this token can act as you, so keep it like a password.
        </span>
      </p>
      <div className="cb">
        <div className="cb-h">
          <div className="seg" role="group" aria-label="Format">
            <button aria-pressed={tab === "file"} onClick={() => setTab("file")}>
              Configuration file
            </button>
            <button aria-pressed={tab === "parts"} onClick={() => setTab("parts")}>
              Address and token
            </button>
          </div>
          <span className="sp" />
          {tab === "file" && (
            <button className="btn pri" data-autofocus onClick={() => copy(config, pre.current)}>
              <Copy size={14} />
              Copy
            </button>
          )}
        </div>
        {tab === "file" ? (
          <pre ref={pre} tabIndex={0} aria-label="Configuration">
            {before}
            <em>{made.token}</em>
            {after}
          </pre>
        ) : (
          (
            [
              ["Address", made.mcpUrl],
              ["Token", made.token],
            ] as const
          ).map(([label, value]) => (
            <div className="cb-r" key={label}>
              <span>{label}</span>
              <code>{value}</code>
              <button className="btn" aria-label={`Copy ${label.toLowerCase()}`} onClick={(e) => copy(value, e.currentTarget.parentElement!.querySelector("code"))}>
                <Copy size={14} />
                Copy
              </button>
            </div>
          ))
        )}
      </div>
    </Modal>
  );
}
