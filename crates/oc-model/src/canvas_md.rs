// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Canvas Markdown (ADR-089, ADR-092, docs/45 §4.5): one Markdown dialect that can carry every
//! block and mark there and back. Ordinary Markdown where it has a word for the thing, GitHub
//! alerts for callouts, `<details>` for toggles, and a fenced `canvas:<type>` block with the
//! stored attributes as JSON for the rest.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::export::{attr, attr_str, children, safe_target};
use crate::import::{block, inline_markdown, table_json};

/// Deepest nesting of lists, quotes, toggles and columns that is read; deeper text stays text.
const MAX_DEPTH: usize = 12;
/// Blocks a `canvas:<type>` fence may make from attributes alone.
const ATOMS: &[&str] = &[
    "image",
    "bookmark",
    "embed",
    "fileAttachment",
    "chart",
    "database",
    "board",
    "spreadsheet",
    "liveBlock",
    "blockRef",
    "extBlock",
];
/// GitHub's alert names and the callout each one is.
const ALERTS: &[(&str, &str, &str)] = &[
    ("NOTE", "blue", "info"),
    ("TIP", "green", "lightbulb"),
    ("IMPORTANT", "purple", "star"),
    ("WARNING", "amber", "triangle-alert"),
    ("CAUTION", "red", "triangle-alert"),
];

// ------------------------------------------------------------------ reading

/// Markdown as Tiptap blocks.
pub fn parse(src: &str) -> Vec<Value> {
    parse_lines(&src.lines().collect::<Vec<_>>(), 0)
}

fn indent_of(l: &str) -> usize {
    l.chars()
        .take_while(|c| c.is_whitespace())
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

/// `l` without its first `n` columns of white space.
fn dedent(l: &str, n: usize) -> &str {
    let mut left = n;
    let mut at = 0;
    for (i, c) in l.char_indices() {
        if left == 0 || !c.is_whitespace() {
            break;
        }
        left = left.saturating_sub(if c == '\t' { 4 } else { 1 });
        at = i + c.len_utf8();
    }
    &l[at..]
}

/// The number of backticks a fence line opens with, and the rest of the line.
fn fence(t: &str) -> Option<(usize, &str)> {
    let n = t.chars().take_while(|c| *c == '`').count();
    (n >= 3 && !t[n..].contains('`')).then(|| (n, t[n..].trim()))
}

fn closes(l: &str, n: usize) -> bool {
    let t = l.trim();
    t.len() >= n && t.chars().all(|c| c == '`')
}

struct Item<'a> {
    list: &'static str,
    checked: Option<bool>,
    start: Option<i64>,
    /// Columns the item's own blocks are indented by.
    width: usize,
    text: &'a str,
}

fn bullet(text: &str) -> Item<'_> {
    Item {
        list: "bulletList",
        checked: None,
        start: None,
        width: 2,
        text,
    }
}

fn item(t: &str) -> Option<Item<'_>> {
    if t == "-" {
        return Some(bullet(""));
    }
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| t.strip_prefix(m)) {
        for (mark, on) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
            if let Some(text) = rest.strip_prefix(mark)
                && (text.is_empty() || text.starts_with(' '))
            {
                return Some(Item {
                    list: "taskList",
                    checked: Some(on),
                    ..bullet(text.trim_start())
                });
            }
        }
        return Some(bullet(rest.trim_start()));
    }
    let n = t.chars().take_while(char::is_ascii_digit).count();
    let rest = t.get(n..).filter(|_| (1..=9).contains(&n))?;
    let text = rest
        .strip_prefix(". ")
        .or_else(|| (rest == ".").then_some(""))?;
    Some(Item {
        list: "orderedList",
        start: t[..n].parse().ok(),
        width: n + 2,
        ..bullet(text.trim_start())
    })
}

