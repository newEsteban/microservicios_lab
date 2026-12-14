// catalog-service (Go): dueño de los productos y su stock.
//
// - HTTP (net/http estándar, rutas Go 1.22+): GET/POST /products, GET /products/{id}
// - Consume el evento "orders.created" desde NATS y descuenta stock.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"log/slog"
	"net/http"
	"os"
	"os/signal"
	"strconv"
	"syscall"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
	"github.com/nats-io/nats.go"
)

type Product struct {
	ID         int64  `json:"id"`
	Name       string `json:"name"`
	PriceCents int64  `json:"price_cents"` // dinero en centavos: nunca float
	Stock      int32  `json:"stock"`
}

type OrderCreated struct {
	OrderID    int64 `json:"order_id"`
	UserID     int64 `json:"user_id"`
	ProductID  int64 `json:"product_id"`
	Quantity   int32 `json:"quantity"`
	TotalCents int64 `json:"total_cents"`
}

type server struct {
	db  *pgxpool.Pool
	log *slog.Logger
}

func main() {
	log := slog.New(slog.NewJSONHandler(os.Stdout, nil)).With("service", "catalog-service")
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	db, err := connectDB(ctx, mustEnv("DATABASE_URL"), log)
	if err != nil {
		log.Error("db connect failed", "err", err)
		os.Exit(1)
	}
	defer db.Close()

	if err := migrate(ctx, db); err != nil {
		log.Error("migration failed", "err", err)
		os.Exit(1)
	}

	s := &server{db: db, log: log}

	// --- NATS: suscripción con queue group ---
	// Si escalas a N réplicas de catalog, cada evento lo procesa SOLO una de ellas.
	nc, err := nats.Connect(getEnv("NATS_URL", nats.DefaultURL),
		nats.Name("catalog-service"), nats.MaxReconnects(-1), nats.ReconnectWait(2*time.Second))
	if err != nil {
		log.Error("nats connect failed", "err", err)
		os.Exit(1)
	}
	defer nc.Drain()

	if _, err := nc.QueueSubscribe("orders.created", "catalog-service", s.onOrderCreated); err != nil {
		log.Error("nats subscribe failed", "err", err)
		os.Exit(1)
	}

	// --- HTTP ---
	mux := http.NewServeMux()
	mux.HandleFunc("GET /health", func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, http.StatusOK, map[string]string{"status": "ok", "service": "catalog-service"})
	})
	mux.HandleFunc("GET /products", s.listProducts)
	mux.HandleFunc("GET /products/{id}", s.getProduct)
	mux.HandleFunc("POST /products", s.createProduct)

	srv := &http.Server{
		Addr:              ":" + getEnv("PORT", "8080"),
		Handler:           s.logRequests(mux),
		ReadHeaderTimeout: 5 * time.Second,
	}
	go func() {
		log.Info("listening", "addr", srv.Addr)
		if err := srv.ListenAndServe(); err != nil && !errors.Is(err, http.ErrServerClosed) {
			log.Error("http server error", "err", err)
			stop()
		}
	}()

	<-ctx.Done()
	log.Info("shutting down")
	shutdownCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	_ = srv.Shutdown(shutdownCtx)
}

// ---------- handlers HTTP ----------

func (s *server) listProducts(w http.ResponseWriter, r *http.Request) {
	rows, err := s.db.Query(r.Context(), `SELECT id, name, price_cents, stock FROM products ORDER BY id`)
	if err != nil {
		s.internalError(w, err)
		return
	}
	products, err := pgx.CollectRows(rows, pgx.RowToStructByPos[Product])
	if err != nil {
		s.internalError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, products)
}

func (s *server) getProduct(w http.ResponseWriter, r *http.Request) {
	id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid id"})
		return
	}
	var p Product
	err = s.db.QueryRow(r.Context(),
		`SELECT id, name, price_cents, stock FROM products WHERE id = $1`, id).
		Scan(&p.ID, &p.Name, &p.PriceCents, &p.Stock)
	if errors.Is(err, pgx.ErrNoRows) {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "product not found"})
		return
	}
	if err != nil {
		s.internalError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, p)
}

