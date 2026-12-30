# Deux images : « site » (pages et Caddy) et « collecte » (votes et modèles signalés).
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
