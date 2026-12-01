-- Audited operator interventions (#1358, ADR 0016). One row per authorized
-- mutation, written by the zone's own journal writer inside a transaction
-- fenced by its grant, before the action runs; its outcome follows. The
-- operator names the operation, so a repeated request finds its row instead
-- of acting twice. Rows are never deleted by the host.
CREATE TABLE mmorpg_persistence.operator_audit (
  operation_id text PRIMARY KEY CHECK (operation_id ~ '^[0-9a-z][0-9a-z-]{7,63}$'),
  requested_at timestamptz NOT NULL DEFAULT now(),
  actor text NOT NULL CHECK (octet_length(actor) BETWEEN 1 AND 64),
  action text NOT NULL CHECK (action IN ('release', 'drain')),
  target text NOT NULL CHECK (octet_length(target) BETWEEN 1 AND 256),
  reason text NOT NULL CHECK (octet_length(reason) BETWEEN 1 AND 500),
  zone_id bigint NOT NULL CHECK (zone_id >= 0),
  zone_epoch bigint NOT NULL CHECK (zone_epoch > 0),
  host_id text NOT NULL,
  outcome text,
  completed_at timestamptz
);
CREATE INDEX operator_audit_by_time ON mmorpg_persistence.operator_audit(requested_at);
GRANT SELECT, INSERT ON mmorpg_persistence.operator_audit TO mmorpg_zone_journal;
GRANT UPDATE (outcome, completed_at) ON mmorpg_persistence.operator_audit TO mmorpg_zone_journal;
