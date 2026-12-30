"""Fabrique index.html et en.html à partir de page.html.

    python construire.py <dossier de sortie>

[[français||anglais]] : chaque page garde sa langue. La version, la taille et les notes
viennent de version.json, lu par Caddy à chaque visite : publier ne refait pas la page.
"""
import hashlib
import html
import re
import shutil
import sys
from pathlib import Path

ICI = Path(__file__).parent
MARQUES = """A4Tech, Acer, Alienware, AMD, Anne Pro, AOC, Arctic, ASRock, ASUS, Cherry, Colorful, Cooler Master, Corsair,
Cougar, Creative, Crucial, Das Keyboard, Ducky, Dygma, Edifier, EK, Elgato, EVGA, Fractal Design, Framework, Galax, Gigabyte, Govee,
HP Omen, HYTE, HyperX, Intel, Keychron, Kingston, Lenovo, LG, Lian Li, LIFX, Logitech, Mountain, MSI, Nanoleaf, NVIDIA, NZXT,
Palit, Patriot, Philips Hue, Philips Wiz, PNY, PowerColor, QMK, Razer, Redragon, Roccat, Sapphire, Seagate, SteelSeries,
T-Force, Thermaltake, Thrustmaster, Trust, Turtle Beach, ViewSonic, Wooting, XPG, Yeelight, Zotac""".replace("\n", " ").split(", ")
# relevé matériel de Steam, novembre 2026 : à changer ici et dans page.html
GRAPHES = [
    ("[[Carte graphique, les six premières||Graphics card, top six]]", [("RTX 5070", 3.68), ("RTX 3060", 3.57), ("[[RTX 4060 portable||RTX 4060 Laptop]]", 3.41), ("RTX 4060", 3.25), ("RTX 3050", 3.07), ("RTX 5060", 3.01)]),
    ("[[Mémoire||Memory]]", [("[[8 Go||8 GB]]", 7.26), ("[[16 Go||16 GB]]", 41.39), ("[[32 Go||32 GB]]", 37.38), ("[[64 Go||64 GB]]", 3.98)]),
    ("[[Processeur||Processor]]", [("Intel", 53.11), ("AMD", 46.89)]),
    ("Windows", [("Windows 11", 73.17), ("Windows 10", 20.28)]),
]


def graphe(titre, lignes):
    haut = max(v for _, v in lignes)
    corps = "".join(
        f'<tr><th scope="row">{nom}</th><td><i style="--part:{v / haut:.3f}"></i><span>[[{f"{v:.1f}".replace(".", ",")} %||{v:.1f}%]]</span></td></tr>'
        for nom, v in lignes
    )
    return f'<table class="barres"><caption>{titre}</caption><tbody>{corps}</tbody></table>'


def espaces(texte):
    """Espaces insécables du français, hors des balises et des accolades de Caddy."""
    morceaux = re.split(r"(<[^>]*>|\{\{.*?\}\})", texte)
    for i in range(0, len(morceaux), 2):
        morceaux[i] = re.sub(r" (?=»)| (?=[:;?!%](?:\s|$))|(?<=«) ", "\u00a0", morceaux[i])
        morceaux[i] = re.sub(r"(?<=\d) (?=(?:Mo|°C|h)\b)", "\u00a0", morceaux[i])
    return "".join(morceaux)


def construire(sortie):
    shutil.copytree(ICI / "public", sortie, dirs_exist_ok=True)
    page = (ICI / "page.html").read_text("utf-8")
    page = page.replace("{{MARQUES}}", "".join(f"<li>{html.escape(m)}</li>" for m in MARQUES))
    page = page.replace("{{GRAPHES}}", "".join(graphe(*g) for g in GRAPHES))

    def empreinte(m):
        # un fichier changé change d'adresse : les navigateurs peuvent garder les autres
        return f'{m[1]}?v={hashlib.sha256((sortie / m[2]).read_bytes()).hexdigest()[:10]}"'

    for langue, nom in enumerate(["index.html", "en.html"]):
        texte = re.sub(r"\[\[(.*?)\|\|(.*?)\]\]", lambda m: m[langue + 1], page, flags=re.S)
        if "[[" in texte or "||" in texte or "]]" in texte:
            raise SystemExit(f"{nom} : un marqueur de langue est mal fermé")
        texte = re.sub(r'((?:src|href)="/((?!telecharger)[\w./-]+\.(?:css|js|png|webp)))"', empreinte, texte)
        (sortie / nom).write_text(espaces(texte) if langue == 0 else texte, "utf-8", newline="\n")


if __name__ == "__main__":
    construire(Path(sys.argv[1]))
