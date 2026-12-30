-- SPDX-License-Identifier: Apache-2.0
-- Copyright 2026 CasualOffice
-- Agents as users (docs/45 §5A, ADR-091): which people are agents, who answers for each, and
-- their keys. A key is stored only as its SHA-256.

CREATE TABLE agents (
  user_id VARCHAR(64) PRIMARY KEY,
  responsible_id VARCHAR(64) NOT NULL,
  description VARCHAR(400) NOT NULL DEFAULT '',
  created_at BIGINT NOT NULL,
  removed_at BIGINT
) DEFAULT CHARSET=utf8mb4;

CREATE TABLE agent_keys (
  id VARCHAR(64) PRIMARY KEY,
  key_hash VARCHAR(64) NOT NULL UNIQUE,
  user_id VARCHAR(64) NOT NULL,
  created_at BIGINT NOT NULL,
  last_used_at BIGINT
) DEFAULT CHARSET=utf8mb4;
