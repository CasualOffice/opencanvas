// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

use std::collections::BTreeSet;

use super::*;

fn t(s: &str) -> Value {
    json!({"type": "text", "text": s})
}
fn m(s: &str, marks: Value) -> Value {
    json!({"type": "text", "text": s, "marks": marks})
}
fn p(inline: Value) -> Value {
    json!({"type": "paragraph", "content": inline})
}
fn words(s: &str) -> Value {
    p(json!([t(s)]))
}

/// One of everything, some of it awkward.
fn everything() -> Vec<Value> {
    let li = |c: Value| json!({"type": "listItem", "content": c});
    let cell = |ty: &str, s: &str| json!({"type": ty, "content": [words(s)]});
    vec![
        json!({"type": "heading", "attrs": {"level": 2}, "content": [t("Plan *b* #1")]}),
        p(json!([
            t("a "), m("bold", json!([{"type": "bold"}])), t(" "),
            m("both", json!([{"type": "bold"}, {"type": "italic"}])), t(" "),
            m("under", json!([{"type": "underline"}])), t(" "),
            m("gone", json!([{"type": "strike"}])), t(" "),
            m("x = y", json!([{"type": "code"}])), t(" "),
            m("lit", json!([{"type": "highlight"}])), t(" "),
            m("red", json!([{"type": "textColor", "attrs": {"color": "red"}}])), t(" "),
            m("site", json!([{"type": "link", "attrs": {"href": "https://a.dev/x"}}])),
            t(" snake_case 2*3 [no](link) <b> \\ `tick"),
            {"type": "hardBreak"},
            t("# not a heading"),
        ])),
        p(json!([
            {"type": "mention", "attrs": {"id": "u 1)", "label": "Asha Rao"}}, t(" by "),
            {"type": "dateMention", "attrs": {"date": "2026-12-04"}}, t(" see "),
            {"type": "canvasLink", "attrs": {"fileId": "doc_1", "targetBlockId": "b_2", "label": "Plan [v2]"}},
        ])),
        json!({"type": "bulletList", "content": [
            li(json!([words("one"), {"type": "orderedList", "attrs": {"start": 3}, "content": [
                li(json!([words("three")])), li(json!([words("four"), words("more")]))]}])),
            li(json!([words("- two"), {"type": "codeBlock", "attrs": {"language": "sh"}, "content": [t("ls\n\n  -la")]}])),
            li(json!([{"type": "paragraph"}])),
        ]}),
        json!({"type": "bulletList", "content": [li(json!([words("another list")]))]}),
        json!({"type": "taskList", "content": [
            {"type": "taskItem", "attrs": {"checked": true}, "content": [words("done")]},
            {"type": "taskItem", "attrs": {"checked": false}, "content": [words("todo")]}]}),
        json!({"type": "blockquote", "content": [words("said"), words("again"),
            {"type": "bulletList", "content": [li(json!([words("in a quote")]))]}]}),
        json!({"type": "callout", "attrs": {"tone": "amber", "icon": "triangle-alert"}, "content": [words("Careful"), words("Twice")]}),
        json!({"type": "callout", "attrs": {"tone": "pink", "icon": "flag"}, "content": [words("Own look")]}),
        json!({"type": "codeBlock", "attrs": {"language": "md"}, "content": [t("```js\nx\n```\n")]}),
        json!({"type": "horizontalRule"}),
        json!({"type": "image", "attrs": {"src": "https://a.dev/i.png", "alt": "A [cat]", "caption": "My *cat*"}}),
        json!({"type": "image", "attrs": {"src": "/i.png", "width": 50, "align": "left"}}),
        json!({"type": "toggle", "attrs": {"open": true}, "content": [
            {"type": "toggleSummary", "content": [t("More")]},
            {"type": "toggleContent", "content": [words("Inside"), {"type": "toggle", "attrs": {"open": false}, "content": [
                {"type": "toggleSummary", "content": [t("Deeper")]},
                {"type": "toggleContent", "content": [
                    {"type": "codeBlock", "attrs": {"language": "html"}, "content": [t("</details>")]}]}]}]}]}),
        json!({"type": "columns", "attrs": {"widths": "25,75"}, "content": [
            {"type": "column", "attrs": {"title": "Left"}, "content": [words("+++ a")]},
            {"type": "column", "content": [
                {"type": "codeBlock", "attrs": {"language": null}, "content": [t("+++ b")]}, words("c")]}]}),
        json!({"type": "table", "content": [
            {"type": "tableRow", "content": [cell("tableHeader", "A"), cell("tableHeader", "B|C")]},
            {"type": "tableRow", "content": [cell("tableCell", "1"), {"type": "tableCell", "content": [
                p(json!([t("x"), {"type": "hardBreak"}, t("y")]))]}]}]}),
        json!({"type": "table", "content": [
            {"type": "tableRow", "content": [{"type": "tableCell", "attrs": {"colspan": 2}, "content": [words("wide")]}]}]}),
        json!({"type": "database", "attrs": {"dbId": "db_1"}}),
        json!({"type": "board", "attrs": {"boardId": "bd_1"}}),
        json!({"type": "spreadsheet", "attrs": {"sheetId": "sh_1"}}),
        json!({"type": "chart", "attrs": {"kind": "pie", "src": "db", "dbId": "db_1", "groupBy": "f_1", "agg": "count", "legend": false}}),
        json!({"type": "bookmark", "attrs": {"url": "https://a.dev", "title": "A"}}),
        json!({"type": "embed", "attrs": {"provider": "youtube", "url": "https://youtu.be/x"}}),
        json!({"type": "fileAttachment", "attrs": {"name": "a.pdf", "size": 2048, "url": "/a.pdf", "mime": "application/pdf", "display": "card"}}),
        json!({"type": "liveBlock", "attrs": {"fileId": "doc_2", "kind": "page", "title": "Live"}}),
        json!({"type": "blockRef", "attrs": {"fileId": "doc_2", "refBlockId": "b_9"}}),
        json!({"type": "extBlock", "attrs": {"type": "oc.progress", "v": 1, "attrs": {"value": 40}, "dataId": "x_1"}}),
        json!({"type": "extBlock", "attrs": {"type": "acme.box", "v": 1}, "content": [words("child")]}),
    ]
}

