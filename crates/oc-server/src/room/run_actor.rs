// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Agent runs on the room actor (docs/45 §4.3): starting and ending them, what the agent owns,
//! what everyone sees, and Undo all. The state is in [`super::super::runs`].

use std::collections::HashSet;

use super::super::ToolFn;
use super::super::runs::*;
use super::*;
use crate::ai::tools::ToolError;

impl Room {
    fn show_run(&mut self, key: &str) {
        let Some(run) = self.runs.by_key.get_mut(key) else {
            return;
        };
        run.sent = Instant::now();
        // An agent account leaves the page when its run ends, like a person closing the tab.
        let shown = !run.closed && (!run.info.account || run.status == Status::Writing);
        let state = shown.then(|| run.presence());
        self.server_presence(key, state);
    }

    /// Before an agent's change goes out: whose it is, so that browsers can type it out. Frames
    /// keep their order, and what people sent before goes first on its own.
    pub(super) async fn announce_run(&mut self) {
        let Some(key) = self.runs.writing.clone() else {
            return;
        };
        self.flush_wal().await;
        if let Some(run) = self.runs.by_key.get_mut(&key) {
            run.typing = true;
            self.show_run(&key);
        }
    }

    fn drop_run(&mut self, key: &str) {
        if let Some(run) = self.runs.by_key.remove(key) {
            self.ai_undo.remove(&run.origin);
            self.server_presence(key, None);
        }
    }

    /// Ends silent runs, renews the presence of the others and forgets old ones.
    pub(super) fn tick_runs(&mut self) {
        let keys: Vec<String> = self.runs.by_key.keys().cloned().collect();
        for key in keys {
            let run = self.runs.by_key.get_mut(&key).expect("listed");
            let quiet = run.last_call.elapsed();
            if run.status == Status::Writing && quiet >= IDLE {
                run.status = if run.remaining().is_empty() {
                    Status::Done
                } else {
                    Status::Lost
                };
                run.cursor = None;
                self.show_run(&key);
            } else if (run.closed && quiet >= IDLE)
                || (run.status != Status::Writing && quiet >= IDLE + UNDO_WINDOW)
            {
                self.drop_run(&key);
            } else if run.sent.elapsed() >= RENEW {
                self.show_run(&key);
            }
        }
    }

    /// The blocks of `key` that nobody changed since it wrote them.
    fn still_owned(&self, key: &str, doc: &Value) -> HashSet<String> {
        let Some(owned) = self.runs.owned.get(key).filter(|o| !o.is_empty()) else {
            return HashSet::new();
        };
        let mut blocks = Vec::new();
        with_ids(doc, &mut blocks);
        blocks
            .into_iter()
            .filter(|(id, n)| owned.get(*id).is_some_and(|f| *f == fingerprint(n)))
            .map(|(id, _)| id.to_string())
            .collect()
    }

