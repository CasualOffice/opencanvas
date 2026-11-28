# 44 — Intelligence: local ML first, light and configurable

**Status:** Proposed 2026-11-29 (ADR-086). Research: the report "OpenCanvas local ML and MCP" (kept
locally under `reports/`; its sources are summarised in §6).

## 1. Owner constraints

1. **Lightweight.** The default server and editor do not grow. No model weights ship in the binary,
   the container image or the editor's initial bundle. Every intelligence feature is optional, and
   a deployment that turns nothing on runs exactly as today.
2. **Configurable, not fixed.** No feature is tied to one model or vendor. An operator chooses, per
   feature: off, a built-in deterministic method, a local model (by file or URL), or an external
   endpoint they run (OpenAI-compatible, Ollama, llama.cpp `llama-server`, an embeddings service).
   Defaults are suggestions in the docs, never hard-coded.
3. **Classic or small ML first; an LLM only where it clearly wins** (§3).
4. **Privacy:** nothing leaves the deployment unless the operator points a feature at an external
   endpoint, and the admin UI says so.

## 2. Architecture

- **Three tiers, each optional and independent.**
  1. *Deterministic* (no model, always light): shape recognition from strokes, sketch-to-diagram
     on live strokes, auto-layout (ELK in a Web Worker), column type inference and value
     clustering (fingerprint, n-gram), outliers (MAD/IQR), forecasting (ETS/Theta/Croston),
     Flash Fill (BlinkFill), chart suggestions (Draco-style rules), resource levelling, Aho–Corasick
     unlinked mentions, MinHash near-duplicates, language detection, regex+checksum PII.
     Compiled in, small, on by default where a host enables the surrounding feature.
  2. *Local model* (opt-in): embeddings (search, related content, link ranking, auto-tags, topic
     labels), OCR, alt-text, speech-to-text, PII NER. Runs behind a Cargo feature `ml` with ONNX
     Runtime (`ort`) on the server, or Transformers.js in the browser, loading **operator-chosen**
     model files.
  3. *Generative* (opt-in): abstractive summaries, natural language to formula, zero-shot tags,
     photo-to-diagram, explanatory alt-text. Always an external endpoint the operator configures
     (the existing assistant provider settings); never bundled.
- **Sidecar option.** Model tiers can run in a separate process (`opencanvas-ml`) reached over
  loopback HTTP, so the main server stays small and an operator can scale or drop it independently.
  The same HTTP shape lets an operator point at their own service instead.
- **Model manifest, not bundled weights.** `[ml.models.<name>]` gives a source (URL or path), a
  SHA-256, the licence id and attribution text, and the runtime. Files download lazily on first use
  after an admin enables the feature, are verified, and are cached under the data directory.
  Browsers fetch model files from the OpenCanvas server, never from a third party.
- **Per-feature config** (`[ml.features.<feature>]`): `mode = "off" | "builtin" | "local" |
  "endpoint"`, `model = "<name>"` or `endpoint = "<url>"`, limits (max input, timeout, rate). Hosts
  can further switch features off per tenant (`[host.ml]`).

## 3. Feature map (summary of the research)

| Feature | Default tier | Notes |
|---|---|---|
| Semantic search, related content, link ranking, auto-tags, topic labels | local model | one small embedding model serves all; hybrid with BM25 via Reciprocal Rank Fusion |
| Unlinked mentions, near-duplicates, language detection | deterministic | Aho–Corasick, MinHash, lingua/whatlang |
| Outliers, forecasting, Flash Fill, chart and pivot suggestions, type inference, levelling | deterministic | augurs (Apache-2.0/MIT), synox (MIT), Draco-style rules |
| Shapes, sketch-to-diagram, auto-layout | deterministic | geometry on strokes; ELK (EPL-2.0, unmodified dependency) |
| OCR, alt-text | local model | PP-OCRv5 (Apache-2.0), Florence-2/SmolVLM |
| Speech-to-text | local model | Moonshine (English), Parakeet/Whisper; per-participant audio from the meeting host avoids diarisation |
| PII redaction | deterministic + optional local model | regex/checksums; GLiNER PII (Apache-2.0) optional |
| Spell and grammar | browser | Harper (Apache-2.0, Rust/WASM, English) |
| Summaries, NL to formula, zero-shot tags, photo to diagram | generative endpoint | only where an LLM clearly wins; validate formulas in the engine before insert |

Licences excluded from any suggested default: Gemma, Llama 3.x, jina v3/v5, TimesFM 3, Surya,
`sqliteai/sqlite-vector`, non-English Moonshine models. Copyleft kept to unmodified dependencies or
sidecars (elkjs EPL-2.0, Bergamot MPL-2.0, LanguageTool LGPL). CC-BY models need NOTICE entries.

## 4. Derived data and ADR-001

Embeddings, OCR text, transcripts and trained per-table classifiers are derived from documents.
Proposal: OpenCanvas keeps them only as **rebuildable caches** (like the link index, ADR-081): ids
plus vectors or text, deleted with the file, never the source of truth, and off unless the host
enables the feature. A host that forbids any derived storage sets `[host.ml] store = "none"`, and
features fall back to on-the-fly computation or are unavailable. Owner decision required.

## 5. Phases

1. **MCP hardening** (spec 2026-07-28 gaps): error code for `resources/read`, `ttlMs`/`cacheScope`,
   confirmation step before writes, a step-up scope for `canvas_automation_save`, untrusted-content
   marking of document text in tool results.
2. **Deterministic wins** (no model, no size cost): shapes, sketch-to-diagram, ELK layout, import
   cleaning and type inference, outliers, forecasting, Flash Fill, chart suggestions, unlinked
   mentions, near-duplicates, language detection, regex PII.
3. **Embedding backbone** behind `ml` (opt-in): config, manifest, lazy download, search and related
   content, link ranking, auto-tags, topic labels.
4. **Media and generative** (opt-in): OCR, alt-text, speech-to-text (sidecar), generative features
   through the configured endpoint.

Each phase measures binary, image and memory size before and after; the default build's size must
not grow beyond the deterministic code.

## 6. Open items

- Measured CPU latency on the reference machine for every local model (none measured yet).
- Licence files to verify: smartcore, augurs-ets, leiden-rs, gaoya, sqlite-vec, whatlang, docTR.
- Thinly maintained crates (synox, gaoya, leiden-rs): wrap or vendor.
- MySQL Community has no vector index: brute force or an in-process HNSW (usearch) there.
