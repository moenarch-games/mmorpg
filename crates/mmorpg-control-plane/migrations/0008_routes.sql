-- Authorized global zone routing (#1356, ADR 0018). Three facts beside the zone grants,
-- each with one writer: a host process's registration and bounded heartbeat, a zone's
-- configured placement (moved only by an explicit operator command), and the grant holder's
-- fenced announcement that it serves the zone at its epoch. A route resolves only when all
-- of them agree with the current grant.
CREATE TABLE mmorpg_coordination.hosts (
  host_id text PRIMARY KEY,
  process_id uuid NOT NULL,
  registered_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  expires_at timestamptz NOT NULL
);
CREATE TABLE mmorpg_coordination.placements (
  zone_id bigint PRIMARY KEY CHECK (zone_id >= 0),
  host_id text NOT NULL,
  revision bigint NOT NULL CHECK (revision > 0),
  actor text NOT NULL,
  reason text NOT NULL,
  changed_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TABLE mmorpg_coordination.zone_routes (
  zone_id bigint PRIMARY KEY CHECK (zone_id >= 0),
  epoch bigint NOT NULL CHECK (epoch > 0),
  host_id text NOT NULL,
  process_id uuid NOT NULL,
  session_url text NOT NULL CHECK (length(session_url) <= 512),
  published_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'mmorpg_zone_routes') THEN
    CREATE ROLE mmorpg_zone_routes NOLOGIN;
  END IF;
END $$;
-- Hosts (the directory role) register, heartbeat, publish and withdraw; an operator with the
-- coordinator login places zones.
GRANT SELECT, INSERT, UPDATE, DELETE
  ON mmorpg_coordination.hosts, mmorpg_coordination.placements, mmorpg_coordination.zone_routes
  TO mmorpg_zone_directory;
-- The route service only reads: grants, placements, publications and registrations.
GRANT USAGE ON SCHEMA mmorpg_coordination TO mmorpg_zone_routes;
GRANT SELECT ON mmorpg_coordination.migrations TO mmorpg_zone_routes;
GRANT SELECT (zone_id, epoch, host_id, expires_at, retired) ON mmorpg_coordination.zones TO mmorpg_zone_routes;
GRANT SELECT
  ON mmorpg_coordination.hosts, mmorpg_coordination.placements, mmorpg_coordination.zone_routes
  TO mmorpg_zone_routes;
