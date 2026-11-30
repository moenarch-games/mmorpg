#!/bin/bash
# Runs once, when the primary's data volume is first initialised (docker-entrypoint-initdb.d):
# the physical replication login and slot the standby streams from. Its password comes from
# the replication secret; nothing here is logged.
set -euo pipefail
password=$(< /run/secrets/replication)
psql -v ON_ERROR_STOP=1 --quiet --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" \
  --set=password="$password" <<'SQL'
CREATE ROLE greyhaven_replication WITH REPLICATION LOGIN PASSWORD :'password';
SELECT pg_create_physical_replication_slot('greyhaven_standby');
SQL
echo "host replication greyhaven_replication all scram-sha-256" >> "$PGDATA/pg_hba.conf"
