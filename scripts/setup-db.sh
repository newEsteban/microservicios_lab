#!/usr/bin/env bash
# Crea la BD microservicios_lab, los schemas y los roles en el Postgres existente.
# Uso: ./scripts/setup-db.sh   (lee PG_CONTAINER, PG_ADMIN_USER y *_DB_PASSWORD de .env)
set -euo pipefail
cd "$(dirname "$0")/.."
[ -f .env ] || { echo "Falta .env (cp .env.example .env y edita las contraseñas)"; exit 1; }
set -a; . ./.env; set +a

: "${PG_CONTAINER:?}" "${PG_ADMIN_USER:?}" "${USERS_DB_PASSWORD:?}" "${CATALOG_DB_PASSWORD:?}" "${ORDERS_DB_PASSWORD:?}"

echo ">> Inicializando microservicios_lab en el contenedor '$PG_CONTAINER' como '$PG_ADMIN_USER'"
# psql vía socket local dentro del contenedor: no necesita la contraseña de admin.
docker exec -i "$PG_CONTAINER" psql -q -U "$PG_ADMIN_USER" -d postgres \
  -v users_pw="$USERS_DB_PASSWORD" \
  -v catalog_pw="$CATALOG_DB_PASSWORD" \
  -v orders_pw="$ORDERS_DB_PASSWORD" \
  -f - < infra/postgres/init.sql
echo ">> OK"
