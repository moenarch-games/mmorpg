#!/bin/bash
# The designated physical standby: on an empty volume, a base backup of the primary through
# its replication slot; afterwards an ordinary hot standby streaming from it. The durable
# host confirms every acknowledged write on this standby before publishing it.
set -euo pipefail
passfile=/var/lib/postgresql/replication.pgpass
install -o postgres -g postgres -m 0600 /dev/null "$passfile"
printf 'primary:5432:*:greyhaven_replication:%s\n' "$(< /run/secrets/replication)" > "$passfile"
if [ ! -s "$PGDATA/PG_VERSION" ]; then
  install -d -o postgres -g postgres -m 0700 "$PGDATA"
  until gosu postgres pg_isready --quiet --host primary --username greyhaven_replication; do
    sleep 1
  done
  gosu postgres env PGPASSFILE="$passfile" pg_basebackup --host primary \
    --username greyhaven_replication --pgdata "$PGDATA" --wal-method stream \
    --slot greyhaven_standby --checkpoint fast --no-password
  gosu postgres touch "$PGDATA/standby.signal"
  cat >> "$PGDATA/postgresql.auto.conf" <<EOF
primary_conninfo = 'host=primary port=5432 user=greyhaven_replication passfile=$passfile application_name=greyhaven_standby'
primary_slot_name = 'greyhaven_standby'
EOF
fi
exec docker-entrypoint.sh postgres -c hot_standby=on
