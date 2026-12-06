#!/bin/sh
# Auto-seed the permanent "solstice" database on container init.
#
# The compose data dir is a tmpfs, so /docker-entrypoint-initdb.d runs on every `up` from empty.
# The postgres entrypoint only runs *.sql against $POSTGRES_DB (rptfixtures); the solstice corpus
# lives in its own database so a DSN bound to it sees only solstice tables.
set -e

psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname postgres <<-EOSQL
	CREATE DATABASE solstice OWNER $POSTGRES_USER;
EOSQL

psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname solstice -q -f /opt/solstice/solstice.sql

echo "seeded solstice database from /opt/solstice/solstice.sql"

psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname solstice -q -f /opt/solstice/25-solstice-views.sql

echo "created solstice helper views from 25-solstice-views.sql"
