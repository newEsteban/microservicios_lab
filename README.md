# Lab de microservicios: Go + NestJS + Rust

Laboratorio para aprender microservicios con tres lenguajes, comunicación síncrona (HTTP),
asíncrona (eventos con NATS), un API Gateway y una base de datos compartida pero aislada por schemas.

## Arquitectura

```mermaid
flowchart LR
    C[Cliente / curl] -->|:8000/api/*| GW[Traefik<br/>API Gateway]
    GW -->|/api/users| U[users-service<br/>NestJS :3000]
    GW -->|/api/products| P[catalog-service<br/>Go :8080]
    GW -->|/api/orders| O[orders-service<br/>Rust/axum :8080]

    O -->|HTTP GET /users/:id| U
    O -->|HTTP GET /products/:id| P
    O -->|publica orders.created| N[(NATS)]
    N -->|queue: catalog-service| P
    N -->|queue: users-service| U

    U --- DB[(Postgres existente: teslodb<br/>BD microservicios_lab)]
    P --- DB
    O --- DB
```

| Servicio | Tecnología | Responsabilidad | Schema |
|---|---|---|---|
| `users-service` | NestJS 11 + TypeORM | Usuarios; cuenta órdenes por evento | `users` |
| `catalog-service` | Go (net/http + pgx + nats.go) | Productos y stock; descuenta stock por evento | `catalog` |
| `orders-service` | Rust (axum + sqlx + reqwest + async-nats) | Crea órdenes, orquesta llamadas, publica eventos | `orders` |
| `gateway` | Traefik v3 | Punto de entrada único, enruta por labels de Docker | — |
| `nats` | NATS 2.10 | Broker de mensajes (pub/sub) | — |

### Flujo de una orden

1. `POST /api/orders` llega al gateway y este lo envía a **orders-service (Rust)**.
2. Rust valida el usuario con **NestJS** y obtiene precio y stock desde **Go**, ambos por HTTP con timeout de 3 s.
3. Guarda la orden en su schema `orders` y publica `orders.created` en NATS.
4. **Go** recibe el evento y descuenta stock con un `UPDATE` atómico. **NestJS** recibe el mismo evento y suma `ordersCount` (fan-out).

## Base de datos

Se reutiliza el contenedor Postgres existente **`teslodb`** (postgres 14.3). Los servicios se conectan
uniéndose a su red Docker (`teslo-shop_default`) como red externa. No se levanta otro Postgres.

- BD nueva: `microservicios_lab` (no toca la data de teslo).
- Un **schema + rol** por servicio (`users_svc`, `catalog_svc`, `orders_svc`), cada uno dueño solo de su schema.
- Un servicio **no puede** leer el schema de otro (`permission denied`). Así se aplica la regla de oro:
  *los servicios se comunican por API o eventos, nunca por la BD del otro*.

> ⚠️ `teslodb` debe estar corriendo antes de `make up`. Si cambias de contenedor, ajusta
> `PG_CONTAINER`, `PG_HOST` y `PG_NETWORK` en `.env`.

## Cómo usarlo

```bash
cp .env.example .env        # cambia las contraseñas (solo letras/números)
```

```bash
make setup-db               # crea BD, schemas y roles en teslodb (idempotente)
```

```bash
make up                     # construye y levanta (la 1ª vez Rust tarda unos minutos)
```

```bash
make smoke                  # prueba end-to-end: usuario -> orden -> eventos
```

```bash
make logs                   # logs de todo el stack
```

```bash
make down                   # detiene el lab (teslodb sigue intacto)
```

URLs útiles:

- API: `http://localhost:8000/api/users`, `/api/products`, `/api/orders`
- Dashboard Traefik: http://localhost:8081
- Monitoreo NATS: http://localhost:8222 (ver `/connz` y `/subsz`)

Ejemplo manual:

```bash
curl -s -X POST localhost:8000/api/orders -H 'Content-Type: application/json' -d '{"user_id":1,"product_id":1,"quantity":1}'
```

## Estructura

```
microservicios/
├── docker-compose.yml       # gateway, nats y los 3 servicios (+ red externa de Postgres)
├── .env.example             # variables (copiar a .env; .env está en .gitignore)
├── Makefile
├── infra/postgres/init.sql  # BD + schemas + roles
├── scripts/setup-db.sh      # ejecuta init.sql dentro de teslodb
├── scripts/smoke-test.sh    # prueba end-to-end
├── users-service/           # NestJS
├── catalog-service/         # Go
└── orders-service/          # Rust
```

## Conceptos que practicas aquí

- **Database per service** (versión ligera: schema por servicio) y aislamiento por permisos.
- **API Gateway** con descubrimiento por labels (Traefik) y `stripprefix`.
- **Comunicación síncrona vs. asíncrona**: HTTP con timeouts vs. eventos con NATS.
- **Queue groups**: escala un servicio (`docker compose up -d --scale catalog-service=3`) y cada evento
  se sigue procesando **una sola vez** por servicio.
- **Consistencia eventual**: el stock y `ordersCount` se actualizan después de responder la orden.
- **Builds multi-stage**, contenedores sin root, healthchecks y graceful shutdown en los 3 lenguajes.

## Ejercicios sugeridos (en orden)

1. **Escalar**: `--scale catalog-service=3` y comprueba en los logs que cada evento lo procesa una sola réplica.
2. **Resiliencia**: `docker compose stop users-service` y crea una orden. ¿Qué responde Rust? (502). Agrega reintentos con backoff.
3. **Saga / compensación**: si Go no tiene stock al procesar el evento, publica `stock.rejected` y haz que Rust marque la orden como `cancelled`.
4. **Transactional Outbox**: si NATS cae después de guardar la orden, el evento se pierde. Guarda el evento en una tabla `outbox` en la misma transacción y publícalo con un worker.
5. **JetStream**: cambia NATS a JetStream (`-js`) para tener mensajes persistentes y reentrega con ACK.
6. **Observabilidad**: agrega OpenTelemetry + Jaeger para ver una traza que cruce Rust → NestJS → Go, y Prometheus + Grafana para métricas.
7. **gRPC**: reemplaza la llamada HTTP de Rust a Go por gRPC (tonic + grpc-go) con un `.proto` compartido.
8. **Auth**: emite JWT en users-service y valídalo en el gateway (ForwardAuth de Traefik).

## Limitaciones (es un lab, no producción)

- `synchronize: true` en TypeORM y DDL al arrancar en Go/Rust: en producción usa **migraciones versionadas**.
- Dashboard de Traefik sin autenticación y socket de Docker montado: solo para uso local.
- Sin TLS interno (`sslmode=disable`) ni secretos gestionados (usa Docker secrets o Vault en entornos reales).
- `go.sum` y `Cargo.lock` se generan durante el build: en un repo real, commitéalos para tener builds reproducibles.
- La validación de stock en Rust y el descuento en Go no son atómicos entre sí (por eso existe el ejercicio 3).
