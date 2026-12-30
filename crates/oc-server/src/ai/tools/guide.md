## text

`canvas_write`, `canvas_patch` and `canvas_create` take Canvas Markdown: ordinary Markdown (headings up to ###, nested lists, `- [ ]` checklists, quotes, code fences, tables, `---`, `**bold**`, `_italic_`, `~~strike~~`, `` `code` ``, links, `<u>underline</u>`, `<mark>highlight</mark>`) and what is below. `canvas_read` with `format: "annotated"` answers the page in the same form, with each block's id and revision above it, so what you read can be written back.

Callout (NOTE blue, TIP green, IMPORTANT purple, WARNING amber, CAUTION red; or `[!NOTE tone=pink icon=flag]`):

~~~
> [!WARNING]
> The price changes on 1 March.
~~~

Toggle (`<details open>` starts open):

~~~
<details><summary>How we counted</summary>

Any blocks here.

</details>
~~~

Columns (2 to 4, widths in percent are optional; `+++` starts a column, with an optional title):

~~~
```canvas:columns 25,75
+++ Pros
- Fast
+++ Cons
- Costs more
```
~~~

In a line of text:

~~~
[@Asha Rao](canvas:user/u_12) owns this until [Dec 4](canvas:date/2026-12-04), see [Plan](canvas:file/doc_1). [Late](canvas:color/red) and [new](canvas:highlight/yellow).
~~~

Person ids come from `members_list`. Colours: gray red amber green blue purple pink. A line ending in `\` breaks the line.

## media

~~~
![What the picture shows](https://example.com/chart.png "Caption")

```canvas:image
{"src": "https://example.com/logo.png", "alt": "Logo", "width": 40, "align": "right"}
```

```canvas:bookmark
{"url": "https://example.com/post", "title": "The post", "description": "One line about it", "site": "example.com"}
```

```canvas:embed
{"url": "https://www.youtube.com/watch?v=aqz-KE-bpKQ", "title": "Demo"}
```

```canvas:fileAttachment
{"name": "report.pdf", "url": "https://example.com/report.pdf", "size": 20480, "mime": "application/pdf", "display": "card"}
```
~~~

`asset_add` stores a file you have as bytes and answers the `url` to use. Embeds: YouTube, Vimeo, Loom, Figma, Google Maps.

## databases

`db_create` makes one with fields and rows. Field types: title text status select tags person date number checkbox url progress, and computed ones: `{"name": "Total", "type": "formula", "formula": "prop(\"Price\") * prop(\"Qty\")"}`, `{"type": "relation", "relation": {"dbId": "db_…"}}`, `{"type": "rollup", "rollup": {"relation": "Tasks", "field": "Points", "fn": "sum"}}` (count sum percent earliest latest).

Values: dates `YYYY-MM-DD`, a person's id, tags as a list, a relation as a list of row ids, progress 0 to 100. `db_upsert_rows` writes cells; `db_query` reads them, computed ones included.

`db_update` ops: `set` {name, icon, tone, view} · `addField` {name, type, options, to} · `updateField` {field, name, type, options, description, formula, relation, rollup} · `deleteField` {field} · `moveField` {field, to} · `deleteRows` {rowIds} · `moveRow` {rowId, before} · `setNote` {rowId, text} · `setView` {view, prefs, show}.

Views: table board calendar gallery timeline workload. prefs: `group` (board), `date` (calendar), `cover`, `sorts` [{f, dir: "asc"|"desc"}], `filters` [{f, vals: ["Done"]}] or [{f, op, v}] (text: contains is empty; number: eq ne lt le gt ge between empty; date: is before after next past empty), `hidden`, `fields` (order), `widths`. Fields by name or id.

Show an existing database again: a fence `canvas:database` with `{"dbId": "db_…"}`.

## spreadsheets

`sheet_write` without `sheetId` makes one (optional `name`, `afterBlockId`). Ops, in order, all or none:

~~~json
[{"op": "set", "at": "A1", "values": [["Item", "Cost"], ["Rent", 1200], ["Food", 300], ["Total", "=SUM(B2:B3)"]]},
 {"op": "format", "range": "A1:B1", "style": {"bold": true, "fill": "#f3f4f6"}},
 {"op": "format", "range": "B2:B4", "style": {"number": "currency", "decimals": 2, "align": "right"}},
 {"op": "layout", "freeze": {"rows": 1}, "widths": {"A": 14}},
 {"op": "sort", "range": "A2:B3", "by": "B", "dir": "desc"},
 {"op": "merge", "range": "A6:B6"},
 {"op": "filter", "range": "A1:B3"},
 {"op": "insertRows", "at": 2, "count": 1},
 {"op": "addSheet", "name": "Notes"}]
~~~

Also: insertCols, deleteRows, deleteCols, unmerge, renameSheet, moveSheet, deleteSheet; layout takes heights, hide, show and tone. `sheet` names the sheet (the first by default), or write `Notes!A1`. Styles: bold italic strike color fill align number (number percent currency date scientific plain) decimals. `null` leaves a cell, `""` clears it. Formulas as in Excel. `sheet_read` answers values and formulas.

## charts

A chart draws a range of a spreadsheet or a database, and follows it when it changes. Kinds: bar column line area pie donut scatter.

~~~
```canvas:chart
{"kind": "bar", "title": "Cost by item", "sheetId": "sh_…", "range": "Sheet1!A1:B3"}
```

```canvas:chart
{"kind": "donut", "title": "Tasks by status", "dbId": "db_…", "groupBy": "Status", "agg": "count"}
```
~~~

`agg` count, or sum, avg, min or max with `field`.

## boards

`board_add_shapes` makes a board or adds to one: `{"ref": "a", "kind": "flowchart:decision", "text": "Paid?", "x": 0, "y": 0, "w": 160, "h": 100, "tone": "blue"}` and connectors `{"kind": "arrow", "from": "a", "to": "b", "text": "yes"}`. Without x and y the shapes are laid out. `set` takes any stored key:

- boxes: fill, stroke, size (text), label, dashed, group, props, ports
- connectors: `route` "elbow" or "straight", `via` [[x, y]], `props` {startArrow, endArrow: none arrow triangle diamond diamond-filled circle; startCard, endCard: one zero-one many zero-many}, `start`/`end` {shapeId, anchor: top right bottom left center}
- image: `src`, `alt`; pen: `pts` [[x, y], …]

A whole diagram: `source: {format: "drawio" | "excalidraw", text: "…"}` in place of shapes.

`board_update` ops: `update` {id, set} (null removes a key) · `move` {ids, dx, dy} · `delete` {ids} · `order` {ids, to: "front"|"back"} · `set` {name}. `board_read` answers every shape with its id.

## shapes

Kinds: sticky rect ellipse diamond text arrow pen swatch image, and these libraries:

{{kinds}}

## other

- Comments: `comment_add`, `comment_list`, `comment_resolve`.
- The page's title, icon (a Lucide name) and colour: `canvas_set`.
- Part of another canvas, kept up to date: a fence `canvas:liveBlock` `{"fileId": "doc_…", "title": "…"}` or `canvas:blockRef` `{"fileId": "doc_…", "refBlockId": "b_…"}`. Readers see it only if they may open that canvas.
- Blocks from the block SDK: a fence `canvas:extBlock` `{"type": "oc.progress", "v": 1, "attrs": {}}`; with stored data use `canvas:block` and the node as JSON, `data` included.
- Anything Markdown has no words for, such as merged table cells: `canvas:block` with the node as JSON, as `canvas_read` `annotated` shows it.
- Change part of a text: `canvas_patch` `{"op": "editText", "blockId": "b_…", "textEdits": [{"find": "old", "replace": "new"}]}`; whole blocks: replace, insertAfter, delete, append. Send `ifMatch` with the revision you read.
- A person's words are not overwritten: such a change becomes a suggestion they accept. Do not ask them to accept it in chat twice; the page shows it.