/// A paragraph's lines as one string: `\n` where a line ends in `\` or two spaces.
fn join(para: &[&str]) -> String {
    let mut out = String::new();
    for (i, raw) in para.iter().enumerate() {
        let l = raw.trim_start();
        if i + 1 == para.len() {
            out.push_str(l.trim_end());
        } else if l.trim_end().ends_with('\\') && !l.trim_end().ends_with("\\\\") {
            out.push_str(l.trim_end().trim_end_matches('\\').trim_end());
            out.push('\n');
        } else {
            out.push_str(l.trim_end());
            out.push(if l.ends_with("  ") { '\n' } else { ' ' });
        }
    }
    out
}

fn parse_lines(lines: &[&str], depth: usize) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut para: Vec<&str> = Vec::new();
    fn flush(para: &mut Vec<&str>, out: &mut Vec<Value>) {
        if !para.is_empty() {
            out.push(block("paragraph", &join(para)));
            para.clear();
        }
    }
    if depth > MAX_DEPTH {
        let text: Vec<&str> = lines
            .iter()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();
        return text.iter().map(|l| block("paragraph", l)).collect();
    }
    let ends = details_ends(lines);
    let mut i = 0;
    while i < lines.len() {
        let raw = lines[i];
        let t = raw.trim();
        if t.is_empty() || (t.starts_with("<!-- block:") && t.ends_with("-->")) {
            flush(&mut para, &mut out);
            i += 1;
        } else if let Some((n, info)) = fence(t) {
            flush(&mut para, &mut out);
            let pad = indent_of(raw);
            let end = (i + 1..lines.len())
                .find(|k| closes(lines[*k], n))
                .unwrap_or(lines.len());
            let body: Vec<&str> = lines[i + 1..end].iter().map(|l| dedent(l, pad)).collect();
            out.push(fenced(info, &body, depth));
            i = end + 1;
        } else if t.starts_with('|')
            && lines
                .get(i + 1)
                .is_some_and(|n| crate::import::is_table_rule(n))
        {
            flush(&mut para, &mut out);
            let header = crate::import::table_cells(t);
            let end = (i + 2..lines.len())
                .find(|k| !lines[*k].trim_start().starts_with('|'))
                .unwrap_or(lines.len());
            let rows: Vec<_> = lines[i + 2..end]
                .iter()
                .map(|l| crate::import::table_cells(l))
                .collect();
            out.push(table_json(&header, &rows));
            i = end;
        } else if let Some((level, rest)) = crate::import::heading(t) {
            flush(&mut para, &mut out);
            let mut v = block("heading", rest);
            v["attrs"] = json!({"level": level});
            out.push(v);
            i += 1;
        } else if t == "---" || t == "***" || t == "___" {
            flush(&mut para, &mut out);
            out.push(json!({"type": "horizontalRule"}));
            i += 1;
        } else if t.starts_with('>') {
            flush(&mut para, &mut out);
            let end = (i..lines.len())
                .find(|k| !lines[*k].trim_start().starts_with('>'))
                .unwrap_or(lines.len());
            let body: Vec<&str> = lines[i..end]
                .iter()
                .map(|l| {
                    let l = &l.trim_start()[1..];
                    l.strip_prefix(' ').unwrap_or(l)
                })
                .collect();
            out.push(quote(&body, depth));
            i = end;
        } else if let Some((node, next)) = ends.get(&i).and_then(|e| details(lines, i, *e, depth)) {
            flush(&mut para, &mut out);
            out.push(node);
            i = next;
        } else if let Some(first) = item(t) {
            flush(&mut para, &mut out);
            i = list(lines, i, first, depth, &mut out);
        } else if let Some(img) = image(t) {
            flush(&mut para, &mut out);
            out.push(img);
            i += 1;
        } else {
            para.push(raw);
            i += 1;
        }
    }
    flush(&mut para, &mut out);
    out
}

