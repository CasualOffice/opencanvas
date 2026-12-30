-- SPDX-License-Identifier: Apache-2.0
-- Copyright 2026 CasualOffice
-- Personal tokens for people's own AI apps (docs/45 §5.1, ADR-093). A token is stored only as
-- its SHA-256.

CREATE TABLE ai_tokens (
  id VARCHAR(64) PRIMARY KEY,
  token_hash VARCHAR(64) NOT NULL UNIQUE,
  user_id VARCHAR(64) NOT NULL,
  name VARCHAR(60) NOT NULL,
  read_only INTEGER NOT NULL DEFAULT 0,
  created_at BIGINT NOT NULL,
  expires_at BIGINT NOT NULL,
  last_used_at BIGINT
) DEFAULT CHARSET=utf8mb4;