    /// A tool step of an MCP client: finds or starts its run, tells the tool what the agent
    /// owns, then records what it wrote and shows it to everyone here.
    pub(super) async fn run_tool(
        &mut self,
        run: ToolFn,
        origin: &str,
        author: &str,
        call: RunCall,
    ) -> Result<Value, ToolError> {
        let key = format!("{origin}|{author}");
        let store_key = owner_key(origin, author);
        if matches!(call.step, Step::Read) {
            if let Some(r) = self.runs.by_key.get_mut(&key)
                && r.status == Status::Writing
            {
                r.last_call = Instant::now();
            }
            return self.tool(run, origin, author).await;
        }
        if let Some(r) = self.runs.by_key.get(&key)
            && r.status == Status::Stopped
            && r.last_call.elapsed() < IDLE
            && !matches!(call.step, Step::Finish(_))
        {
            return Err(ToolError::Stopped(
                "the person stopped you. Do not write any more; ask them what they want. If they \
                 ask you to go on, call run_finish once and then write again."
                    .into(),
            ));
        }
        if let Step::Finish(summary) = &call.step {
            return Ok(self.finish_run(&key, summary.clone()));
        }
        if !self.runs.owned.contains_key(&key) {
            let known = self.ctx.store.agent_blocks(&self.id, &store_key).await;
            let known = known.map_err(|e| ToolError::Unavailable(e.to_string()))?;
            self.runs.owned.insert(key.clone(), known);
        }
        let fresh = self
            .runs
            .by_key
            .get(&key)
            .is_none_or(|r| r.status != Status::Writing);
        if fresh {
            self.drop_run(&key);
            let id = ulid::Ulid::new().to_string().to_lowercase();
            let run_origin = format!("{origin}#{id}");
            self.ai_track(&run_origin);
            let now = Instant::now();
            self.runs.by_key.insert(
                key.clone(),
                Run {
                    id,
                    origin: run_origin,
                    info: call.info.clone(),
                    user_id: call.user_id.clone(),
                    user_name: call.user_name.clone(),
                    color: call.color.clone(),
                    sections: vec![],
                    status: Status::Writing,
                    summary: None,
                    wrote: vec![],
                    cursor: None,
                    typing: false,
                    last_call: now,
                    sent: now,
                    closed: false,
                },
            );
        }
        let run_origin = self.runs.by_key[&key].origin.clone();
        let owned = self.still_owned(&key, &oc_model::doc_to_json(&self.doc));
        let _ = call.view.set(RunView {
            origin: run_origin.clone(),
            client: call.info.client.clone(),
            owned: owned.clone(),
        });
        self.runs.writing = Some(key.clone());
        let done = self.tool(run, &run_origin, author).await;
        self.runs.writing = None;
        let announced = self
            .runs
            .by_key
            .get_mut(&key)
            .is_some_and(|r| std::mem::take(&mut r.typing));
        let mut answer = match done {
            Ok(a) => a,
            Err(e) => {
                // A call that changed nothing does not make a run.
                if fresh {
                    self.drop_run(&key);
                } else if announced {
                    self.show_run(&key);
                }
                return Err(e);
            }
        };
        self.record_run(&key, &store_key, &call.step, owned, &answer)
            .await;
        self.show_run(&key);
        if call.page {
            let r = &self.runs.by_key[&key];
            answer["runId"] = json!(r.id);
            if !r.sections.is_empty() {
                answer["remaining"] = json!(r.remaining());
            }
        }
        Ok(answer)
    }