/// One list from line `i`; returns the line after it.
fn list(
    lines: &[&str],
    mut i: usize,
    first: Item<'_>,
    depth: usize,
    out: &mut Vec<Value>,
) -> usize {
    let base = indent_of(lines[i]);
    let (tag, start) = (first.list, first.start);
    let part = if tag == "taskList" {
        "taskItem"
    } else {
        "listItem"
    };
    let mut items = Vec::new();
    while i < lines.len() {
        // A blank line ends the list unless its next line is another item of it.
        let at = (i..lines.len()).find(|k| !lines[*k].trim().is_empty());
        let Some(at) = at.filter(|_| indent_of(lines[at.unwrap_or(i)]) <= base + 1) else {
            break;
        };
        let Some(it) = item(lines[at].trim()).filter(|x| x.list == tag) else {
            break;
        };
        if indent_of(lines[at]) + 1 < base {
            break;
        }
        let mut body: Vec<&str> = vec![it.text];
        let mut k = at + 1;
        let mut end = k;
        while k < lines.len() {
            if lines[k].trim().is_empty() {
                k += 1;
                continue;
            }
            if indent_of(lines[k]) < base + 2 {
                break;
            }
            k += 1;
            end = k;
        }
        body.extend(
            lines[at + 1..end]
                .iter()
                .map(|l| dedent(l, base + it.width)),
        );
        let mut content = parse_lines(&body, depth + 1);
        if content.first().is_none_or(|n| n["type"] != "paragraph") {
            content.insert(0, json!({"type": "paragraph"}));
        }
        let mut node = json!({"type": part, "content": content});
        if let Some(c) = it.checked {
            node["attrs"] = json!({"checked": c});
        }
        items.push(node);
        i = end;
    }
    let mut node = json!({"type": tag, "content": items});
    if let Some(n) = start.filter(|n| *n != 1) {
        node["attrs"] = json!({"start": n});
    }
    out.push(node);
    i
}

fn quote(body: &[&str], depth: usize) -> Value {
    let head = body.first().map(|l| l.trim()).unwrap_or_default();
    if let Some((name, rest)) = head.strip_prefix("[!").and_then(|h| h.split_once(']')) {
        let mut words = name.split_whitespace();
        let kind = words.next().unwrap_or_default().to_ascii_uppercase();
        if let Some((_, tone, icon)) = ALERTS.iter().find(|a| a.0 == kind) {
            let mut attrs = json!({"tone": tone, "icon": icon});
            for (k, v) in words.filter_map(|w| w.split_once('=')) {
                if k == "tone" || k == "icon" {
                    attrs[k] = json!(v);
                }
            }
            let mut lines = vec![rest.trim()];
            lines.extend(&body[1..]);
            // A callout holds paragraphs only: anything else in it becomes its text.
            let mut content = Vec::new();
            for b in parse_lines(&lines, depth + 1) {
                paragraphs(&b, &mut content);
            }
            if content.is_empty() {
                content.push(json!({"type": "paragraph"}));
            }
            return json!({"type": "callout", "attrs": attrs, "content": content});
        }
    }
    // Each quoted line is a line of its own, as it was typed.
    let mut content = Vec::new();
    let mut run: Vec<&str> = Vec::new();
    let plain = body.iter().all(|l| {
        let t = l.trim();
        !t.starts_with(['>', '|', '#', '`', '<', '!']) && item(t).is_none()
    });
    if plain {
        for l in body.iter().chain([&""]) {
            if l.trim().is_empty() {
                if !run.is_empty() {
                    content.push(block("paragraph", &join(&run)));
                    run.clear();
                }
            } else {
                run.push(l);
                if !l.ends_with("  ") && !l.ends_with('\\') {
                    content.push(block("paragraph", &join(&run)));
                    run.clear();
                }
            }
        }
    } else {
        content = parse_lines(body, depth + 1);
    }
    if content.is_empty() {
        content.push(json!({"type": "paragraph"}));
    }
    json!({"type": "blockquote", "content": content})
}

fn paragraphs(b: &Value, out: &mut Vec<Value>) {
    if b["type"] == "paragraph" {
        out.push(b.clone());
    } else if children(b).first().is_some_and(|c| c["type"] == "text") {
        out.push(json!({"type": "paragraph", "content": b["content"]}));
    } else {
        children(b).iter().for_each(|c| paragraphs(c, out));
    }
}

