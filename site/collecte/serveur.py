"""Reçoit les modèles signalés par Lueur (src/share.rs) et les compte.

Aucune adresse IP, date précise ou identifiant de PC n'est gardé : une ligne par
modèle, avec le nombre de signalements. Bibliothèque standard seulement.

    python serveur.py                écoute sur le port 8080
    python serveur.py liste [json]   affiche les modèles, les plus signalés d'abord
"""
import json
import os
import re
import sqlite3
import sys
from datetime import date
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

BASE = os.environ.get("BASE", "/donnees/appareils.db")
TAILLE = 64 * 1024
MODELES = 5000  # au-delà, on ne garde plus de nouveaux modèles
BUS = re.compile(r"(?:[0-9a-f]{4}:[0-9a-f]{4}|I2C 0x[0-9a-f]{0,2})")


def base():
    c = sqlite3.connect(BASE, timeout=10)
    c.execute(
        "CREATE TABLE IF NOT EXISTS appareils (cle TEXT PRIMARY KEY, modele TEXT NOT NULL,"
        " nombre INTEGER NOT NULL, premier TEXT NOT NULL, dernier TEXT NOT NULL)"
    )
    return c


def texte(v, taille=80):
    """Tout vient d'internet : pas de caractère de contrôle, taille bornée."""
    if not isinstance(v, str):
        raise ValueError("texte")
    return "".join(c if c.isprintable() else " " for c in v[:taille]).strip()


def entier(v):
    if type(v) is not int or not 0 <= v <= 4096:
        raise ValueError("nombre")
    return v


def liste(v, taille=64):
    if not isinstance(v, list):
        raise ValueError("liste")
    return v[:taille]


def modele(m):
    """Ne garde que les champs connus."""
    bus, nom = texte(m["bus"]), texte(m["name"])
    if type(m["direct"]) is not bool or not BUS.fullmatch(bus) or not nom:
        raise ValueError("modèle")
    return {
        "bus": bus,
        "name": nom,
        "vendor": texte(m["vendor"]),
        "kind": texte(m["kind"], 30),
        "direct": m["direct"],
        "zones": [[texte(n), entier(c)] for n, c in liste(m["zones"])],
        "modes": [texte(x) for x in liste(m["modes"])],
    }


def enregistrer(recu):
    modeles = {f'{m["bus"]} {m["name"]}': m for m in map(modele, liste(recu["appareils"], 40))}
    jour = date.today().isoformat()
    c = base()
    try:
        with c:
            plein = c.execute("SELECT count(*) FROM appareils").fetchone()[0] >= MODELES
            for cle, m in modeles.items():
                connu = c.execute("UPDATE appareils SET nombre = nombre + 1, dernier = ? WHERE cle = ?", (jour, cle)).rowcount
                if not connu and not plein:
                    c.execute("INSERT INTO appareils VALUES (?, ?, 1, ?, ?)", (cle, json.dumps(m, ensure_ascii=False), jour, jour))
    finally:
        c.close()


class Reponse(BaseHTTPRequestHandler):
    timeout = 10
    server_version = "Lueur"
    sys_version = ""

    def fin(self, code):
        self.send_response(code)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_GET(self):
        self.fin(200 if self.path == "/sante" else 404)

    def do_POST(self):
        if self.path != "/api/appareils":
            return self.fin(404)
        try:
            taille = int(self.headers.get("Content-Length", ""))
        except ValueError:
            return self.fin(411)
        if not 0 < taille <= TAILLE:
            return self.fin(413)
        try:
            enregistrer(json.loads(self.rfile.read(taille)))
        except (ValueError, KeyError, TypeError, RecursionError):
            return self.fin(400)
        self.fin(204)

    def log_message(self, *_):
        pass  # pas de journal : il contiendrait des adresses IP


def afficher(en_json):
    c = base()
    lignes = c.execute("SELECT modele, nombre, premier, dernier FROM appareils ORDER BY nombre DESC, cle").fetchall()
    c.close()
    if en_json:
        print(json.dumps([{**json.loads(m), "nombre": n, "premier": p, "dernier": d} for m, n, p, d in lignes], ensure_ascii=False))
        return
    if not lignes:
        print("Aucun modèle signalé pour l'instant.")
    for m, n, _, dernier in lignes:
        m = json.loads(m)
        leds = sum(z[1] for z in m["zones"])
        reste = "" if m["direct"] else ", sans pilotage direct"
        print(f'{n:>4} x  {m["name"]} ({m["vendor"]})  {m["bus"]}  {m["kind"]}, {leds} LED{reste}, vu le {dernier}')


if __name__ == "__main__":
    if sys.argv[1:2] == ["liste"]:
        sys.stdout.reconfigure(encoding="utf-8")
        afficher(sys.argv[2:] == ["json"])
    else:
        base().close()
        ThreadingHTTPServer(("0.0.0.0", int(os.environ.get("PORT", "8080"))), Reponse).serve_forever()
