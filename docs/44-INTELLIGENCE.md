# 44 — Intelligence: local ML first, light and configurable

**Status:** Proposed 2026-11-29 (ADR-086); owner direction 2026-11-29: AI and ML live in a sidecar, as plugins, configurable. Research: the report "OpenCanvas local ML and MCP" (kept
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

## 2. Architecture: the intelligence sidecar (owner direction 2026-11-29)

**The main service carries no AI or ML.** All model-based and generative work runs in a separate
service, `opencanvas-intelligence`, so the main server stays small, deployments that do not want AI
never run it, and AI can scale on its own hardware (CPU or GPU nodes) independently of the
collaboration servers.

- **One documented contract.** The main server talks to the sidecar over HTTP (`docs/05` gains an
  "Intelligence API" section): `embed`, `search/rank`, `classify`, `extract` (OCR, PII), `transcribe`,
  `caption`, `forecast`, `generate`, each with limits and a capabilities endpoint. The main server
  only asks; if no sidecar is configured, every intelligence feature is simply absent from the UI.
- **Bring your own.** Because it is a contract, an operator can replace the sidecar entirely with
  their own service, or point single capabilities at an external endpoint (OpenAI-compatible,
  Ollama, llama.cpp `llama-server`, an embeddings service).
- **Providers are plugins.** Inside the sidecar each capability is served by a provider plugin,
  packaged and signed like other v0.5 plugins (ADR-083/084): built-in providers (ONNX Runtime models,
  classic statistics such as ETS forecasting and MAD outliers), community providers, or an operator's
  own. Plugins declare the capabilities they serve, their models (with SHA-256, licence and
  attribution) and their resource needs.
- **Configurable per capability.** The operator chooses, per capability: off, which provider
  plugin, which model, or which external endpoint; plus limits (input size, timeout, rate,
  concurrency). Hosts can switch capabilities off per tenant (`[host.ml]`). Nothing is hard-coded;
  the research's suggested models (§3) are documented defaults only.
- **No bundled weights.** Model files are listed in a manifest and downloaded lazily by the sidecar
  when a capability is enabled, verified, and cached on the sidecar's own volume. Browsers that run
  a model locally fetch it from the deployment, never from a third party.
- **What stays outside the sidecar.** Only small, model-free UI helpers that must react instantly
  in the editor, such as tidying a pen stroke into a shape and graph auto-layout, which are part of
  the whiteboard itself. Everything else, including the existing assistant's model calls, moves
  behind the sidecar.
- **The existing assistant and MCP.** The MCP endpoint stays in the main server, because it is an
  API onto canvases, not a model. The assistant's model provider calls move to the sidecar's
  `generate` capability, so the main server holds no model or provider SDK code.
- **Scaling.** The sidecar is stateless apart from its model cache: run one per node, or a pool
  behind a load balancer; GPU nodes only where generative or speech capabilities need them. The
  Helm chart and the Workspace compose file gain an optional `intelligence` service.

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

0. **Sidecar skeleton:** the Intelligence API contract in docs/05, the `opencanvas-intelligence`
   service with the provider-plugin interface, per-capability config, model manifest and lazy
   download, the capabilities endpoint, and the main server's client (absent sidecar = features
   hidden). Move the assistant's model calls behind `generate`.
1. **MCP hardening** (spec 2026-07-28 gaps): error code for `resources/read`, `ttlMs`/`cacheScope`,
   confirmation step before writes, a step-up scope for `canvas_automation_save`, untrusted-content
   marking of document text in tool results.
2. **Deterministic wins** (model-free; in the sidecar as built-in providers, except the editor-side stroke and layout helpers): shapes, sketch-to-diagram, ELK layout, import
   cleaning and type inference, outliers, forecasting, Flash Fill, chart suggestions, unlinked
   mentions, near-duplicates, language detection, regex PII.
3. **Embedding backbone** as a sidecar provider plugin (opt-in): search and related
   content, link ranking, auto-tags, topic labels.
4. **Media and generative** provider plugins (opt-in): OCR, alt-text, speech-to-text, generative
   features through a configured endpoint.

Each phase measures binary, image and memory size before and after; the default build's size must
not grow beyond the deterministic code.

## 6. Open items

- Measured CPU latency on the reference machine for every local model (none measured yet).
- Licence files to verify: smartcore, augurs-ets, leiden-rs, gaoya, sqlite-vec, whatlang, docTR.
- Thinly maintained crates (synox, gaoya, leiden-rs): wrap or vendor.
- MySQL Community has no vector index: brute force or an in-process HNSW (usearch) there.
