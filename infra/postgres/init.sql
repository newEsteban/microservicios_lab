-- =====================================================================
-- Inicializa la BD del lab en el Postgres EXISTENTE (contenedor teslodb).
-- Crea UNA base de datos y UN schema + UN rol por microservicio.
-- No modifica ninguna otra base de datos del servidor.
--
-- Se ejecuta con scripts/setup-db.sh (pasa las contraseñas desde .env
-- como variables de psql; nunca las escribas en este archivo).
-- Respaldo recomendado antes de ejecutarlo en un servidor compartido.
-- =====================================================================
\set ON_ERROR_STOP on

SELECT 'CREATE DATABASE microservicios_lab'
WHERE NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'microservicios_lab')\gexec

-- Roles (uno por servicio). Si ya existen solo se actualiza la contraseña.
SELECT format('CREATE ROLE %I LOGIN', r) FROM unnest(ARRAY['users_svc','catalog_svc','orders_svc']) r
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = r)\gexec
ALTER ROLE users_svc   PASSWORD :'users_pw';
ALTER ROLE catalog_svc PASSWORD :'catalog_pw';
ALTER ROLE orders_svc  PASSWORD :'orders_pw';

\connect microservicios_lab

-- Postgres 14: por defecto todos pueden crear objetos en "public". Lo cerramos.
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
REVOKE ALL ON DATABASE microservicios_lab FROM PUBLIC;
GRANT CONNECT ON DATABASE microservicios_lab TO users_svc, catalog_svc, orders_svc;

-- Un schema por servicio, cuyo dueño es su rol. Ningún servicio puede leer
-- el schema de otro: se comunican por HTTP o eventos, nunca por la BD.
CREATE SCHEMA IF NOT EXISTS users   AUTHORIZATION users_svc;
CREATE SCHEMA IF NOT EXISTS catalog AUTHORIZATION catalog_svc;
CREATE SCHEMA IF NOT EXISTS orders  AUTHORIZATION orders_svc;

-- Cada rol ve por defecto solo su schema (las tablas se crean sin prefijo).
ALTER ROLE users_svc   IN DATABASE microservicios_lab SET search_path = users;
ALTER ROLE catalog_svc IN DATABASE microservicios_lab SET search_path = catalog;
ALTER ROLE orders_svc  IN DATABASE microservicios_lab SET search_path = orders;
