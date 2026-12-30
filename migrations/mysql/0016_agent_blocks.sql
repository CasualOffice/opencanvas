-- SPDX-License-Identifier: Apache-2.0
-- Copyright 2026 CasualOffice
-- Agent runs (docs/45 §4.4, ADR-087): which blocks an agent wrote, as fingerprints. No content.

CREATE TABLE agent_blocks (
  room_id VARCHAR(191) NOT NULL,
  owner_key CHAR(64) NOT NULL,
  blocks MEDIUMTEXT NOT NULL,
  updated_at BIGINT NOT NULL,
  PRIMARY KEY (room_id, owner_key)
) DEFAULT CHARSET=utf8mb4;
