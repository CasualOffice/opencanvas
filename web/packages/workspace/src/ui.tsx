// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// Shared pieces: type tiles (owner decision 8), avatars, toasts, dialogs and menus. The app never
// uses the browser's prompt, confirm or alert dialogs (WSUX-01): names are asked in AskDialog, choices in
// ChooseDialog, and context menus (WSUX-02) open through MenuHost.

import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { Database, FileText, Shapes, Sheet, X } from "lucide-react";
import { initials, typeOf, type FileType } from "./api";

const TYPE_ICON = { document: FileText, spreadsheet: Sheet, whiteboard: Shapes, database: Database };

export function TypeIcon({ type, size = 16 }: { type: FileType | string; size?: number }) {
  const I = TYPE_ICON[(type as FileType) in TYPE_ICON ? (type as FileType) : "document"];
  return <I size={size} aria-hidden="true" />;
}

/** The type's tile: icon and colour, named for screen readers. */
export function TypeTile({ type, size = "md" }: { type: FileType | string; size?: "sm" | "md" | "lg" }) {
  const t = typeOf(type);
  const dim = size === "sm" ? "1.125rem" : size === "lg" ? "2.5rem" : "1.375rem";
  const r = size === "lg" ? ".625rem" : ".375rem";
  return (
    <span className={`ctile ${t.tone}`} style={{ width: dim, height: dim, borderRadius: r }} role="img" aria-label={t.label}>
      <TypeIcon type={type} size={size === "lg" ? 20 : 14} />
    </span>
  );
}

/** People without a colour of their own get one of these, by name, so a list is not all one blue. */
const AVATAR = ["#2a5ad7", "#7a45f0", "#c2491b", "#0b7a5f", "#c0306c", "#0f6b8f"];

/** White or near-black initials, whichever reads better on `hex` (WSUX-08: AA on any colour). */
export function inkOn(hex: string): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex);
  if (!m) return "#fff";
  const n = parseInt(m[1]!, 16);
  const lin = (c: number) => ((c /= 255) <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  const L = 0.2126 * lin(n >> 16) + 0.7152 * lin((n >> 8) & 255) + 0.0722 * lin(n & 255);
  return 1.05 / (L + 0.05) >= (L + 0.05) / 0.05 ? "#fff" : "#111114";
}

export function Avatar({ name, color, small }: { name: string; color?: string; small?: boolean }) {
  const bg = color && /^#[0-9a-f]{6}$/i.test(color) ? color : AVATAR[[...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7) % AVATAR.length]!;
  return (
    <span className={`av ${small ? "s" : ""}`} style={{ background: bg, color: inkOn(bg) }} title={name}>
      {initials(name)}
    </span>
  );
}

type ToastFn = (text: ReactNode, action?: { label: string; run: () => void }) => void;
const ToastCtx = createContext<ToastFn>(() => {});
export const useToast = () => useContext(ToastCtx);

export function ToastHost({ children }: { children: ReactNode }) {
  const [t, setT] = useState<{ text: ReactNode; action?: { label: string; run: () => void }; key: number } | null>(null);
  const timer = useRef<number>(0);
  const show = useCallback<ToastFn>((text, action) => {
    window.clearTimeout(timer.current);
    setT({ text, action, key: Date.now() });
    // A toast with an action (Undo) stays long enough to use it.
    timer.current = window.setTimeout(() => setT(null), action ? 8000 : 4000);
  }, []);
  return (
    <ToastCtx.Provider value={show}>
      {children}
      <div aria-live="polite" className="sr-live">
        {t && (
          <div className="toast app-toast" role="status" key={t.key}>
            {t.text}
            {t.action && (
              <button
                className="btn sec"
                onClick={() => {
                  t.action!.run();
                  setT(null);
                }}
              >
                {t.action.label}
              </button>
            )}
          </div>
        )}
      </div>
    </ToastCtx.Provider>
  );
}

/** Open dialogs and menus, top last: only the top one takes Escape and Tab. */
const LAYERS: HTMLElement[] = [];
let modalSeq = 0;

/**
 * A modal dialog: focus moves in, Escape and the backdrop close it, Tab stays inside, focus
 * returns after. With `onSubmit` the body and footer are one form, so Enter submits (WSUX-01).
 */
