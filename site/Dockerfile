# Trois images : « site » (pages et Caddy), « collecte » (votes et modèles signalés) et « demandes » (page « Signaler » de Lueur, et connecteur).
FROM python:3-alpine AS pages
COPY construire.py page.html /site/
COPY public /site/public
RUN python -I /site/construire.py /pages

FROM caddy:2-alpine AS site
COPY Caddyfile /etc/caddy/Caddyfile
COPY --from=pages /pages /srv/pages
RUN caddy validate --config /etc/caddy/Caddyfile

FROM python:3-alpine AS collecte
COPY collecte/serveur.py /app/serveur.py
USER 1001:1001
CMD ["python", "-I", "/app/serveur.py"]

FROM node:26-alpine AS demandes
WORKDIR /app
COPY demandes/serveur.mjs demandes/style.css demandes/consignes.md ./
COPY demandes/lib ./lib
USER 1001:1001
CMD ["node", "serveur.mjs"]