/// The `</details>` line of each `<details` line, code blocks left out. One pass, so a file of
/// tags that never close costs no more than any other.
fn details_ends(lines: &[&str]) -> HashMap<usize, usize> {
    let (mut open, mut code, mut ends) = (Vec::new(), None, HashMap::new());
    for (k, l) in lines.iter().enumerate() {
        let t = l.trim();
        match (code, fence(t)) {
            (Some(n), _) if closes(t, n) => code = None,
            (None, Some((n, _))) => code = Some(n),
            (None, None) if t.starts_with("<details") => open.push(k),
            (None, None) if t == "</details>" => {
                if let Some(at) = open.pop() {
                    ends.insert(at, k);
                }
            }
            _ => {}
        }
    }
    ends
}

/// `<details open><summary>…</summary>` to its `</details>`; returns the line after it.
fn details(lines: &[&str], at: usize, end: usize, depth: usize) -> Option<(Value, usize)> {
    let t = lines[at].trim();
    let (tag, mut rest) = t.strip_prefix("<details")?.split_once('>')?;
    let mut from = at + 1;
    if rest.trim().is_empty() {
        rest = lines.get(from)?.trim();
        from += 1;
    }
    let (summary, tail) = rest
        .trim()
        .strip_prefix("<summary>")?
        .split_once("</summary>")?;
    let mut body = vec![tail];
    body.extend(&lines[from.min(end)..end]);
    let mut content = parse_lines(&body, depth + 1);
    if content.is_empty() {
        content.push(json!({"type": "paragraph"}));
    }
    let mut head = block("paragraph", summary.trim());
    head["type"] = json!("toggleSummary");
    let node = json!({"type": "toggle", "attrs": {"open": tag.contains("open")}, "content": [
        head, {"type": "toggleContent", "content": content}]});
    Some((node, end + 1))
}

fn image(t: &str) -> Option<Value> {
    let (alt, rest) = t.strip_prefix("![")?.strip_suffix(')')?.split_once("](")?;
    let (src, caption) = match rest
        .trim()
        .strip_suffix('"')
        .and_then(|r| r.split_once(" \""))
    {
        Some((s, c)) => (s.trim(), c),
        None => (rest.trim(), ""),
    };
    if !safe_target(src) {
        return (!alt.is_empty()).then(|| block("paragraph", alt));
    }
    let plain = |s: &str| crate::export::plain_text(&block("paragraph", s));
    let mut attrs = json!({"src": src, "alt": plain(alt)});
    if !caption.is_empty() {
        attrs["caption"] = json!(plain(caption));
    }
    Some(json!({"type": "image", "attrs": attrs}))
}

fn code_block(language: &str, body: &[&str]) -> Value {
    let text = body.join("\n");
    let lang = if language.is_empty() {
        Value::Null
    } else {
        json!(language)
    };
    let mut v = json!({"type": "codeBlock", "attrs": {"language": lang}});
    if !text.is_empty() {
        v["content"] = json!([{"type": "text", "text": text}]);
    }
    v
}

/// A fenced block. One that says `canvas:` and cannot be read is kept as code, as written.
fn fenced(info: &str, body: &[&str], depth: usize) -> Value {
    let special = || {
        let (kind, arg) = match info.strip_prefix("canvas:")?.split_once(' ') {
            Some((k, a)) => (k, a.trim()),
            None => (info.strip_prefix("canvas:")?, ""),
        };
        if kind == "columns" {
            return Some(columns(arg, body, depth));
        }
        let v: Value = serde_json::from_str(&body.join("\n")).ok()?;
        if kind == "block" {
            return (v["type"].is_string() && urls_ok(&v)).then_some(v);
        }
        let node = json!({"type": kind, "attrs": v});
        (ATOMS.contains(&kind) && node["attrs"].is_object() && urls_ok(&node)).then_some(node)
    };
    special().unwrap_or_else(|| code_block(info, body))
}

/// No script link anywhere in a node given as JSON (SEC-16).
fn urls_ok(n: &Value) -> bool {
    let bad = |v: &Value| v.as_str().is_some_and(|u| !u.is_empty() && !safe_target(u));
    let marks = n["marks"].as_array().into_iter().flatten();
    !["src", "url"].iter().any(|k| bad(attr(n, k)))
        && !marks.into_iter().any(|m| bad(attr(m, "href")))
        && children(n).iter().all(urls_ok)
}

