# AI types like a person (AP-24)

Owner, 2026-12-30, after writing a page together with an agent: its text "suddenly appears", there is no
cursor to watch, and everything is too large. Replaces "We will not fake typing" (docs/45 §3).

- The AI has a named cursor like a person's. It moves to the place, types the text, fills cells one by one,
  ticks boxes, and selects your words before it suggests new ones (old text struck once, new text after).
- An app over MCP sends each piece whole, so every viewer's editor plays it out. The document already holds the
  whole text: saving, undo and suggestions work as before. Long text plays faster; with reduced motion, or in a
  tab in the background, it appears at once.
- Sizes: title 38 to 26 px, body 16 to 14 px, smaller icon and margins. Charts keep their text size at any width
  (`ChartBlock.tsx` scales a 560 px drawing to the page, so its text doubles on a wide one).

Sample data. The owner asked to see it in the app itself, so it was built there the same day (ADR-094).
