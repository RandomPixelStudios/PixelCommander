"""Translations: tr("English text") returns the text in the chosen language (modules lang_<code>.py, keyed by English).

Plain Python modules so every package format (deb, Arch, Flatpak, PyInstaller) ships them without extra rules."""
import importlib

# code, native name, verified by a human (False = machine translated, marked "translated by AI")
LANGUAGES = [
    ("en", "English", True),
    ("de", "Deutsch", True),
    ("es", "Español", False),
    ("pt", "Português", False),
]

_state = {"lang": None, "table": {}}


def _load(code):
    if code == "en":
        return {}
    try:
        return dict(importlib.import_module("%s.lang_%s" % (__package__, code)).T)
    except (ImportError, AttributeError):
        return {}


def set_language(code):
    if code not in {c for c, _n, _v in LANGUAGES}:
        code = "en"
    _state["lang"] = code
    _state["table"] = _load(code)


def language():
    if _state["lang"] is None:
        from .config import config
        set_language(config.get("language") or "en")
    return _state["lang"]


def tr(text):
    """Translate an English UI string; anything that is not a known string comes back unchanged."""
    if not isinstance(text, str) or not text:
        return text
    language()
    return _state["table"].get(text, text)
