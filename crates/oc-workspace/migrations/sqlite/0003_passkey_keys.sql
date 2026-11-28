-- SPDX-License-Identifier: Apache-2.0
-- Copyright 2026 CasualOffice
-- Passkeys: RS256 public keys need a longer column on MySQL (0003 there); SQLite TEXT has no
-- limit, so this migration only keeps the two dialects numbered alike.

SELECT 1;
