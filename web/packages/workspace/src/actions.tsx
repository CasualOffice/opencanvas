// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// What you can do to a file, a folder, a workspace or a sidebar place (WSUX-01, WSUX-02): one set
// of actions behind the context menu, the ⋯ buttons, a long press and the file header's More menu.
// Names are asked in the app's own dialogs; Move to Trash has an Undo toast instead of a confirm.

import { useCallback } from "react";
import {
  Copy, Download, ExternalLink, FilePlus, FolderInput, FolderOpen, FolderPlus, LayoutTemplate, Link2, Pencil, Share, Star, StarOff, Trash2,
} from "lucide-react";
import { api, TYPES, type Card, type FileType, type Space } from "./api";
import { absUrl, go, link } from "./router";
import { useApp } from "./shell";
import { TypeTile, useDialogs, useToast, type MenuItem } from "./ui";

/** Downloads asked for from a menu outside the file: the file page starts them once its editor is ready. */
export const pendingExport = new Map<string, string>();

export type Place = { workspaceId: string; folderId?: string | null };

/** "General › Planning › Q4" for every folder, and the workspace itself, in tree order. */
export function destinations(spaces: Space[]): { value: string; label: string; ws: string; folder: string | null }[] {
  const out: { value: string; label: string; ws: string; folder: string | null }[] = [];
  for (const s of spaces.filter((x) => x.member)) {
    out.push({ value: `${s.id}/`, label: s.name, ws: s.id, folder: null });
    const walk = (parent: string | null, prefix: string, depth: number) => {
      if (depth > 8) return;
      for (const f of s.folders.filter((x) => x.parentId === parent)) {
        out.push({ value: `${s.id}/${f.id}`, label: `${prefix} › ${f.name}`, ws: s.id, folder: f.id });
        walk(f.id, `${prefix} › ${f.name}`, depth + 1);
      }
    };
    walk(null, s.name, 0);
  }
  return out;
}

const openTab = (path: string) => window.open(link(path), "_blank", "noopener");