export function Modal({
  title,
  sub,
  onClose,
  children,
  footer,
  wide,
  sticky,
  onSubmit,
}: {
  title: string;
  sub?: ReactNode;
  onClose: () => void;
  children?: ReactNode;
  footer?: ReactNode;
  wide?: boolean;
  /** A click on the backdrop does not close it: for something shown only once. */
  sticky?: boolean;
  onSubmit?: () => void;
}) {
  const [id] = useState(() => `dlg-${++modalSeq}`);
  const ref = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  // Once, on open: re-running on every render moved focus back to the first field.
  useEffect(() => {
    const me = ref.current!;
    LAYERS.push(me);
    const prev = document.activeElement as HTMLElement | null;
    const first = me.querySelector<HTMLElement>("[data-autofocus],input:not([type=hidden]),select,textarea,.dlg-b button,.dlg-f button,[tabindex='0']");
    first?.focus();
    if (first instanceof HTMLInputElement && first.dataset.select !== undefined) first.select();
    const key = (e: KeyboardEvent) => {
      if (LAYERS[LAYERS.length - 1] !== me) return;
      if (e.key === "Escape") {
        e.preventDefault();
        close.current();
      }
      if (e.key === "Tab") {
        const f = [...me.querySelectorAll<HTMLElement>("input,select,button,textarea,a[href],[tabindex='0']")].filter((x) => !x.hasAttribute("disabled") && x.getClientRects().length > 0);
        if (!f.length) return;
        if (e.shiftKey && document.activeElement === f[0]) {
          e.preventDefault();
          f[f.length - 1]!.focus();
        } else if (!e.shiftKey && document.activeElement === f[f.length - 1]) {
          e.preventDefault();
          f[0]!.focus();
        }
      }
    };
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("keydown", key);
      LAYERS.splice(LAYERS.indexOf(me), 1);
      if (prev?.isConnected) prev.focus();
    };
  }, []);
  const body = (
    <>
      {children && <div className="dlg-b">{children}</div>}
      {footer && <div className="dlg-f">{footer}</div>}
    </>
  );
  return (
    <div className="mask app-mask" onMouseDown={(e) => !sticky && e.target === e.currentTarget && onClose()}>
      <div className={`dlg ${wide ? "wide" : ""}`} role="dialog" aria-modal="true" aria-labelledby={id} ref={ref}>
        <div className="dlg-h">
          <div style={{ flex: 1, minWidth: 0 }}>
            <h3 id={id}>{title}</h3>
            {sub && <p>{sub}</p>}
          </div>
          <button type="button" className="btn ic" data-close aria-label="Close" onClick={onClose}>
            <X size={16} />
          </button>
        </div>
        {onSubmit ? (
          <form
            className="dlg-form"
            noValidate
            onSubmit={(e) => {
              e.preventDefault();
              onSubmit();
            }}
          >
            {body}
          </form>
        ) : (
          body
        )}
      </div>
    </div>
  );
}

type Done = (v: string | null) => Promise<void> | void;

export interface AskProps {
  title: string;
  sub?: ReactNode;
  label?: string;
  value?: string;
  ok?: string;
  max?: number;
  validate?: (v: string) => string | null;
}

/** A one-field dialog instead of the browser prompt (WSUX-01): Enter saves, Escape cancels, errors inline. */
export function AskDialog({ title, sub, label = "Name", value = "", ok = "Save", max = 200, validate, onDone }: AskProps & { onDone: Done }) {
  const [v, setV] = useState(value);
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    const t = v.trim();
    const e = !t ? "Give it a name." : t.length > max ? `Keep it to ${max} characters.` : (validate?.(t) ?? "");
    if (e) return setErr(e);
    setBusy(true);
    try {
      await onDone(t);
    } catch (x) {
      setErr((x as Error).message);
      setBusy(false);
    }
  };
  return (
    <Modal
      title={title}
      sub={sub}
      onClose={() => onDone(null)}
      onSubmit={submit}
      footer={
        <>
          <button type="button" className="btn sec" onClick={() => onDone(null)}>
            Cancel
          </button>
          <button type="submit" className="btn pri" disabled={busy}>
            {ok}
          </button>
        </>
      }
    >
      <div className="fg" style={{ margin: 0 }}>
        <label className="lbl" htmlFor="ask-v">
          {label}
        </label>
        <div className={`inp lg ${err ? "bad" : ""}`}>
          <input id="ask-v" data-select value={v} aria-invalid={!!err} aria-describedby={err ? "ask-e" : undefined} onChange={(e) => (setV(e.target.value), setErr(""))} autoComplete="off" />
        </div>
        {err && (
          <p className="field-err" id="ask-e" role="alert">
            {err}
          </p>
        )}
      </div>
    </Modal>
  );
}