fn columns(widths: &str, body: &[&str], depth: usize) -> Value {
    let mut cols: Vec<(Option<&str>, Vec<&str>)> = Vec::new();
    let mut code = None;
    for l in body {
        let t = l.trim();
        match (code, fence(t)) {
            (Some(n), _) if closes(t, n) => code = None,
            (None, Some((n, _))) => code = Some(n),
            _ => {}
        }
        let mark = t.strip_prefix("+++").filter(|_| code.is_none());
        if let Some(title) = mark {
            cols.push((Some(title.trim()).filter(|t| !t.is_empty()), vec![]));
        } else if let Some(c) = cols.last_mut() {
            c.1.push(l);
        } else if !t.is_empty() {
            cols.push((None, vec![l]));
        }
    }
    let content: Vec<Value> = cols
        .iter()
        .map(|(title, lines)| {
            let mut c = parse_lines(lines, depth + 1);
            if c.is_empty() {
                c.push(json!({"type": "paragraph"}));
            }
            let mut v = json!({"type": "column", "content": c});
            if let Some(t) = title {
                v["attrs"] = json!({"title": t});
            }
            v
        })
        .collect();
    if content.is_empty() {
        return code_block("canvas:columns", body);
    }
    let mut v = json!({"type": "columns", "content": content});
    if !widths.is_empty() {
        v["attrs"] = json!({"widths": widths});
    }
    v
}

/// `[label](canvas:…)`: a mention, a date, a link to a canvas, or a mark for the label.
pub(crate) enum Special {
    Node(Value),
    Mark(Value),
}

pub(crate) fn special_link(target: &str, label: &str) -> Option<Special> {
    let (kind, id) = target.strip_prefix("canvas:")?.split_once('/')?;
    let label = crate::export::plain_text(&json!({"type": "paragraph",
        "content": inline_markdown(label)}));
    Some(match kind {
        "user" if !id.is_empty() => Special::Node(json!({"type": "mention", "attrs": {
            "id": unquote(id), "label": label.trim_start_matches('@')}})),
        "date" => Special::Node(
            json!({"type": "dateMention", "attrs": {"date": crate::export::iso_date(id)?}}),
        ),
        "file" if !id.is_empty() => {
            let (rest, row) = id.split_once("?row=").unwrap_or((id, ""));
            let (file, block) = rest.split_once('#').unwrap_or((rest, ""));
            let mut a = json!({"fileId": unquote(file), "label": label});
            for (k, v) in [("targetBlockId", block), ("rowId", row)] {
                if !v.is_empty() {
                    a[k] = json!(unquote(v));
                }
            }
            Special::Node(json!({"type": "canvasLink", "attrs": a}))
        }
        "color" => Special::Mark(json!({"type": "textColor", "attrs": {"color": unquote(id)}})),
        "highlight" => Special::Mark(json!({"type": "highlight", "attrs": {"color": unquote(id)}})),
        _ => return None,
    })
}