#[test]
fn every_block_is_written_and_read_back_the_same() {
    for n in everything() {
        let md = write(std::slice::from_ref(&n), &|_| None);
        assert_eq!(parse(&md), vec![n], "\n{md}");
    }
    let all = everything();
    let md = write(&all, &|_| None);
    assert_eq!(parse(&md), all, "\n{md}");
    // With the notes that `canvas_read` adds, and written a second time.
    let noted = write(&all, &|_| Some("<!-- block:b_1 rev:abc -->".into()));
    assert_eq!(write(&parse(&noted), &|_| None), md);
}

/// ADR-092: a block or mark the validator knows and Canvas Markdown cannot carry fails here.
#[test]
fn nothing_the_editor_has_is_left_out() {
    fn walk(n: &Value, seen: &mut BTreeSet<String>) {
        seen.extend(n["type"].as_str().map(str::to_string));
        n["marks"]
            .as_array()
            .into_iter()
            .flatten()
            .for_each(|m| walk(m, seen));
        children(n).iter().for_each(|c| walk(c, seen));
    }
    let mut seen = BTreeSet::new();
    everything().iter().for_each(|n| walk(n, &mut seen));
    let src = include_str!("validate.rs");
    let part = |from: &str, to: &str| {
        let a = src.split_once(from).unwrap().1;
        a.split_once(to).unwrap().0.to_string()
    };
    let known =
        part("fn spec(ty: &str)", "_ => return None") + &part("fn mark_attrs(", "_ => return None");
    let names: BTreeSet<&str> = known
        .lines()
        .filter_map(|l| l.trim().split_once("=>"))
        .flat_map(|(names, _)| names.split('"').skip(1).step_by(2))
        .collect();
    assert!(names.len() > 35, "{names:?}");
    let missing: Vec<_> = names.iter().filter(|n| !seen.contains(**n)).collect();
    // A comment's anchor is made by commenting, not by writing text.
    assert_eq!(missing, [&"commentMark"]);
}

#[test]
fn what_ai_usually_writes() {
    let v = parse(
        "1. First\n   - inner\n   - inner two\n2. Second\n\n> [!warning]\n> Mind the gap\n\n<details>\n<summary>Why</summary>\n\nBecause.\n\n</details>\n\n- [ ] do\n  - [x] sub",
    );
    assert_eq!(
        v.iter()
            .map(|n| n["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["orderedList", "callout", "toggle", "taskList"]
    );
    assert_eq!(v[0]["content"][0]["content"][1]["type"], "bulletList");
    assert_eq!(
        v[0]["content"][0]["content"][1]["content"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(v[1]["attrs"]["tone"], "amber");
    assert_eq!(v[2]["attrs"]["open"], false);
    assert_eq!(v[3]["content"][0]["content"][1]["type"], "taskList");
}

#[test]
fn unsafe_or_unreadable_fences_stay_text() {
    for md in [
        "```canvas:chart\nnot json\n```",
        "```canvas:nothing\n{}\n```",
        "```canvas:bookmark\n{\"url\": \"javascript:alert(1)\"}\n```",
        "```canvas:block\n{\"type\": \"paragraph\", \"content\": [{\"type\": \"text\", \"text\": \"x\", \"marks\": [{\"type\": \"link\", \"attrs\": {\"href\": \"javascript:x\"}}]}]}\n```",
    ] {
        assert_eq!(parse(md)[0]["type"], "codeBlock", "{md}");
    }
    let odd = &parse("[x](canvas:date/soon) [y](canvas:other/1)")[0];
    assert_eq!(crate::export::plain_text(odd), "x y");
    assert!(!odd.to_string().contains("marks"));
}

#[test]
fn hostile_nesting_is_cheap() {
    let start = std::time::Instant::now();
    for md in [
        "<details><summary>a</summary>\n".repeat(50_000),
        "[".repeat(200_000),
        "<u>".repeat(100_000),
        "> ".repeat(20_000) + "x",
        (0..2_000).map(|i| " ".repeat(i * 2) + "- x\n").collect(),
    ] {
        parse(&md);
    }
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}