export function useActions() {
  const { me, spaces, reload, openShare, openNew, openTemplates } = useApp();
  const toast = useToast();
  const dialogs = useDialogs();
  const fail = useCallback((e: unknown) => toast((e as Error).message), [toast]);

  const copy = (path: string, what: string) => {
    void navigator.clipboard?.writeText(absUrl(path)).catch(() => {});
    toast(what);
  };

  const renameFile = (c: { id: string; name: string }, after?: () => void) =>
    dialogs.ask({ title: "Rename", label: "Name", value: c.name, ok: "Rename" }, async (name) => {
      if (name === c.name) return;
      await api.patch(`/canvases/${c.id}`, { name });
      await reload();
      after?.();
      toast(`Renamed to “${name}”`);
    });

  const moveFile = (c: Card, after?: () => void) =>
    dialogs.choose(
      {
        title: `Move “${c.name}”`,
        label: "Destination",
        ok: "Move",
        empty: "Pick a workspace or folder.",
        options: destinations(spaces).map((d) => ({ value: d.value, label: d.label, disabled: d.ws === c.workspaceId && d.folder === (c.folderId ?? null) })),
      },
      async (v) => {
        const [ws, folder] = v.split("/") as [string, string];
        await api.patch(`/canvases/${c.id}`, { workspaceId: ws, folderId: folder || "" });
        await reload();
        after?.();
        toast(`Moved to ${destinations(spaces).find((d) => d.value === v)?.label ?? "the folder"}`);
      },
    );

  const trashFile = async (c: { id: string; name: string }, after?: () => void) => {
    try {
      await api.del(`/canvases/${c.id}`);
      await reload();
      after?.();
      toast(`“${c.name}” moved to Trash`, {
        label: "Undo",
        run: () =>
          void api
            .post(`/trash/canvas/${c.id}/restore`)
            .then(() => reload())
            .then(() => toast(`Restored “${c.name}”`), fail),
      });
    } catch (e) {
      fail(e);
    }
  };

  const duplicate = async (c: { id: string }) => {
    try {
      const r = await api.post<{ id: string }>(`/canvases/${c.id}/duplicate`);
      await reload();
      toast("Copy made", { label: "Open", run: () => go(`/c/${r.id}`) });
    } catch (e) {
      fail(e);
    }
  };

  const star = async (c: Card) => {
    try {
      await (c.star ? api.del(`/canvases/${c.id}/star`) : api.put(`/canvases/${c.id}/star`));
      await reload();
    } catch (e) {
      fail(e);
    }
  };

  const fileItems = (c: Card, opts: { after?: () => void; open?: boolean } = {}): MenuItem[] => {
    const canEdit = c.role !== "view" && c.role !== "comment" && me.role !== "guest";
    const full = c.role === "full";
    return [
      ...(opts.open === false
        ? []
        : [
            { label: "Open", icon: <FolderOpen size={14} />, run: () => go(`/c/${c.id}`) },
            { label: "Open in new tab", icon: <ExternalLink size={14} />, run: () => openTab(`/c/${c.id}`) },
            "sep" as const,
          ]),
      { label: "Rename", icon: <Pencil size={14} />, run: () => renameFile(c, opts.after), disabled: !canEdit },
      { label: "Move to…", icon: <FolderInput size={14} />, run: () => moveFile(c, opts.after), disabled: !full },
      { label: "Duplicate", icon: <Copy size={14} />, run: () => void duplicate(c), disabled: me.role === "guest" },
      { label: c.star ? "Remove from favourites" : "Add to favourites", icon: c.star ? <StarOff size={14} /> : <Star size={14} />, run: () => void star(c).then(opts.after) },
      "sep",
      { label: "Share", icon: <Share size={14} />, run: () => openShare(c) },
      { label: "Copy link", icon: <Link2 size={14} />, run: () => copy(`/c/${c.id}`, "Link copied. Only people with access can open it.") },
      {
        label: "Download",
        icon: <Download size={14} />,
        run: () => {
          pendingExport.set(c.id, "ocanvas");
          go(`/c/${c.id}`);
        },
      },
      "sep",
      { label: "Move to Trash", icon: <Trash2 size={14} />, danger: true, run: () => void trashFile(c, opts.after), disabled: !full },
    ];
  };

  const newItems = (place: Place | null): MenuItem[] =>
    place
      ? [
          ...TYPES.map((t) => ({ label: t.label, line: t.line, icon: <TypeTile type={t.id} />, run: () => void createFile(place, t.id) })),
          "sep" as const,
          { label: "From a template…", icon: <LayoutTemplate size={14} />, kbd: "C", run: () => openTemplates(place) },
          { label: "Folder", icon: <FolderPlus size={14} />, run: () => newFolder(place) },
        ]
      : [];

  const createFile = async (place: Place, type: FileType) => {
    try {
      const r = await api.post<{ id: string }>("/canvases", { type, workspaceId: place.workspaceId, folderId: place.folderId || undefined });
      await reload();
      go(`/c/${r.id}`);
    } catch (e) {
      fail(e);
    }
  };

  const newFolder = (place: Place) =>
    dialogs.ask({ title: "New folder", label: "Name", value: "", ok: "Create", max: 120, sub: `In ${placeLabel(spaces, place)}` }, async (name) => {
      const r = await api.post<{ id: string }>("/folders", { workspaceId: place.workspaceId, parentId: place.folderId || undefined, name });
      await reload();
      // Into the new folder: the tree opens to it, and New creates there.
      go(`/f/${r.id}`);
      toast(`Folder “${name}” created`);
    });

  const folderItems = (s: Space, f: { id: string; name: string; parentId: string | null }): MenuItem[] => {
    const full = s.role === "full" || me.role === "owner" || me.role === "admin";
    const kids = (id: string): string[] => s.folders.filter((x) => x.parentId === id).flatMap((x) => [x.id, ...kids(x.id)]);
    const no = new Set([f.id, ...kids(f.id)]);
    return [
      { label: "Open", icon: <FolderOpen size={14} />, run: () => go(`/f/${f.id}`) },
      { label: "Open in new tab", icon: <ExternalLink size={14} />, run: () => openTab(`/f/${f.id}`) },
      "sep",
      { label: "New file here…", icon: <FilePlus size={14} />, run: () => openNew({ workspaceId: s.id, folderId: f.id }), disabled: me.role === "guest" },
      { label: "New folder", icon: <FolderPlus size={14} />, run: () => newFolder({ workspaceId: s.id, folderId: f.id }), disabled: me.role === "guest" },
      "sep",
      {
        label: "Rename",
        icon: <Pencil size={14} />,
        disabled: !full,
        run: () =>
          dialogs.ask({ title: "Rename folder", label: "Name", value: f.name, ok: "Rename", max: 120 }, async (name) => {
            await api.patch(`/folders/${f.id}`, { name });
            await reload();
            toast(`Renamed to “${name}”`);
          }),
      },
      {
        label: "Move to…",
        icon: <FolderInput size={14} />,
        disabled: !full,
        run: () =>
          dialogs.choose(
            {
              title: `Move “${f.name}”`,
              sub: "Folders move inside their workspace; everything in it moves too.",
              label: "Destination",
              ok: "Move",
              empty: "Pick a place.",
              options: destinations(spaces)
                .filter((d) => d.ws === s.id && !(d.folder && no.has(d.folder)))
                .map((d) => ({ value: d.value, label: d.folder ? d.label : `${d.label} (top level)`, disabled: (d.folder ?? null) === f.parentId })),
            },
            async (v) => {
              await api.patch(`/folders/${f.id}`, { parentId: v.split("/")[1] ?? "" });
              await reload();
              toast(`Moved “${f.name}”`);
            },
          ),
      },
      { label: "Copy link", icon: <Link2 size={14} />, run: () => copy(`/f/${f.id}`, "Link copied. Only people with access can open it.") },
      "sep",
      {
        label: "Move to Trash",
        icon: <Trash2 size={14} />,
        danger: true,
        disabled: !full,
        run: async () => {
          try {
            await api.del(`/folders/${f.id}`);
            await reload();
            if (location.href.includes(`/f/${f.id}`)) go(`/w/${s.id}`);
            toast(`“${f.name}” and what's in it moved to Trash`, {
              label: "Undo",
              run: () => void api.post(`/trash/folder/${f.id}/restore`).then(() => reload(), fail),
            });
          } catch (e) {
            fail(e);
          }
        },
      },
    ];
  };

  const spaceItems = (s: Space): MenuItem[] => {
    const full = !s.personal && (s.role === "full" || me.role === "owner" || me.role === "admin");
    return [
      { label: "Open", icon: <FolderOpen size={14} />, run: () => go(`/w/${s.id}`) },
      { label: "Open in new tab", icon: <ExternalLink size={14} />, run: () => openTab(`/w/${s.id}`) },
      "sep",
      { label: "New file here…", icon: <FilePlus size={14} />, run: () => openNew({ workspaceId: s.id }), disabled: !s.member },
      { label: "New folder", icon: <FolderPlus size={14} />, run: () => newFolder({ workspaceId: s.id }), disabled: !s.member },
      "sep",
      {
        label: "Rename",
        icon: <Pencil size={14} />,
        disabled: !full,
        run: () =>
          dialogs.ask({ title: "Rename workspace", label: "Name", value: s.name, ok: "Rename", max: 80 }, async (name) => {
            await api.patch(`/workspaces/${s.id}`, { name });
            await reload();
            toast(`Renamed to “${name}”`);
          }),
      },
      { label: "Copy link", icon: <Link2 size={14} />, run: () => copy(`/w/${s.id}`, "Link copied. Only members can open it.") },
    ];
  };

  const navItems = (to: string): MenuItem[] => [
    { label: "Open", icon: <FolderOpen size={14} />, run: () => go(to) },
    { label: "Open in new tab", icon: <ExternalLink size={14} />, run: () => openTab(to) },
  ];

  return { fileItems, folderItems, spaceItems, navItems, newItems, newFolder, createFile, renameFile, moveFile, trashFile, duplicate, star };
}

export function placeLabel(spaces: Space[], p: Place) {
  return destinations(spaces).find((d) => d.ws === p.workspaceId && d.folder === (p.folderId ?? null))?.label ?? spaces.find((s) => s.id === p.workspaceId)?.name ?? "";
}
