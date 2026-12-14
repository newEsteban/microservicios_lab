.PHONY: setup-db up down logs ps smoke rebuild

.env:
	cp .env.example .env
	@echo ">> Creado .env: revisa/cambia las contraseñas antes de seguir"

setup-db: .env          ## crea BD, schemas y roles en el Postgres existente
	./scripts/setup-db.sh

up: .env                ## construye y levanta todo
	docker compose up -d --build

down:                   ## detiene el lab (no toca el Postgres existente)
	docker compose down

logs:
	docker compose logs -f --tail=100

ps:
	docker compose ps

smoke:                  ## prueba el flujo completo vía gateway
	./scripts/smoke-test.sh
