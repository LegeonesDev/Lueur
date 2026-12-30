"""Essai du serveur, sans réseau extérieur : python essai.py"""
import copy, http.client, json, os, subprocess, sys, tempfile, time

d = tempfile.mkdtemp()
env = {**os.environ, "BASE": os.path.join(d, "a.db"), "PORT": "8799", "ADRESSE": "127.0.0.1"}
ici = os.path.join(os.path.dirname(os.path.abspath(__file__)), "serveur.py")
p = subprocess.Popen([sys.executable, ici], env=env)
BON = {"lueur": "0.3.0", "appareils": [{"name": "Razer Huntsman", "vendor": "Razer", "kind": "clavier", "bus": "1532:0226", "direct": True, "zones": [["Clavier", 104]], "modes": ["Direct"]}]}


def envoi(corps, chemin="/api/appareils", adresse=None, n=[0]):
    n[0] += 1  # une adresse neuve à chaque fois, sauf pour essayer le frein
    c = http.client.HTTPConnection("127.0.0.1", 8799, timeout=15)
    c.request("POST", chemin, corps if isinstance(corps, (str, bytes)) else json.dumps(corps), {"X-Real-Ip": adresse or f"10.0.0.{n[0]}"})
    return c.getresponse().status


def stats():
    c = http.client.HTTPConnection("127.0.0.1", 8799, timeout=15)
    c.request("GET", "/api/stats")
    return json.loads(c.getresponse().read())


def variante(**k):
    v = copy.deepcopy(BON)
    v["appareils"][0].update(k)
    return v


try:
    for _ in range(50):
        try:
            http.client.HTTPConnection("127.0.0.1", 8799, timeout=1).connect()
            break
        except OSError:
            time.sleep(0.1)
    assert envoi(BON) == 204 and envoi(BON) == 204
    assert envoi(variante(serial="SECRET", name="Autre")) == 204
    assert envoi(variante(name="a\x1b[31m" + "a" * 90, modes=["m"] * 65)) == 204
    mauvais = ["", "x", "[]", "{}", "[" * 5000, {"appareils": 3}, variante(name=""), variante(name=3), variante(bus="192.168.1.2"), variante(bus=None),
               variante(direct=1), variante(zones=[["Z", -1]]), variante(zones=[["Z"]]), variante(modes="Direct")]
    for m in mauvais:
        assert envoi(m) in (400, 413), m
    assert envoi("a" * 70000) == 413
    assert envoi(BON, "/autre") == 404
    vu = json.loads(subprocess.check_output([sys.executable, ici, "liste", "json"], env=env))
    assert [(v["name"], v["nombre"]) for v in vu] == [("Razer Huntsman", 2), ("Autre", 1), ("a [31m" + "a" * 74, 1)], vu
    assert len(vu[2]["modes"]) == 64
    assert "SECRET" not in json.dumps(vu)
    # votes : seulement les réponses prévues
    vote = lambda corps, **k: envoi(corps, "/api/vote", **k)
    assert stats()["votants"] == 0
    assert vote({"marques": ["Corsair", "MSI", "Corsair"], "carte": ["MSI"], "logiciel": ["iCUE"]}) == 204
    assert vote({"marques": ["Corsair"]}) == 204
    for m in ["", "[]", {}, {"marques": []}, {"marques": ["<b>"]}, {"marques": "MSI"}, {"votes": ["total"]}, {"carte": ["MSI", "ASUS"]}, {"marques": [3]}, {"marques": [["MSI"]]}]:
        assert vote(m) in (400, 413), m
    s = stats()
    assert s["votants"] == 2 and s["votes"] == {"marques": {"Corsair": 2, "MSI": 1}, "carte": {"MSI": 1}, "logiciel": {"iCUE": 1}}, s
    # la page ne montre que des marques connues, jamais le texte reçu
    assert s["signales"] == {"Razer": 4}, s
    assert envoi(variante(name="Lampe <script>", vendor="Inconnu")) == 204 and stats()["signales"] == {"Razer": 4, "autre": 1}
    assert [vote({"carte": ["ASUS"]}, adresse="1.2.3.4") for _ in range(6)] == [204] * 5 + [429]
    assert vote({"carte": ["ASUS"]}, adresse="1.2.3.5") == 204
    assert [envoi(BON, adresse="1.2.3.4") for _ in range(7)] == [204] * 6 + [429]
    print(subprocess.check_output([sys.executable, ici, "liste"], env=env).decode())
    print("OK")
finally:
    p.kill()
