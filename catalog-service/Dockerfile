# ---- build ----
# Nota: en un proyecto real fija la versión exacta (ej. golang:1.24.x-alpine).
FROM golang:1-alpine AS build
WORKDIR /src
COPY go.mod go.sum* ./
# En el lab resolvemos go.sum dentro del build; en un repo real, commitea go.sum
# (genéralo con: docker run --rm -v "$PWD":/src -w /src golang:1-alpine go mod tidy)
COPY . .
RUN go mod tidy && CGO_ENABLED=0 go build -trimpath -ldflags="-s -w" -o /out/catalog ./...

# ---- runtime ----
FROM alpine:3.20
RUN addgroup -S app && adduser -S app -G app
COPY --from=build /out/catalog /usr/local/bin/catalog
USER app
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=3s --retries=5 CMD wget -qO- http://127.0.0.1:8080/health || exit 1
ENTRYPOINT ["catalog"]