fn quoted(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn unquote(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten();
        if let Some(x) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            out.push(x);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ------------------------------------------------------------------ writing

/// Blocks as Canvas Markdown. [`parse`] reads it back to the same blocks (empty paragraphs and
/// comment anchors aside). `note` may put a line above each top-level block.
pub fn write(nodes: &[Value], note: &dyn Fn(&Value) -> Option<String>) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut last = &Value::Null;
    for n in nodes {
        let md = write_block(n);
        let twice = *last == n["type"] && last.as_str().is_some_and(|t| t.ends_with("List"));
        last = &n["type"];
        match note(n) {
            Some(l) if md.is_empty() => out.push(l),
            Some(l) => out.push(format!("{l}\n{md}")),
            None if md.is_empty() => {}
            None => {
                // Two lists of one kind in a row would read as one.
                if twice {
                    out.push("<!-- block:- -->".into());
                }
                out.push(md);
            }
        }
    }
    out.join("\n\n")
}

fn write_all(nodes: &[Value]) -> String {
    write(nodes, &|_| None)
}

/// Stored attributes worth saying: no ids of this block, nulls, or empty strings.
fn said(n: &Value) -> Map<String, Value> {
    let a = n["attrs"].as_object().cloned().unwrap_or_default();
    a.into_iter()
        .filter(|(k, v)| {
            !["blockId", "upload"].contains(&k.as_str()) && !v.is_null() && v != &json!("")
        })
        .collect()
}

fn as_json(kind: &str, v: &Value) -> String {
    let body = serde_json::to_string(v).unwrap_or_default();
    fence_around(&format!("canvas:{kind}"), &body)
}

fn fence_around(info: &str, body: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in body.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let f = "`".repeat((longest + 1).max(3));
    format!("{f}{info}\n{body}\n{f}")
}

/// The block as it is stored, for what Markdown has no words for.
fn whole(n: &Value) -> String {
    fn bare(n: &Value) -> Value {
        let mut v = n.clone();
        let Some(o) = v.as_object_mut() else { return v };
        if let Some(a) = o.get_mut("attrs").and_then(Value::as_object_mut) {
            a.retain(|k, x| k != "blockId" && !x.is_null());
        }
        if let Some(c) = o.get_mut("content").and_then(Value::as_array_mut) {
            *c = c.iter().map(bare).collect();
        }
        o.retain(|_, x| !x.is_null() && x != &json!({}));
        v
    }
    as_json("block", &bare(n))
}

fn prefixed(text: &str, first: &str, pad: &str) -> String {
    text.lines()
        .enumerate()
        .map(|(i, l)| match (i, l.is_empty()) {
            (0, _) => format!("{first}{l}"),
            (_, true) => pad.trim_end().to_string(),
            _ => format!("{pad}{l}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn write_block(n: &Value) -> String {
    let ty = n["type"].as_str().unwrap_or_default();
    let extra = said(n);
    let only = |keys: &[&str]| extra.keys().all(|k| keys.contains(&k.as_str()));
    match ty {
        "paragraph" if extra.is_empty() => line_safe(&inline(children(n))),
        "heading" if only(&["level"]) => {
            let level = attr(n, "level").as_u64().unwrap_or(1).clamp(1, 3) as usize;
            let text = inline(children(n)).replace("\\\n", "<br>");
            format!("{} {text}", "#".repeat(level))
        }
        "bulletList" | "orderedList" | "taskList" if only(&["start"]) => {
            let from = attr(n, "start").as_i64().unwrap_or(1);
            let items = children(n).iter().enumerate().map(|(i, it)| {
                let mark = match ty {
                    "orderedList" => format!("{}. ", from + i as i64),
                    "taskList" if attr(it, "checked") == true => "- [x] ".into(),
                    "taskList" => "- [ ] ".into(),
                    _ => "- ".into(),
                };
                let pad = " ".repeat(if ty == "orderedList" { mark.len() } else { 2 });
                let (head, rest) = match children(it).split_first() {
                    Some((p, rest)) if p["type"] == "paragraph" => (write_block(p), rest),
                    _ => (String::new(), children(it)),
                };
                let mut out = prefixed(&head, &mark, &pad);
                if head.is_empty() {
                    out = mark.trim_end().to_string();
                }
                for b in rest {
                    let md = write_block(b);
                    let gap = if b["type"].as_str().is_some_and(|t| t.ends_with("List")) {
                        "\n"
                    } else {
                        "\n\n"
                    };
                    out.push_str(gap);
                    out.push_str(&prefixed(&md, &pad, &pad));
                }
                out
            });
            items.collect::<Vec<_>>().join("\n")
        }
        "blockquote" if extra.is_empty() => prefixed(&write_all(children(n)), "> ", "> "),
        "callout" => {
            let (tone, icon) = (attr_str(n, "tone"), attr_str(n, "icon"));
            let head = match ALERTS.iter().find(|a| a.1 == tone && a.2 == icon) {
                Some(a) => format!("[!{}]", a.0),
                None if tone.contains(char::is_whitespace)
                    || icon.contains(char::is_whitespace) =>
                {
                    return whole(n);
                }
                None => format!("[!NOTE tone={tone} icon={icon}]"),
            };
            prefixed(&format!("{head}\n{}", write_all(children(n))), "> ", "> ")
        }
        "codeBlock" if only(&["language"]) && !attr_str(n, "language").starts_with("canvas:") => {
            fence_around(attr_str(n, "language"), &crate::export::plain_text(n))
        }
        "horizontalRule" => "---".into(),
        "image"
            if only(&["src", "alt", "caption"])
                && !attr_str(n, "src").contains([' ', ')', '"']) =>
        {
            let cap = match attr_str(n, "caption") {
                "" => String::new(),
                c if c.contains(['"', '\n']) => return as_json(ty, &Value::Object(extra)),
                c => format!(" \"{}\"", escape(c)),
            };
            format!(
                "![{}]({}{cap})",
                escape(attr_str(n, "alt")),
                attr_str(n, "src")
            )
        }
        "table" => table(n).unwrap_or_else(|| whole(n)),
        "toggle" if only(&["open"]) => {
            let part = |t: &str| children(n).iter().find(|c| c["type"] == t).map(children);
            let head = inline(part("toggleSummary").unwrap_or_default()).replace("\\\n", "<br>");
            let body = write_all(part("toggleContent").unwrap_or_default());
            let open = if attr(n, "open") == true { " open" } else { "" };
            format!("<details{open}><summary>{head}</summary>\n\n{body}\n\n</details>")
        }
        "columns" if only(&["widths"]) => {
            let cols: Vec<String> = children(n)
                .iter()
                .map(|c| {
                    let head = format!("+++ {}", attr_str(c, "title"));
                    format!("{}\n{}", head.trim_end(), write_all(children(c)))
                })
                .collect();
            let info = format!("canvas:columns {}", attr_str(n, "widths"));
            fence_around(info.trim_end(), &cols.join("\n"))
        }
        t if ATOMS.contains(&t) && children(n).is_empty() && n["data"].is_null() => {
            as_json(t, &Value::Object(extra))
        }
        _ => whole(n),
    }
}

/// A plain table; `None` when a cell is merged, sized or holds more than one line of text.
fn table(n: &Value) -> Option<String> {
    let mut lines = Vec::new();
    for (r, row) in children(n).iter().enumerate() {
        let want = if r == 0 { "tableHeader" } else { "tableCell" };
        let mut cells = Vec::new();
        for c in children(row) {
            let a = said(c);
            let plain = a.iter().all(|(k, v)| k.ends_with("span") && v == 1);
            let [p] = children(c) else { return None };
            if c["type"] != want || !plain || p["type"] != "paragraph" {
                return None;
            }
            let text = inline(children(p)).replace("\\\n", "<br>");
            cells.push(text.replace('|', "\\|"));
        }
        lines.push(format!("| {} |", cells.join(" | ")));
        if r == 0 {
            lines.push(format!("|{}", " --- |".repeat(cells.len())));
        }
    }
    let wide = |r: &Value| children(r).len();
    let same = children(n).windows(2).all(|w| wide(&w[0]) == wide(&w[1]));
    (same && !lines.is_empty()).then(|| lines.join("\n"))
}

/// Text whose lines cannot be taken for a list, a heading, a fence…
fn line_safe(md: &str) -> String {
    md.lines()
        .map(|l| {
            let digits = l.chars().take_while(char::is_ascii_digit).count();
            if digits > 0 && l[digits..].starts_with('.') {
                return format!("{}\\{}", &l[..digits], &l[digits..]);
            }
            let first = l.starts_with(['#', '>', '|', '-', '+']);
            if first {
                format!("\\{l}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn escape(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let c: Vec<char> = t.chars().collect();
    for (i, ch) in c.iter().enumerate() {
        let near = |k: Option<&char>| k.is_some_and(|x| x.is_alphanumeric());
        let inside = i > 0 && near(c.get(i - 1)) && near(c.get(i + 1));
        let yes = match ch {
            '\\' | '`' | '*' | '[' | ']' | '<' => true,
            '_' => !inside,
            '~' => c.get(i + 1) == Some(&'~') || (i > 0 && c[i - 1] == '~'),
            _ => false,
        };
        if yes {
            out.push('\\');
        }
        out.push(*ch);
    }
    out
}

const ORDER: &[&str] = &[
    "link",
    "textColor",
    "highlight",
    "underline",
    "bold",
    "italic",
    "strike",
    "code",
];

fn mark<'a>(n: &'a Value, ty: &str) -> Option<&'a Value> {
    n["marks"].as_array()?.iter().find(|m| m["type"] == ty)
}

fn inline(nodes: &[Value]) -> String {
    let mut out = String::new();
    inline_from(nodes, 0, &mut out);
    out
}

fn inline_from(nodes: &[Value], level: usize, out: &mut String) {
    let Some(ty) = ORDER.get(level) else {
        for n in nodes {
            match n["type"].as_str().unwrap_or_default() {
                "text" => out.push_str(&escape(n["text"].as_str().unwrap_or_default())),
                "hardBreak" => out.push_str("\\\n"),
                "mention" => out.push_str(&format!(
                    "[@{}](canvas:user/{})",
                    escape(attr_str(n, "label")),
                    quoted(attr_str(n, "id"))
                )),
                "dateMention" => out.push_str(&format!(
                    "[{}](canvas:date/{})",
                    crate::export::date_text(attr_str(n, "date")),
                    attr_str(n, "date")
                )),
                "canvasLink" => {
                    let tail = |k: &str, p: &str| match attr_str(n, k) {
                        "" => String::new(),
                        v => format!("{p}{}", quoted(v)),
                    };
                    out.push_str(&format!(
                        "[{}](canvas:file/{}{}{})",
                        escape(attr_str(n, "label")),
                        quoted(attr_str(n, "fileId")),
                        tail("targetBlockId", "#"),
                        tail("rowId", "?row=")
                    ));
                }
                _ => inline_from(children(n), 0, out),
            }
        }
        return;
    };
    let mut i = 0;
    while i < nodes.len() {
        let here = mark(&nodes[i], ty);
        let end = (i..nodes.len())
            .find(|k| mark(&nodes[*k], ty) != here)
            .unwrap_or(nodes.len());
        let run = &nodes[i..end];
        i = end;
        let Some(m) = here else {
            inline_from(run, level + 1, out);
            continue;
        };
        let mut body = String::new();
        if *ty == "code" {
            body = run.iter().map(crate::export::plain_text).collect();
            let ok = !body.contains('`') && !body.is_empty();
            out.push_str(&if ok {
                format!("`{body}`")
            } else {
                escape(&body)
            });
            continue;
        }
        inline_from(run, level + 1, &mut body);
        let (a, b) = match *ty {
            "link" => (
                "[".to_string(),
                format!(
                    "]({})",
                    attr_str(m, "href")
                        .replace('(', "%28")
                        .replace(')', "%29")
                        .replace(' ', "%20")
                ),
            ),
            "textColor" => (
                "[".into(),
                format!("](canvas:color/{})", quoted(attr_str(m, "color"))),
            ),
            "highlight" if !attr_str(m, "color").is_empty() => (
                "[".into(),
                format!("](canvas:highlight/{})", quoted(attr_str(m, "color"))),
            ),
            "highlight" => ("<mark>".into(), "</mark>".into()),
            "underline" => ("<u>".into(), "</u>".into()),
            "bold" => ("**".into(), "**".into()),
            "strike" => ("~~".into(), "~~".into()),
            _ if out.chars().next_back().is_some_and(char::is_alphanumeric) => {
                ("*".into(), "*".into())
            }
            _ => ("_".into(), "_".into()),
        };
        if *ty == "link" && !safe_target(attr_str(m, "href")) {
            out.push_str(&body);
            continue;
        }
        // `** a**` is not bold: spaces go outside the marks.
        let core = body.trim();
        if core.is_empty() {
            out.push_str(&body);
            continue;
        }
        let lead = &body[..body.len() - body.trim_start().len()];
        let trail = &body[body.trim_end().len()..];
        out.push_str(&format!("{lead}{a}{core}{b}{trail}"));
    }
}

#[cfg(test)]
#[path = "canvas_md_tests.rs"]
mod tests;