export interface ChooseProps {
  title: string;
  sub?: ReactNode;
  label: string;
  options: { value: string; label: string; disabled?: boolean }[];
  value?: string;
  ok: string;
  empty?: string;
}

/** Pick one of a list instead of the browser prompt (WSUX-01). */
export function ChooseDialog({ title, sub, label, options, value = "", ok, empty = "Pick one.", onDone }: ChooseProps & { onDone: Done }) {
  const [v, setV] = useState(value);
  const [err, setErr] = useState("");
  const submit = async () => {
    if (!v) return setErr(empty);
    try {
      await onDone(v);
    } catch (x) {
      setErr((x as Error).message);
    }
  };
  return (
    <Modal
      title={title}
      sub={sub}
      onClose={() => onDone(null)}
      onSubmit={submit}
      footer={
        <>
          <button type="button" className="btn sec" onClick={() => onDone(null)}>
            Cancel
          </button>
          <button type="submit" className="btn pri">
            {ok}
          </button>
        </>
      }
    >
      <div className="fg" style={{ margin: 0 }}>
        <label className="lbl" htmlFor="choose-v">
          {label}
        </label>
        <select id="choose-v" className={`rsel full ${err ? "bad" : ""}`} value={v} aria-invalid={!!err} aria-describedby={err ? "choose-e" : undefined} onChange={(e) => (setV(e.target.value), setErr(""))}>
          <option value="">Choose…</option>
          {options.map((o) => (
            <option key={o.value} value={o.value} disabled={o.disabled}>
              {o.label}
            </option>
          ))}
        </select>
        {err && (
          <p className="field-err" id="choose-e" role="alert">
            {err}
          </p>
        )}
      </div>
    </Modal>
  );
}

type Dlg = { kind: "ask"; p: AskProps; done: Done } | { kind: "choose"; p: ChooseProps; done: Done };
export interface Dialogs {
  /** Ask for a name; `act` runs with it, and if it throws the dialog stays open with the error. */
  ask: (p: AskProps, act: (v: string) => Promise<void> | void) => void;
  choose: (p: ChooseProps, act: (v: string) => Promise<void> | void) => void;
}
const DialogCtx = createContext<Dialogs>({ ask: () => {}, choose: () => {} });
export const useDialogs = () => useContext(DialogCtx);

export function DialogHost({ children }: { children: ReactNode }) {
  const [d, setD] = useState<Dlg | null>(null);
  const api = useRef<Dialogs>({
    ask: (p, act) => setD({ kind: "ask", p, done: async (v) => (v === null ? setD(null) : (await act(v), setD(null))) }),
    choose: (p, act) => setD({ kind: "choose", p, done: async (v) => (v === null ? setD(null) : (await act(v), setD(null))) }),
  });
  return (
    <DialogCtx.Provider value={api.current}>
      {children}
      {d?.kind === "ask" && <AskDialog key={d.p.title} {...d.p} onDone={d.done} />}
      {d?.kind === "choose" && <ChooseDialog key={d.p.title} {...d.p} onDone={d.done} />}
    </DialogCtx.Provider>
  );
}

export type MenuItem = { label: string; icon?: ReactNode; run: () => void; disabled?: boolean; danger?: boolean; kbd?: string; line?: string } | "sep";
interface MenuReq {
  at: { x: number; y: number };
  label: string;
  items: MenuItem[];
  from: HTMLElement | null;
  n: number;
}
type OpenMenu = (at: { x: number; y: number } | HTMLElement, label: string, items: MenuItem[]) => void;
const MenuCtx = createContext<OpenMenu>(() => {});
/** Opens a context menu at a point, or under an element (WSUX-02). */
export const useMenu = () => useContext(MenuCtx);

