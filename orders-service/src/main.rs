//! orders-service (Rust + axum): orquesta la creación de órdenes.
//!
//! POST /orders:
//!   1. Valida el usuario llamando a users-service (NestJS) por HTTP.
//!   2. Obtiene precio/stock del producto en catalog-service (Go) por HTTP.
//!   3. Guarda la orden en su propio schema (orders).
//!   4. Publica el evento "orders.created" en NATS (lo consumen Go y NestJS).

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{postgres::PgPoolOptions, FromRow, PgPool};
use std::{env, time::Duration};
use tracing::{error, info, warn};

#[derive(Clone)]
struct AppState {
    db: PgPool,
    http: reqwest::Client,
    nats: async_nats::Client,
    users_url: String,
    catalog_url: String,
}

#[derive(Deserialize)]
struct CreateOrder {
    user_id: i64,
    product_id: i64,
    quantity: i32,
}

#[derive(Serialize, FromRow)]
struct Order {
    id: i64,
    user_id: i64,
    product_id: i64,
    quantity: i32,
    total_cents: i64,
    status: String,
    created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct Product {
    price_cents: i64,
    stock: i32,
}

#[derive(Serialize)]
struct OrderCreatedEvent {
    order_id: i64,
    user_id: i64,
    product_id: i64,
    quantity: i32,
    total_cents: i64,
}

// ---------- errores -> respuestas HTTP ----------

enum AppError {
    BadRequest(String),
    NotFound(String),
    Upstream(String),
    Internal(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            AppError::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
            AppError::NotFound(m) => (StatusCode::NOT_FOUND, m),
            AppError::Upstream(m) => {
                error!(%m, "upstream error");
                (StatusCode::BAD_GATEWAY, "upstream service unavailable".into())
            }
            AppError::Internal(m) => {
                error!(%m, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
        };
        (status, Json(json!({ "error": msg }))).into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        AppError::Internal(e.to_string())
    }
}

impl From<reqwest::Error> for AppError {
    fn from(e: reqwest::Error) -> Self {
        AppError::Upstream(e.to_string())
    }
}

// ---------- main ----------

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let db = connect_db(&env::var("DATABASE_URL")?).await?;
    sqlx::query(
        r#"CREATE TABLE IF NOT EXISTS orders (
            id          BIGSERIAL PRIMARY KEY,
            user_id     BIGINT      NOT NULL,
            product_id  BIGINT      NOT NULL,
            quantity    INT         NOT NULL CHECK (quantity > 0),
            total_cents BIGINT      NOT NULL,
            status      TEXT        NOT NULL DEFAULT 'created',
            created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
        )"#,
    )
    .execute(&db)
    .await?;

    let nats_url = env::var("NATS_URL").unwrap_or_else(|_| "nats://localhost:4222".into());
    let nats = async_nats::ConnectOptions::new()
        .name("orders-service")
        .retry_on_initial_connect()
        .connect(nats_url)
        .await?;

    let state = AppState {
        db,
        // Timeouts siempre en llamadas entre servicios: evita fallos en cascada.
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()?,
        nats,
        users_url: env::var("USERS_URL").unwrap_or_else(|_| "http://users-service:3000".into()),
        catalog_url: env::var("CATALOG_URL")
            .unwrap_or_else(|_| "http://catalog-service:8080".into()),
    };

    let app = Router::new()
        .route("/health", get(|| async { Json(json!({"status": "ok", "service": "orders-service"})) }))
        .route("/orders", get(list_orders).post(create_order))
        .route("/orders/{id}", get(get_order))
        .with_state(state);

    let port = env::var("PORT").unwrap_or_else(|_| "8080".into());
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}")).await?;
    info!("orders-service escuchando en :{port}");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

// ---------- handlers ----------

async fn create_order(
    State(s): State<AppState>,
    Json(input): Json<CreateOrder>,
) -> Result<(StatusCode, Json<Order>), AppError> {
    if input.quantity <= 0 {
        return Err(AppError::BadRequest("quantity must be > 0".into()));
    }

    // 1) ¿Existe el usuario? (NestJS)
    let res = s
        .http
        .get(format!("{}/users/{}", s.users_url, input.user_id))
        .send()
        .await?;
    match res.status() {
        StatusCode::OK => {}
        StatusCode::NOT_FOUND => return Err(AppError::BadRequest("user not found".into())),
        other => return Err(AppError::Upstream(format!("users-service returned {other}"))),
    }

    // 2) Precio y stock (Go)
    let res = s
        .http
        .get(format!("{}/products/{}", s.catalog_url, input.product_id))
        .send()
        .await?;
    let product: Product = match res.status() {
        StatusCode::OK => res.json().await?,
        StatusCode::NOT_FOUND => return Err(AppError::BadRequest("product not found".into())),
        other => return Err(AppError::Upstream(format!("catalog-service returned {other}"))),
    };
    if product.stock < input.quantity {
        return Err(AppError::BadRequest("insufficient stock".into()));
    }
    let total_cents = product.price_cents * i64::from(input.quantity);

    // 3) Persistir la orden
    let order: Order = sqlx::query_as(
        "INSERT INTO orders (user_id, product_id, quantity, total_cents)
         VALUES ($1, $2, $3, $4)
         RETURNING id, user_id, product_id, quantity, total_cents, status, created_at",
    )
    .bind(input.user_id)
    .bind(input.product_id)
    .bind(input.quantity)
    .bind(total_cents)
    .fetch_one(&s.db)
    .await?;

    // 4) Publicar evento. Si NATS falla, la orden queda guardada pero el evento se pierde:
    //    eso es lo que resuelve el patrón "Transactional Outbox" (ejercicio del lab).
    let evt = OrderCreatedEvent {
        order_id: order.id,
        user_id: order.user_id,
        product_id: order.product_id,
        quantity: order.quantity,
        total_cents: order.total_cents,
    };
    let payload = serde_json::to_vec(&evt).map_err(|e| AppError::Internal(e.to_string()))?;
    if let Err(e) = s.nats.publish("orders.created", payload.into()).await {
        warn!(order_id = order.id, error = %e, "failed to publish orders.created");
    } else {
        info!(order_id = order.id, "orders.created published");
    }

    Ok((StatusCode::CREATED, Json(order)))
}

async fn list_orders(State(s): State<AppState>) -> Result<Json<Vec<Order>>, AppError> {
    let orders = sqlx::query_as(
        "SELECT id, user_id, product_id, quantity, total_cents, status, created_at
         FROM orders ORDER BY id DESC LIMIT 100",
    )
    .fetch_all(&s.db)
    .await?;
    Ok(Json(orders))
}

async fn get_order(State(s): State<AppState>, Path(id): Path<i64>) -> Result<Json<Order>, AppError> {
    sqlx::query_as(
        "SELECT id, user_id, product_id, quantity, total_cents, status, created_at
         FROM orders WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&s.db)
    .await?
    .map(Json)
    .ok_or_else(|| AppError::NotFound("order not found".into()))
}

// ---------- infraestructura ----------

async fn connect_db(url: &str) -> Result<PgPool, sqlx::Error> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        match PgPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(Duration::from_secs(5))
            .connect(url)
            .await
        {
            Ok(pool) => return Ok(pool),
            Err(e) if attempt < 10 => {
                warn!(attempt, error = %e, "db not ready, retrying");
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

async fn shutdown_signal() {
    let ctrl_c = async { tokio::signal::ctrl_c().await.ok(); };
    #[cfg(unix)]
    let term = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("signal handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    info!("shutting down");
}
