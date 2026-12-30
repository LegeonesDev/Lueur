"""Compte les modèles signalés par Lueur (src/share.rs) et les votes du site.

Aucune adresse IP, date précise ou identifiant de PC n'est gardé : une ligne par
modèle ou par réponse, avec un nombre. L'adresse ne sert qu'à freiner les abus, en
mémoire, quelques minutes. Bibliothèque standard seulement.

    python serveur.py                écoute sur le port 8080
    python serveur.py liste [json]   affiche les modèles, les plus signalés d'abord
"""
import json
import os
import re
import sqlite3
import sys
import threading
import time
from collections import deque
from datetime import date
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

BASE = os.environ.get("BASE", "/donnees/appareils.db")
TAILLE = 64 * 1024
MODELES = 5000  # au-delà, on ne garde plus de nouveaux modèles
# réponses acceptées : rien d'autre n'entre dans la base ni ne sort sur la page
MARQUES = ("ASRock ASUS Arctic Corsair G.Skill Gigabyte HyperX Keychron Kingston Logitech MSI NZXT Razer SteelSeries Thermaltake".split()
           + ["be quiet!", "Cooler Master", "Lian Li"])
QUESTIONS = {
    "marques": set(MARQUES) | {"autre"},
    "carte": {"ASRock", "ASUS", "Gigabyte", "MSI", "autre"},
    "logiciel": {"iCUE", "SignalRGB", "Armoury Crate", "Synapse", "G HUB", "MSI Center", "CAM", "OpenRGB", "autre", "aucun"},
}
UNIQUES = {"carte", "logiciel"}
# par adresse : nombre d'envois permis, et sur combien de secondes
FREINS = {"/api/appareils": (6, 60), "/api/vote": (5, 3600)}
BUS = re.compile(r"(?:[0-9a-f]{4}:[0-9a-f]{4}|I2C 0x[0-9a-f]{0,2})")


def base():
    c = sqlite3.connect(BASE, timeout=10)
    c.execute(
        "CREATE TABLE IF NOT EXISTS appareils (cle TEXT PRIMARY KEY, modele TEXT NOT NULL,"
        " nombre INTEGER NOT NULL, premier TEXT NOT NULL, dernier TEXT NOT NULL)"
    )
    c.execute("CREATE TABLE IF NOT EXISTS votes (question TEXT, choix TEXT, nombre INTEGER NOT NULL, PRIMARY KEY (question, choix))")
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


def voter(recu):
    """Un vote : une liste par question. « votes » / « total » compte les votants."""
    if not isinstance(recu, dict) or not recu or not set(recu) <= set(QUESTIONS):
        raise ValueError("vote")
    choix = [("votes", "total")]
    for question, reponses in recu.items():
        reponses = set(map(texte, liste(reponses)))
        if not reponses or not reponses <= QUESTIONS[question] or (question in UNIQUES and len(reponses) > 1):
            raise ValueError("vote")
        choix += [(question, r) for r in reponses]
    c = base()
    try:
        with c:
            c.executemany("INSERT INTO votes VALUES (?, ?, 1) ON CONFLICT DO UPDATE SET nombre = nombre + 1", choix)
    finally:
        c.close()


def marque(vendeur, nom):
    """Marque connue, ou « autre » : le texte reçu n'est jamais montré sur le site."""
    lu = f"{vendeur} {nom}".lower()
    return next((m for m in MARQUES if m.lower() in lu), "autre")


def statistiques():
    c = base()
    try:
        votes = {q: {} for q in QUESTIONS}
        total = 0
        for question, choix, nombre in c.execute("SELECT question, choix, nombre FROM votes"):
            if question == "votes":
                total = nombre
            elif choix in QUESTIONS.get(question, ()):
                votes[question][choix] = nombre
        signales = {}
        for m, nombre in c.execute("SELECT modele, nombre FROM appareils"):
            m = json.loads(m)
            nom = marque(m["vendor"], m["name"])
            signales[nom] = signales.get(nom, 0) + nombre
    finally:
        c.close()
    return {"votants": total, "votes": votes, "signales": signales}


class Frein:
    """Limite les envois d'une même adresse, sans rien écrire."""

    def __init__(self):
        self.vus, self.verrou = {}, threading.Lock()

    def passe(self, chemin, adresse):
        permis, duree = FREINS[chemin]
        maintenant = time.monotonic()
        with self.verrou:
            if len(self.vus) > 10000:
                self.vus.clear()
            file = self.vus.setdefault((chemin, adresse), deque())
            while file and maintenant - file[0] > duree:
                file.popleft()
            if len(file) >= permis:
                return False
            file.append(maintenant)
            return True


class Reponse(BaseHTTPRequestHandler):
    timeout = 10
    server_version = "Lueur"
    sys_version = ""
    frein = Frein()

    def fin(self, code):
        self.send_response(code)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_GET(self):
        if self.path != "/api/stats":
            return self.fin(200 if self.path == "/sante" else 404)
        corps = json.dumps(statistiques(), ensure_ascii=False).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(corps)))
        self.send_header("Cache-Control", "max-age=30")
        self.end_headers()
        self.wfile.write(corps)

    def do_POST(self):
        if self.path not in FREINS:
            return self.fin(404)
        try:
            taille = int(self.headers.get("Content-Length", ""))
        except ValueError:
            return self.fin(411)
        if not 0 < taille <= TAILLE:
            return self.fin(413)
        try:
            recu = json.loads(self.rfile.read(taille))
            # l'adresse vient de Traefik, seul chemin jusqu'ici
            if not self.frein.passe(self.path, self.headers.get("X-Real-Ip", self.client_address[0])):
                return self.fin(429)
            (voter if self.path == "/api/vote" else enregistrer)(recu)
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
        ThreadingHTTPServer((os.environ.get("ADRESSE", "0.0.0.0"), int(os.environ.get("PORT", "8080"))), Reponse).serve_forever()
