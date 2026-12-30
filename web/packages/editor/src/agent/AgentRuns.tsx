// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

// Your own AI at work on the page (docs/45 §4.6), built to the approved prototype
// (docs/prototypes/agent-pages, "Your AI, as you"). Lazy chunk: loads with the first run or
// suggestion. Agents with their own account show nothing here: they look like any person.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Editor } from "@tiptap/react";
import type { Role } from "@opencanvas/ui";
import type { Collab } from "../lib/session";
import { toast, useStore } from "../lib/store";
import { acceptNotice, acceptSuggestion, readSuggestions, rejectSuggestion, suggestionsRoot, type Suggestion } from "../assistant/suggestions";
import { agentKey, agentPlugin, type AgentDeco } from "./deco";
import { pickBar, readRuns, type AgentRun } from "./model";
import { typingRuns } from "./state";
import "../assistant/assistant.css";
import "./agent.css";

export interface AgentRunsProps {
  editor: Editor;
  collab: Pick<Collab, "doc" | "awareness" | "sendControl">;
  meId: string;
  role: Role;
  compact: boolean;
  /** Draw the suggestions too: off while the assistant does it. */
  suggestions: boolean;
}

export default function AgentRuns({ editor, collab, meId, role, compact, suggestions }: AgentRunsProps) {
  const { doc, awareness } = collab;
  const [runs, setRuns] = useState<AgentRun[]>(() => readRuns(awareness.getStates()));
  const [suggs, setSuggs] = useState<Suggestion[]>(() => readSuggestions(doc));
  const [follow, setFollow] = useState(false);
  const canEdit = role === "edit";

  useEffect(() => {
    const f = () =>
      setRuns((old) => {
        const next = readRuns(awareness.getStates());
        return JSON.stringify(next) === JSON.stringify(old) ? old : next;
      });
    awareness.on("change", f);
    f();
    return () => awareness.off("change", f);
  }, [awareness]);
  useEffect(() => {
    const root = suggestionsRoot(doc);
    const f = () => setSuggs(readSuggestions(doc));
    root.observeDeep(f);
    f();
    return () => root.unobserveDeep(f);
  }, [doc]);

  const accept = useCallback(
    (ids: string[]) => {
      if (!canEdit) return;
      const todo = readSuggestions(doc).filter((s) => ids.includes(s.id) && s.status === "pending");
      const notice = acceptNotice(todo.map((s) => acceptSuggestion(editor, doc, s)));
      if (notice) toast(notice);
    },
    [canEdit, doc, editor],
  );
  const reject = useCallback((ids: string[]) => canEdit && ids.forEach((id) => rejectSuggestion(doc, id)), [canEdit, doc]);

  const model: AgentDeco = {
    runs,
    suggestions: suggestions ? suggs : [],
    canAccept: canEdit,
    onAccept: (id) => accept([id]),
    onReject: (id) => reject([id]),
  };
  const modelRef = useRef(model);
  modelRef.current = model;
  useEffect(() => {
    editor.registerPlugin(agentPlugin(modelRef.current));
    return () => {
      if (!editor.isDestroyed) editor.unregisterPlugin(agentKey);
    };
  }, [editor]);
  const key = JSON.stringify([runs, canEdit, model.suggestions.map((s) => [s.id, s.status])]);
  useEffect(() => {
    if (!editor.isDestroyed) editor.view.dispatch(editor.state.tr.setMeta(agentKey, modelRef.current).setMeta("addToHistory", false));
  }, [editor, key]);

  // Its last words may still be appearing after the app is done: it is writing until they are there.
  const typing = useStore(typingRuns);
  const bar = pickBar(runs.map((r) => (r.status === "done" && typing.includes(r.id) ? { ...r, status: "writing" } : r)), suggs, meId);
  const writing = bar?.kind === "writing" ? bar.run : null;
  useEffect(() => {
    if (!writing) return setFollow(false);
    if (!follow) return;
    const see = () => {
      const el = editor.view.dom.querySelector(".ag-caret, .ag-at");
      const y = el?.getBoundingClientRect().top;
      // Near the middle is in view: the page does not move with every line.
      if (el && y != null && (y < innerHeight * 0.2 || y > innerHeight * 0.7))
        el.scrollIntoView({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth", block: "center" });
    };
    see();
    const t = window.setInterval(see, 500);
    return () => window.clearInterval(t);
  }, [follow, !writing, editor]); // eslint-disable-line react-hooks/exhaustive-deps

  const send = (t: "run-stop" | "run-keep" | "run-undo", run: AgentRun) => collab.sendControl({ t, runId: run.id });
  const phone = compact ? " phone" : "";
  return (
    <>
      {bar?.kind === "writing" ? (
        <div className={"ai-ui ai-pill" + phone} role="group" aria-label="Your AI app">
          <span className="ag-dot" aria-hidden="true" />
          <span className="ai-ptext">{bar.text}</span>
          <button className="ai-b" aria-pressed={follow} title={`Keep ${bar.run.client}’s work in view`} onClick={() => setFollow((f) => !f)}>
            {follow ? "Following" : "Follow"}
          </button>
          {canEdit ? (
            <button className="ai-b out" onClick={() => send("run-stop", bar.run)}>
              Stop
            </button>
          ) : null}
        </div>
      ) : bar?.kind === "ended" ? (
        <div className={"ai-ui ai-review" + phone} role="region" aria-label="What your AI app wrote">
          <span className="ai-rt">
            <strong>{bar.text}</strong>
            {bar.run.summary && !compact ? <span className="ai-rsub"> · {bar.run.summary}</span> : null}
          </span>
          {canEdit && bar.run.blocks > 0 ? (
            <button className="ai-b" onClick={() => send("run-undo", bar.run)}>
              Undo all
            </button>
          ) : null}
          {canEdit ? (
            <button className={"ai-b " + (bar.run.status === "done" ? "ai" : "out")} onClick={() => send("run-keep", bar.run)}>
              Keep
            </button>
          ) : null}
        </div>
      ) : bar?.kind === "review" && canEdit ? (
        <div className={"ai-ui ai-review" + phone} role="region" aria-label="Suggestions to review">
          <span className="ai-rt">
            <strong>{bar.text}</strong>
          </span>
          <button className="ai-b" onClick={() => reject(bar.group.ids)}>
            Reject all
          </button>
          <button className="ai-b ai" onClick={() => accept(bar.group.ids)}>
            Accept all
          </button>
        </div>
      ) : null}
      <span className="ai-sr" aria-live="polite">
        {bar?.text ?? ""}
      </span>
    </>
  );
}
