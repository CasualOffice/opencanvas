-- SPDX-License-Identifier: Apache-2.0
-- Copyright 2026 CasualOffice
-- Passkeys: RS256 public keys (up to 4096 bits, about 1 KB as stored) do not fit VARCHAR(255).

ALTER TABLE passkeys MODIFY public_key TEXT NOT NULL;
