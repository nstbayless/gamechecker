"""Helpers for game names in the No-Intro / Redump style: "Title (Region) (Other tags)"."""
import re
import unicodedata

_REGIONS = {
    "usa": "USA", "us": "USA", "u": "USA", "europe": "Europe", "euro": "Europe", "e": "Europe",
    "japan": "Japan", "j": "Japan", "world": "World", "w": "World", "ue": "USA, Europe", "ju": "Japan, USA",
    "jue": "World", "korea": "Korea", "k": "Korea", "china": "China", "asia": "Asia", "taiwan": "Taiwan",
    "hong kong": "Hong Kong", "brazil": "Brazil", "australia": "Australia", "germany": "Germany",
    "france": "France", "spain": "Spain", "italy": "Italy", "uk": "UK", "canada": "Canada",
    "netherlands": "Netherlands", "sweden": "Sweden", "russia": "Russia", "scandinavia": "Scandinavia",
}
_NUMERALS = {"ii": "2", "iii": "3", "iv": "4", "v": "5", "vi": "6", "vii": "7", "viii": "8"}
_VARIANT = re.compile(r"\b(beta|proto|prototype|demo|sample|hack|pirate|virtual console|aftermarket|unl|promo|"
                      r"debug|alt|kiosk|preview|program|switch online|collection|classic mini|gamecube)\b", re.I)


_REV = re.compile(r"\s+(Rev \w+)(?=$|, The$)")  # some lists put it before the tags: "Star Fox Rev 2 (USA)"
_DUMP_FLAG = re.compile(r"\[(h|t|p|b|o|f|tr|T[-+]|cr)\b[^\]]*\]|\[[htpbof]\d+[^\]]*\]")  # "[h1]", "[T-En by X]"


def _untagged(name):
    return re.sub(r"\s*[(\[][^)\]]*[)\]]", "", name or "").strip()


def tags(name):
    rev = _REV.search(_untagged(name))
    return ([rev[1]] if rev else []) + re.findall(r"[(\[]([^)\]]*)[)\]]", name or "")


def title(name):
    """The name without its tags."""
    return _REV.sub("", _untagged(name))


def of_file(stem):
    """The name in a file name without what collectors add: "0056 - Name", "Name # NES"."""
    return re.sub(r"^\d{4} - |\s+#\s.*$", "", stem)


def regions(name):
    """["USA", ...] from the tags of a game or file name."""
    for tag in tags(name):
        found = []
        for part in tag.split(","):
            part = part.strip().lower()
            # arcade tags run on: "(World ver 3)", "(Euro v1.5, 92.12.07)"
            hit = _REGIONS.get(part) or next(
                (v for k, v in _REGIONS.items() if len(k) > 1 and re.match(re.escape(k) + r"\b", part)), None)
            if hit:
                found += hit.split(", ")
        if found:
            return list(dict.fromkeys(found))
    return []


def compatible(a, b):
    """Could these two region lists describe the same release? Unknown is compatible."""
    return not a or not b or "World" in a or "World" in b or bool(set(a) & set(b))


def is_unofficial(name):
    """A hack, translation, pirate copy or faulty dump."""
    return bool(_DUMP_FLAG.search(name) or re.search(r"\b(pirate|hack)\b", " ".join(tags(name)), re.I))


def is_variant(name):
    """Beta, demo, hack, re-release ...: not what a bare title refers to."""
    return is_unofficial(name) or bool(_VARIANT.search(" ".join(tags(name))))


def key(name):
    """Comparison key: case, punctuation, accents, "The" and II/2 do not matter."""
    t = unicodedata.normalize("NFKD", title(name)).encode("ascii", "ignore").decode().lower().replace("&", " and ")
    words = re.findall(r"[a-z0-9]+", t.replace("'", ""))
    return "".join(_NUMERALS.get(w, w) for w in words if w != "the")


def slug(name):
    t = unicodedata.normalize("NFKD", name).encode("ascii", "ignore").decode().lower().replace("'", "")
    return re.sub(r"[^a-z0-9]+", "-", t).strip("-") or "unnamed"
