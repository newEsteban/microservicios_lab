#!/usr/bin/env bash
# Prueba end-to-end a través del gateway (Traefik).
set -euo pipefail
GW=${GW:-http://localhost:8000/api}
j() { python3 -m json.tool 2>/dev/null || cat; }

echo "== 1. Crear usuario (NestJS)"
EMAIL="demo$RANDOM@example.com"
USER=$(curl -fsS -X POST "$GW/users" -H 'Content-Type: application/json' \
  -d "{\"name\":\"Usuario Demo\",\"email\":\"$EMAIL\"}")
echo "$USER" | j
USER_ID=$(echo "$USER" | python3 -c 'import sys,json;print(json.load(sys.stdin)["id"])')

echo "== 2. Listar productos (Go)"
curl -fsS "$GW/products" | j

echo "== 3. Crear orden (Rust -> HTTP a NestJS y Go -> evento NATS)"
curl -fsS -X POST "$GW/orders" -H 'Content-Type: application/json' \
  -d "{\"user_id\":$USER_ID,\"product_id\":1,\"quantity\":2}" | j

sleep 1
echo "== 4. Efectos del evento orders.created"
echo "-- stock del producto 1 (debió bajar en 2):"
curl -fsS "$GW/products/1" | j
echo "-- orders_count del usuario (debió subir a 1):"
curl -fsS "$GW/users/$USER_ID" | j