    async fn record_run(
        &mut self,
        key: &str,
        store_key: &str,
        step: &Step,
        still: HashSet<String>,
        answer: &Value,
    ) {
        let mut ids: Vec<String> = answer["blockIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        ids.extend(answer["blockId"].as_str().map(str::to_string));
        let doc = oc_model::doc_to_json(&self.doc);
        let mut blocks = Vec::new();
        with_ids(&doc, &mut blocks);
        let nodes: HashMap<&str, &Value> = blocks.into_iter().collect();
        // A block owned before this call is owned after it: only this agent wrote in between.
        let mut owned: HashMap<String, String> = still
            .iter()
            .filter_map(|id| Some((id.clone(), fingerprint(nodes.get(id.as_str())?))))
            .collect();
        for id in &ids {
            let Some(n) = nodes.get(id.as_str()) else {
                continue;
            };
            let mut inner = Vec::new();
            with_ids(n, &mut inner);
            for (i, n) in inner {
                if owned.len() < MAX_OWNED {
                    owned.insert(i.to_string(), fingerprint(n));
                }
            }
        }
        let run = self.runs.by_key.get_mut(key).expect("run");
        run.last_call = Instant::now();
        match step {
            Step::Outline(sections) => {
                let new = answer["sections"].as_array().into_iter().flatten();
                run.sections = new
                    .zip(sections)
                    .map(|(a, (heading, intent))| Section {
                        id: a["sectionId"].as_str().unwrap_or_default().to_string(),
                        heading: heading.clone(),
                        intent: intent.clone(),
                        done: false,
                    })
                    .collect();
            }
            Step::Section(id) => {
                if let Some(s) = run.sections.iter_mut().find(|s| s.id == *id) {
                    s.done = true;
                }
            }
            _ => {}
        }
        // A suggestion writes no block: the agent stands at the text it is about.
        let about = answer["targetIds"]
            .as_array()
            .and_then(|a| a.last()?.as_str());
        if let Some(last) = ids.last().map(String::as_str).or(about) {
            run.cursor = Some(last.to_string());
        }
        for id in ids {
            if !run.wrote.contains(&id) {
                run.wrote.push(id);
            }
        }
        if self.runs.owned.get(key) != Some(&owned) {
            if let Err(e) = self
                .ctx
                .store
                .put_agent_blocks(&self.id, store_key, &owned)
                .await
            {
                // The agent's next change to its own text may land as a suggestion: safe.
                tracing::warn!(room = %self.id, error = %e, "storing agent ownership failed");
            }
            self.runs.owned.insert(key.to_string(), owned);
        }
    }

    fn finish_run(&mut self, key: &str, summary: Option<String>) -> Value {
        let Some(run) = self.runs.by_key.get_mut(key) else {
            return json!({"changed": {"blocks": 0}});
        };
        let out = json!({"runId": run.id, "changed": {"blocks": run.wrote.len()}});
        if run.status == Status::Stopped {
            // The agent has seen the stop; what it wrote stays.
            self.drop_run(key);
            return out;
        }
        run.status = Status::Done;
        run.summary = summary.map(|s| s.chars().take(200).collect());
        run.cursor = None;
        // Whatever is still empty will not be filled: no placeholder outlives the run.
        run.sections.retain(|s| s.done);
        run.last_call = Instant::now();
        self.show_run(key);
        out
    }

    /// Stop (any editor), Keep or Undo all (the person the agent works for).
    pub(super) async fn run_end(
        &mut self,
        run_id: &str,
        user: &str,
        op: RunOp,
    ) -> Result<Value, String> {
        let hit = self.runs.by_key.iter().find(|(_, r)| r.id == run_id);
        let Some((key, run)) = hit.map(|(k, r)| (k.clone(), r)) else {
            return Err("no such run".into());
        };
        if op != RunOp::Stop && run.user_id != user {
            return Err("only the person the agent works for may do this".into());
        }
        match op {
            RunOp::Stop => {
                let run = self.runs.by_key.get_mut(&key).expect("found");
                if run.status == Status::Writing {
                    run.status = Status::Stopped;
                    run.cursor = None;
                    run.last_call = Instant::now();
                    tracing::info!(room = %self.id, run = run_id, "agent run stopped");
                    self.show_run(&key);
                }
            }
            RunOp::Keep if run.status == Status::Writing => {}
            RunOp::Keep => self.close_run(&key),
            RunOp::Undo => self.undo_run(&key, user).await?,
        }
        Ok(json!({"ok": true}))
    }

    /// Takes back everything the run wrote, except blocks a person changed since: Yjs would
    /// delete a person's words together with the paragraph they typed them into.
    async fn undo_run(&mut self, key: &str, user: &str) -> Result<(), String> {
        let before = oc_model::doc_to_json(&self.doc);
        let still = self.still_owned(key, &before);
        let run = &self.runs.by_key[key];
        let (origin, writing) = (run.origin.clone(), run.status == Status::Writing);
        let top: Vec<Value> = before["content"].as_array().cloned().unwrap_or_default();
        let id_of = |n: &Value| n["attrs"]["blockId"].as_str().map(str::to_string);
        let touched: Vec<usize> = (0..top.len())
            .filter(|i| {
                id_of(&top[*i]).is_some_and(|id| run.wrote.contains(&id) && !still.contains(&id))
            })
            .collect();
        self.ai_undo(&origin).await?;
        for i in touched {
            let now = oc_model::doc_to_json(&self.doc);
            let here: HashSet<String> = now["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(id_of)
                .collect();
            if id_of(&top[i]).is_some_and(|id| here.contains(&id)) {
                continue;
            }
            let after = top[..i]
                .iter()
                .rev()
                .filter_map(id_of)
                .find(|id| here.contains(id));
            let blocks = Some(vec![top[i].clone()]);
            let op = match after {
                Some(block_id) => oc_model::patch::PatchOp::InsertAfter {
                    block_id,
                    markdown: None,
                    blocks,
                },
                None => oc_model::patch::PatchOp::Append {
                    markdown: None,
                    blocks,
                },
            };
            let new_id = &mut || format!("b_{}", ulid::Ulid::new().to_string().to_lowercase());
            let out = oc_model::patch::apply_patch(&self.doc, &[op], new_id);
            let out = out.map_err(|e| e.to_string())?;
            self.apply_server_update(out.update, "run-undo", user)
                .await
                .map_err(|_| "storage unavailable".to_string())?;
        }
        if writing {
            // Undone while it was still writing: that is a Stop too.
            let run = self.runs.by_key.get_mut(key).expect("run");
            run.status = Status::Stopped;
            run.last_call = Instant::now();
        }
        self.close_run(key);
        Ok(())
    }

    /// Takes the run off the page. A stopped one is remembered, so the agent stays refused.
    fn close_run(&mut self, key: &str) {
        match self.runs.by_key.get_mut(key) {
            Some(run) if run.status == Status::Stopped => {
                run.closed = true;
                self.show_run(key);
            }
            _ => self.drop_run(key),
        }
    }
}