export function MenuHost({ children }: { children: ReactNode }) {
  const [m, setM] = useState<MenuReq | null>(null);
  const n = useRef(0);
  const open = useCallback<OpenMenu>((at, label, items) => {
    const from = document.activeElement as HTMLElement | null;
    if (at instanceof HTMLElement) {
      const r = at.getBoundingClientRect();
      setM({ at: { x: r.left, y: r.bottom + 4 }, label, items, from: at.matches("button,a,[tabindex]") ? at : from, n: ++n.current });
    } else setM({ at, label, items, from, n: ++n.current });
  }, []);
  const close = useCallback(() => setM(null), []);
  return (
    <MenuCtx.Provider value={open}>
      {children}
      {m && <ContextMenu key={m.n} req={m} onClose={close} />}
    </MenuCtx.Provider>
  );
}

const isPhone = () => typeof matchMedia === "function" && matchMedia("(max-width: 48em)").matches;

/** True at phone widths (48em, as app.css), following resizes: for layouts that differ, not just restyle. */
export function usePhone(): boolean {
  const [p, setP] = useState(isPhone);
  useEffect(() => {
    if (typeof matchMedia !== "function") return;
    const m = matchMedia("(max-width: 48em)");
    const on = () => setP(m.matches);
    m.addEventListener("change", on);
    return () => m.removeEventListener("change", on);
  }, []);
  return p;
}

function ContextMenu({ req, onClose }: { req: MenuReq; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  const [phone] = useState(isPhone);
  useEffect(() => {
    const el = ref.current!;
    LAYERS.push(el);
    if (!phone) {
      const r = el.getBoundingClientRect();
      const W = document.documentElement.clientWidth;
      const H = document.documentElement.clientHeight;
      setPos({ left: Math.max(8, Math.min(req.at.x, W - r.width - 8)), top: req.at.y + r.height > H - 8 ? Math.max(8, Math.min(req.at.y, H) - r.height) : req.at.y });
    }
    el.querySelector<HTMLElement>("[role=menuitem]:not(:disabled)")?.focus();
    const out = (e: Event) => !el.contains(e.target as Node) && onClose();
    // Escape closes it even when focus is elsewhere (a click outside the items).
    const esc = (e: KeyboardEvent) => e.key === "Escape" && LAYERS[LAYERS.length - 1] === el && (e.preventDefault(), onClose());
    window.addEventListener("keydown", esc);
    const t = window.setTimeout(() => {
      document.addEventListener("mousedown", out);
      document.addEventListener("touchstart", out);
      window.addEventListener("resize", onClose);
    }, 0);
    return () => {
      window.clearTimeout(t);
      window.removeEventListener("keydown", esc);
      LAYERS.splice(LAYERS.indexOf(el), 1);
      document.removeEventListener("mousedown", out);
      document.removeEventListener("touchstart", out);
      window.removeEventListener("resize", onClose);
      if (req.from?.isConnected && !document.querySelector("[role=dialog]")) req.from.focus();
    };
  }, [req, onClose, phone]);
  const keys = (e: React.KeyboardEvent) => {
    const items = [...(ref.current?.querySelectorAll<HTMLElement>("[role=menuitem]:not(:disabled)") ?? [])];
    const i = items.indexOf(document.activeElement as HTMLElement);
    const to = (k: number) => (e.preventDefault(), items[(k + items.length) % items.length]?.focus());
    if (e.key === "ArrowDown") to(i + 1);
    else if (e.key === "ArrowUp") to(i - 1);
    else if (e.key === "Home") to(0);
    else if (e.key === "End") to(items.length - 1);
    else if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key.length === 1 && /\S/.test(e.key)) {
      const starts = (x: HTMLElement) => !!x.textContent?.trim().toLowerCase().startsWith(e.key.toLowerCase());
      const k = items.findIndex((x, j) => j > i && starts(x));
      const k0 = k >= 0 ? k : items.findIndex(starts);
      if (k0 >= 0) to(k0);
    }
  };
  const menu = (
    <div
      ref={ref}
      className={`pop ctx-menu ${phone ? "ctx-sheet" : ""}`}
      role="menu"
      aria-label={req.label}
      onKeyDown={keys}
      onContextMenu={(e) => e.preventDefault()}
      style={phone ? undefined : { position: "fixed", left: pos?.left ?? req.at.x, top: pos?.top ?? req.at.y, opacity: pos ? 1 : 0 }}
    >
      {phone && (
        <div className="ctx-h" aria-hidden="true">
          {req.label}
        </div>
      )}
      {req.items.map((it, k) =>
        it === "sep" ? (
          <div className="sepl" key={k} role="separator" />
        ) : (
          <button
            key={k}
            type="button"
            role="menuitem"
            className={`mi ${it.danger ? "dan" : ""}`}
            disabled={it.disabled}
            onClick={() => {
              onClose();
              it.run();
            }}
          >
            {it.icon}
            {it.line ? (
              <span className="m">
                <b>{it.label}</b>
                <small>{it.line}</small>
              </span>
            ) : (
              <span className="l">{it.label}</span>
            )}
            {it.kbd && <kbd>{it.kbd}</kbd>}
          </button>
        ),
      )}
    </div>
  );
  return phone ? (
    <div className="mask app-mask ctx-mask" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      {menu}
    </div>
  ) : (
    menu
  );
}

