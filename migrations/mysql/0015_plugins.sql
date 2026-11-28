-- Plugin store (PLUG-03, ADR-083, docs/38 §4): configuration, not documents (AGENTS rule 5).
-- plugin_index: the newest signed index accepted per registry, shared by every node so none
--   accepts an older one (rollback) after another took a newer one.
-- plugin_packages: verified .ocplugin files, by id@version (kept while an install or its
--   previous version uses them, so roll back works offline).
-- plugin_installs: what each host installed: version, the one before, pinned, on/off, an update
--   waiting for approval, the permissions an admin accepted, and the state the last check gave.
-- plugin_policy: each host's policy (JSON). plugin_requests: people's requests, kept 90 days.
-- Keep in sync with migrations/sqlite.

CREATE TABLE plugin_index (
  registry   VARCHAR(64)  NOT NULL PRIMARY KEY,
  version    BIGINT       NOT NULL,
  hash       VARCHAR(80)  NOT NULL,
  body       MEDIUMBLOB  NOT NULL,
  fetched_at BIGINT       NOT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 ROW_FORMAT=DYNAMIC;
CREATE TABLE plugin_packages (
  pkg        VARCHAR(160) NOT NULL PRIMARY KEY,
  registry   VARCHAR(64)  NOT NULL,
  manifest   VARCHAR(80)  NOT NULL,
  body       LONGBLOB  NOT NULL,
  added_at   BIGINT       NOT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 ROW_FORMAT=DYNAMIC;
CREATE TABLE plugin_installs (
  host_id      VARCHAR(64)  NOT NULL,
  plugin_id    VARCHAR(100) NOT NULL,
  registry     VARCHAR(64)  NOT NULL,
  version      VARCHAR(64)  NOT NULL,
  previous     VARCHAR(64)  NOT NULL DEFAULT '',
  pending      VARCHAR(64)  NOT NULL DEFAULT '',
  enabled      INT          NOT NULL DEFAULT 1,
  pinned       INT          NOT NULL DEFAULT 0,
  approved     TEXT         NOT NULL,
  state        VARCHAR(16)  NOT NULL DEFAULT 'active',
  reason       TEXT         NOT NULL,
  installed_by VARCHAR(256) NOT NULL DEFAULT '',
  installed_at BIGINT       NOT NULL,
  updated_at   BIGINT       NOT NULL,
  PRIMARY KEY (host_id, plugin_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 ROW_FORMAT=DYNAMIC;
CREATE TABLE plugin_policy (
  host_id    VARCHAR(64)  NOT NULL PRIMARY KEY,
  body       TEXT         NOT NULL,
  updated_at BIGINT       NOT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 ROW_FORMAT=DYNAMIC;
CREATE TABLE plugin_requests (
  id         VARCHAR(32)  NOT NULL PRIMARY KEY,
  host_id    VARCHAR(64)  NOT NULL,
  registry   VARCHAR(64)  NOT NULL,
  plugin_id  VARCHAR(100) NOT NULL,
  user_id    VARCHAR(256) NOT NULL,
  user_name  VARCHAR(256) NOT NULL DEFAULT '',
  reason     TEXT         NOT NULL,
  state      VARCHAR(16)  NOT NULL DEFAULT 'open',
  answer     TEXT         NOT NULL,
  created_at BIGINT       NOT NULL,
  closed_at  BIGINT       NOT NULL DEFAULT 0,
  INDEX ix_plugin_requests_host (host_id, state, created_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 ROW_FORMAT=DYNAMIC;