func (s *server) createProduct(w http.ResponseWriter, r *http.Request) {
	var in Product
	r.Body = http.MaxBytesReader(w, r.Body, 1<<20)
	if err := json.NewDecoder(r.Body).Decode(&in); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid json"})
		return
	}
	if in.Name == "" || in.PriceCents <= 0 || in.Stock < 0 {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "name, price_cents>0 and stock>=0 are required"})
		return
	}
	err := s.db.QueryRow(r.Context(),
		`INSERT INTO products (name, price_cents, stock) VALUES ($1, $2, $3) RETURNING id`,
		in.Name, in.PriceCents, in.Stock).Scan(&in.ID)
	if err != nil {
		s.internalError(w, err)
		return
	}
	writeJSON(w, http.StatusCreated, in)
}

// ---------- consumidor de eventos ----------

func (s *server) onOrderCreated(m *nats.Msg) {
	var evt OrderCreated
	if err := json.Unmarshal(m.Data, &evt); err != nil {
		s.log.Error("invalid orders.created payload", "err", err)
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()

	// UPDATE condicional: atómico, evita stock negativo aunque lleguen eventos concurrentes.
	tag, err := s.db.Exec(ctx,
		`UPDATE products SET stock = stock - $1 WHERE id = $2 AND stock >= $1`,
		evt.Quantity, evt.ProductID)
	if err != nil {
		s.log.Error("stock update failed", "order_id", evt.OrderID, "err", err)
		return
	}
	if tag.RowsAffected() == 0 {
		// Aquí, en un sistema real, publicarías "stock.rejected" para compensar (patrón Saga).
		s.log.Warn("insufficient stock for order", "order_id", evt.OrderID, "product_id", evt.ProductID)
		return
	}
	s.log.Info("stock reserved", "order_id", evt.OrderID, "product_id", evt.ProductID, "qty", evt.Quantity)
}

// ---------- infraestructura ----------

func connectDB(ctx context.Context, url string, log *slog.Logger) (*pgxpool.Pool, error) {
	pool, err := pgxpool.New(ctx, url)
	if err != nil {
		return nil, err
	}
	for i := 1; i <= 10; i++ {
		if err = pool.Ping(ctx); err == nil {
			return pool, nil
		}
		log.Warn("db not ready, retrying", "attempt", i, "err", err)
		time.Sleep(2 * time.Second)
	}
	pool.Close()
	return nil, err
}

func migrate(ctx context.Context, db *pgxpool.Pool) error {
	// Para el lab basta con DDL idempotente. En producción usa una herramienta
	// de migraciones versionadas (golang-migrate, goose, atlas).
	_, err := db.Exec(ctx, `
		CREATE TABLE IF NOT EXISTS products (
			id          BIGSERIAL PRIMARY KEY,
			name        TEXT   NOT NULL,
			price_cents BIGINT NOT NULL CHECK (price_cents > 0),
			stock       INT    NOT NULL CHECK (stock >= 0)
		);
		INSERT INTO products (name, price_cents, stock)
		SELECT * FROM (VALUES ('Teclado mecánico', 4999::bigint, 10), ('Mouse inalámbrico', 1599::bigint, 25)) AS seed
		WHERE NOT EXISTS (SELECT 1 FROM products);
	`)
	return err
}

func (s *server) logRequests(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		start := time.Now()
		next.ServeHTTP(w, r)
		if r.URL.Path != "/health" {
			s.log.Info("http", "method", r.Method, "path", r.URL.Path, "dur_ms", time.Since(start).Milliseconds())
		}
	})
}

func (s *server) internalError(w http.ResponseWriter, err error) {
	s.log.Error("internal error", "err", err)
	writeJSON(w, http.StatusInternalServerError, map[string]string{"error": "internal error"})
}

func writeJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}

func getEnv(k, def string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return def
}

func mustEnv(k string) string {
	v := os.Getenv(k)
	if v == "" {
		slog.Error("missing required env var", "key", k)
		os.Exit(1)
	}
	return v
}