/**
 * Right-click, Shift+F10, the context-menu key and a long press on touch all open the same menu
 * (WSUX-02). Spread the result on the element.
 */
export function useContextMenu(label: string, items: () => MenuItem[]) {
  const open = useMenu();
  const timer = useRef<number>(0);
  const start = useRef<{ x: number; y: number } | null>(null);
  const fired = useRef(false);
  return {
    onContextMenu: (e: React.MouseEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (fired.current) return;
      const el = e.currentTarget as HTMLElement;
      open(e.clientX || e.clientY ? { x: e.clientX, y: e.clientY } : el, label, items());
    },
    onKeyDown: (e: React.KeyboardEvent) => {
      if ((e.shiftKey && e.key === "F10") || e.key === "ContextMenu") {
        e.preventDefault();
        e.stopPropagation();
        open(e.currentTarget as HTMLElement, label, items());
      }
    },
    onPointerDown: (e: React.PointerEvent) => {
      if (e.pointerType !== "touch") return;
      fired.current = false;
      start.current = { x: e.clientX, y: e.clientY };
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => {
        fired.current = true;
        navigator.vibrate?.(10);
        open(start.current!, label, items());
      }, 500);
    },
    onPointerMove: (e: React.PointerEvent) => {
      if (start.current && Math.hypot(e.clientX - start.current.x, e.clientY - start.current.y) > 10) window.clearTimeout(timer.current);
    },
    onPointerUp: () => window.clearTimeout(timer.current),
    onPointerCancel: () => window.clearTimeout(timer.current),
    onClickCapture: (e: React.MouseEvent) => {
      // The tap that ended a long press does not also open the item.
      if (fired.current) {
        e.preventDefault();
        e.stopPropagation();
        fired.current = false;
      }
    },
  };
}

export function Empty({ icon, title, text, children }: { icon: ReactNode; title: string; text: string; children?: ReactNode }) {
  return (
    <div className="emp" style={{ height: "auto", padding: "3rem 1rem" }}>
      <span className="art">{icon}</span>
      <b>{title}</b>
      <p>{text}</p>
      {children && <div className="acts">{children}</div>}
    </div>
  );
}

export function Brand({ org }: { org?: string }) {
  return (
    <div className="brand">
      <span className="org" style={{ padding: 0, width: "auto" }}>
        <span className="ot t-blue" style={{ width: "2rem", height: "2rem", fontSize: ".8125rem" }}>
          {(org || "O").slice(0, 1).toUpperCase()}
        </span>
      </span>
      <span className="brand-t">
        <b>{org || "OpenCanvas Workspace"}</b>
        <small>OpenCanvas Workspace by CasualOffice</small>
      </span>
    </div>
  );
}
