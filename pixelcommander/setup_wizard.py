"""First start: a small setup window (language, license, terminal, theme) shown before the main window."""
import os
import shutil
import subprocess
import sys

from . import __version__
from .config import config, IS_WINDOWS
from .i18n import LANGUAGES, set_language, tr
from .qt import QtCore, QtGui, QtWidgets, Qt, qexec
from .utils import apply_theme, installed_terminals

GITHUB_URL = "https://github.com/RandomPixelStudios/PixelCommander"
ACCENT = "#ff7a1a"
# raise to show the setup once more to everybody (older "setup_done" flags are ignored on purpose:
# a 2.0.0 test build marked upgraded 1.x configs as done without showing the setup)
SETUP_VERSION = 2

LICENSE_TEXT = """MIT License

Copyright (c) 2026 Random Pixel Studios

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated \
documentation files (the "Software"), to deal in the Software without restriction, including without limitation \
the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to \
permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of \
the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO \
THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE \
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, \
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE \
SOFTWARE."""

STYLE_TEMPLATE = """
QDialog#setup { background: palette(window); }
QLabel#title { font-size: 20pt; font-weight: 600; }
QLabel#subtitle { color: %(dim)s; font-size: 10.5pt; }
QLabel#small { color: %(dim)s; font-size: 8.5pt; }
QLabel#ai { color: %(a)s; font-size: 8pt; }
QFrame#card { border: 1px solid palette(mid); border-radius: 10px; background: palette(base); }
QFrame#card[selected="true"] { border: 2px solid %(a)s; }
QFrame#card:hover { border-color: %(a)s; }
QPushButton { padding: 7px 18px; border-radius: 8px; border: 1px solid palette(mid); background: palette(button); }
QPushButton:hover { border-color: %(a)s; }
QPushButton#primary { background: %(a)s; color: white; border: none; font-weight: 600; }
QPushButton#primary:hover { background: #ff8d3a; }
QPushButton#primary:disabled { background: palette(mid); color: %(dim)s; }
QPlainTextEdit { border: 1px solid palette(mid); border-radius: 8px; background: palette(base); padding: 6px; }
QCheckBox { spacing: 8px; }
"""


def make_style():
    pal = QtWidgets.QApplication.palette()
    t, b = pal.color(QtGui.QPalette.ColorRole.WindowText), pal.color(QtGui.QPalette.ColorRole.Window)
    dim = QtGui.QColor((t.red() * 6 + b.red() * 4) // 10, (t.green() * 6 + b.green() * 4) // 10,
                       (t.blue() * 6 + b.blue() * 4) // 10)
    return STYLE_TEMPLATE % {"a": ACCENT, "dim": dim.name()}


class Card(QtWidgets.QFrame):
    """Clickable rounded option tile."""
    clicked = QtCore.pyqtSignal()

    def __init__(self, title, sub="", note="", parent=None):
        super().__init__(parent)
        self.setObjectName("card")
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        lay = QtWidgets.QHBoxLayout(self)
        lay.setContentsMargins(14, 9, 14, 9)
        col = QtWidgets.QVBoxLayout()
        col.setSpacing(1)
        t = QtWidgets.QLabel(title)
        t.setStyleSheet("font-size: 11pt; font-weight: 600; background: transparent;")
        col.addWidget(t)
        if sub:
            s = QtWidgets.QLabel(sub)
            s.setObjectName("small")
            col.addWidget(s)
        lay.addLayout(col, 1)
        if note:
            n = QtWidgets.QLabel(note)
            n.setObjectName("ai")
            lay.addWidget(n, 0, Qt.AlignmentFlag.AlignVCenter)
        self.check = QtWidgets.QLabel("")
        self.check.setStyleSheet("color: %s; font-size: 13pt; font-weight: 700; background: transparent;" % ACCENT)
        lay.addWidget(self.check)

    def set_selected(self, on):
        self.setProperty("selected", "true" if on else "false")
        self.check.setText("✓" if on else "")
        self.style().unpolish(self)
        self.style().polish(self)

    def mousePressEvent(self, e):
        self.clicked.emit()
        super().mousePressEvent(e)


class SetupWizard(QtWidgets.QDialog):
    PAGES = 5

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setObjectName("setup")
        self.setWindowIcon(QtGui.QIcon(os.path.join(os.path.dirname(os.path.abspath(__file__)), "pixelcommander.png")))
        self.resize(560, 520)
        self.page = 0
        self.lang = "en"
        self.accepted_license = False
        self.terms = installed_terminals()
        # list is ordered modern-first, so the first one found is the best default (not the old xterm fallback)
        self.terminal = self.terms[0][0] if self.terms else ""
        self.theme = config.get("theme", "system") or "system"
        self.default_fm = False
        set_language(self.lang)
        self._root = QtWidgets.QVBoxLayout(self)
        self._root.setContentsMargins(28, 22, 28, 20)
        self._body = None
        self._build()

    # ------------------------------------------------------------ layout
    def _build(self):
        """(Re)build the whole window in the current language."""
        if self._body is not None:
            self._root.removeWidget(self._body)
            self._body.hide()
            self._body.setParent(None)
            self._body.deleteLater()
        self.setStyleSheet(make_style())
        self.setWindowTitle(tr("Welcome to PixelCommander"))
        self._body = QtWidgets.QWidget()
        lay = QtWidgets.QVBoxLayout(self._body)
        lay.setContentsMargins(0, 0, 0, 0)
        lay.setSpacing(14)
        dots = QtWidgets.QHBoxLayout()
        dots.addStretch(1)
        for i in range(self.PAGES):
            d = QtWidgets.QLabel()
            d.setFixedSize(26 if i == self.page else 8, 8)
            d.setStyleSheet("border-radius: 4px; background: %s;" % (ACCENT if i <= self.page else "palette(mid)"))
            dots.addWidget(d)
        dots.addStretch(1)
        lay.addLayout(dots)
        page = [self._page_language, self._page_license, self._page_terminal, self._page_theme,
                self._page_done][self.page]()
        lay.addWidget(page, 1)
        nav = QtWidgets.QHBoxLayout()
        self.back = QtWidgets.QPushButton(tr("Back"))
        self.back.setVisible(self.page > 0)
        self.back.clicked.connect(self._back)
        last = self.page == self.PAGES - 1
        self.next = QtWidgets.QPushButton(tr("Start PixelCommander") if last else tr("Next"))
        self.next.setObjectName("primary")
        self.next.setDefault(True)
        self.next.clicked.connect(self._next)
        self.next.setEnabled(self.page != 1 or self.accepted_license)
        nav.addWidget(self.back)
        nav.addStretch(1)
        nav.addWidget(self.next)
        lay.addLayout(nav)
        self._root.addWidget(self._body)
        self.next.setFocus()

    def _header(self, lay, title, sub):
        t = QtWidgets.QLabel(title)
        t.setObjectName("title")
        t.setWordWrap(True)
        lay.addWidget(t)
        s = QtWidgets.QLabel(sub)
        s.setObjectName("subtitle")
        s.setWordWrap(True)
        lay.addWidget(s)
        lay.addSpacing(6)

    def _cards(self, lay, items, current, on_pick):
        """items: [(value, title, sub, note)] as a scrollable list of cards."""
        box = QtWidgets.QWidget()
        bl = QtWidgets.QVBoxLayout(box)
        bl.setContentsMargins(0, 0, 4, 0)
        bl.setSpacing(8)
        cards = {}
        for value, title, sub, note in items:
            c = Card(title, sub, note)
            c.set_selected(value == current)
            c.clicked.connect(lambda v=value: on_pick(v))
            bl.addWidget(c)
            cards[value] = c
        bl.addStretch(1)
        sc = QtWidgets.QScrollArea()
        sc.setWidgetResizable(True)
        sc.setFrameShape(QtWidgets.QFrame.Shape.NoFrame)
        sc.setWidget(box)
        sc.setStyleSheet("QScrollArea, QScrollArea > QWidget > QWidget { background: transparent; }")
        lay.addWidget(sc, 1)
        return cards

    # ------------------------------------------------------------ pages
    def _page_language(self):
        w = QtWidgets.QWidget()
        lay = QtWidgets.QVBoxLayout(w)
        lay.setContentsMargins(0, 0, 0, 0)
        self._header(lay, tr("Welcome to PixelCommander"),
                     tr("Let's set up a few things. First, choose your language."))
        items = [(code, name, "", "" if verified else tr("translated by AI")) for code, name, verified in LANGUAGES]

        def pick(code):
            self.lang = code
            set_language(code)
            self._build()
        self._cards(lay, items, self.lang, pick)
        return w

    def _page_license(self):
        w = QtWidgets.QWidget()
        lay = QtWidgets.QVBoxLayout(w)
        lay.setContentsMargins(0, 0, 0, 0)
        self._header(lay, tr("License"), tr("PixelCommander is free and open source software under the MIT License."))
        t = QtWidgets.QPlainTextEdit(LICENSE_TEXT)
        t.setReadOnly(True)
        f = QtGui.QFontDatabase.systemFont(QtGui.QFontDatabase.SystemFont.FixedFont)
        f.setPointSizeF(max(8.0, f.pointSizeF() - 1))
        t.setFont(f)
        lay.addWidget(t, 1)
        note = QtWidgets.QLabel(tr("The software is provided \"as is\". The author is not responsible for any damage, "
                                   "data loss or other problems caused by using it. Please keep backups of "
                                   "important files."))
        note.setObjectName("small")
        note.setWordWrap(True)
        lay.addWidget(note)
        cb = QtWidgets.QCheckBox(tr("I accept the license and agree that the author is not liable for any damage"))
        cb.setChecked(self.accepted_license)

        def toggled(on):
            self.accepted_license = on
            self.next.setEnabled(on)
        cb.toggled.connect(toggled)
        lay.addWidget(cb)
        return w

    def _page_terminal(self):
        w = QtWidgets.QWidget()
        lay = QtWidgets.QVBoxLayout(w)
        lay.setContentsMargins(0, 0, 0, 0)
        self._header(lay, tr("Terminal"), tr("Which terminal should \"Open terminal\" start?"))
        if not self.terms:
            lbl = QtWidgets.QLabel(tr("No known terminal was found. You can enter one later under Configuration → "
                                      "Settings."))
            lbl.setWordWrap(True)
            lay.addWidget(lbl)
            lay.addStretch(1)
            return w
        items = [(cmd, name, cmd, "") for cmd, name in self.terms]
        holder = {}

        def pick(cmd):
            self.terminal = cmd
            for v, c in holder["cards"].items():
                c.set_selected(v == cmd)
        holder["cards"] = self._cards(lay, items, self.terminal, pick)
        if not IS_WINDOWS:
            n = QtWidgets.QLabel(tr("Found %d installed terminal(s).") % len(self.terms))
            n.setObjectName("small")
            lay.addWidget(n)
        return w

    def _page_theme(self):
        w = QtWidgets.QWidget()
        lay = QtWidgets.QVBoxLayout(w)
        lay.setContentsMargins(0, 0, 0, 0)
        self._header(lay, tr("Appearance"), tr("Choose a theme. You can change it any time in the settings."))
        items = [("system", tr("System"), tr("Follow the look of your desktop"), ""),
                 ("light", tr("Light"), tr("Bright and clear"), ""),
                 ("dark", tr("Dark"), tr("Easy on the eyes"), "")]

        def pick(v):
            self.theme = v
            apply_theme(v)
            self._build()
        self._cards(lay, items, self.theme, pick)
        return w

    def _page_done(self):
        w = QtWidgets.QWidget()
        lay = QtWidgets.QVBoxLayout(w)
        lay.setContentsMargins(0, 0, 0, 0)
        self._header(lay, tr("You're all set!"), tr("PixelCommander is ready to use."))
        star = Card(tr("★ Star PixelCommander on GitHub"), tr("Do you like the app? A star helps a lot!"))
        star.clicked.connect(lambda: QtGui.QDesktopServices.openUrl(QtCore.QUrl(GITHUB_URL)))
        lay.addWidget(star)
        bugs = Card(tr("Found a bug or have an idea?"), tr("Please report all bugs and wishes on GitHub."))
        bugs.clicked.connect(lambda: QtGui.QDesktopServices.openUrl(QtCore.QUrl(GITHUB_URL + "/issues")))
        lay.addWidget(bugs)
        lay.addSpacing(6)
        if default_fm_supported():
            cb = QtWidgets.QCheckBox(tr("Make PixelCommander my default file manager"))
            cb.setChecked(self.default_fm)
            cb.toggled.connect(lambda on: setattr(self, "default_fm", on))
            lay.addWidget(cb)
            n = QtWidgets.QLabel(tr("Folders opened from other apps will then open in PixelCommander."))
            n.setObjectName("small")
            n.setWordWrap(True)
            lay.addWidget(n)
        lay.addStretch(1)
        v = QtWidgets.QLabel("PixelCommander %s" % __version__)
        v.setObjectName("small")
        v.setAlignment(Qt.AlignmentFlag.AlignRight)
        lay.addWidget(v)
        return w

    # ------------------------------------------------------------ navigation
    def _back(self):
        if self.page > 0:
            self.page -= 1
            self._build()

    def _next(self):
        if self.page == 1 and not self.accepted_license:
            return
        if self.page < self.PAGES - 1:
            self.page += 1
            self._build()
            return
        self._finish()

    def _finish(self):
        config["language"] = self.lang
        config["license_accepted"] = True
        if self.terminal:
            config["terminal"] = self.terminal
        config["theme"] = self.theme
        config["setup_done"] = True
        config["setup_version"] = SETUP_VERSION
        config.save()
        if self.default_fm:
            ok, msg = set_default_file_manager()
            if not ok:
                QtWidgets.QMessageBox.warning(self, tr("Default file manager"), msg)
        self.accept()


# ---------------------------------------------------------------- default file manager

def default_fm_supported():
    if IS_WINDOWS:
        return bool(getattr(sys, "frozen", False))  # needs the installed PixelCommander.exe
    return bool(shutil.which("xdg-mime"))


def _launch_command():
    """Command line that starts this installation of PixelCommander."""
    if os.environ.get("APPIMAGE"):
        return [os.environ["APPIMAGE"]]
    if getattr(sys, "frozen", False):
        return [sys.executable]
    if shutil.which("pixelcommander"):
        return [shutil.which("pixelcommander")]
    pkg_parent = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    return ["env", "PYTHONPATH=" + pkg_parent, sys.executable, "-m", "pixelcommander"]


def set_default_file_manager():
    """Register PixelCommander as handler for folders. Returns (ok, message)."""
    if IS_WINDOWS:
        return _set_default_windows()
    data = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
    dirs = [data] + (os.environ.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share").split(":")
    desktop = "pixelcommander.desktop"
    if not any(os.path.exists(os.path.join(d, "applications", desktop)) for d in dirs):
        # AppImage / run from source: create our own launcher entry
        import shlex
        os.makedirs(os.path.join(data, "applications"), exist_ok=True)
        icon = os.path.join(os.path.dirname(os.path.abspath(__file__)), "pixelcommander.png")
        with open(os.path.join(data, "applications", desktop), "w", encoding="utf-8") as fh:
            fh.write("[Desktop Entry]\nType=Application\nName=PixelCommander\nComment=Two-panel file manager\n"
                     "Exec=%s %%F\nIcon=%s\nTerminal=false\nCategories=System;FileTools;FileManager;\n"
                     "MimeType=inode/directory;\n" % (" ".join(shlex.quote(x) for x in _launch_command()), icon))
    try:
        subprocess.run(["xdg-mime", "default", desktop, "inode/directory"], check=True, timeout=15,
                       capture_output=True)
        return True, ""
    except (OSError, subprocess.SubprocessError) as e:
        return False, tr("Could not set the default file manager:") + "\n" + str(e)


def _set_default_windows():
    import winreg
    exe = sys.executable
    cmd = '"%s" "%%1"' % exe
    try:
        for cls in ("Directory", "Drive"):
            base = r"Software\Classes\%s\shell" % cls
            with winreg.CreateKey(winreg.HKEY_CURRENT_USER, base) as k:
                winreg.SetValueEx(k, "", 0, winreg.REG_SZ, "PixelCommander")
            with winreg.CreateKey(winreg.HKEY_CURRENT_USER, base + r"\PixelCommander") as k:
                winreg.SetValueEx(k, "", 0, winreg.REG_SZ, tr("Open in PixelCommander"))
                winreg.SetValueEx(k, "Icon", 0, winreg.REG_SZ, exe)
            with winreg.CreateKey(winreg.HKEY_CURRENT_USER, base + r"\PixelCommander\command") as k:
                winreg.SetValueEx(k, "", 0, winreg.REG_SZ, cmd)
        return True, ""
    except OSError as e:
        return False, tr("Could not set the default file manager:") + "\n" + str(e)


def run_if_needed():
    """Show the setup on the very first start. Returns False if the user closed it (then the app quits)."""
    if (config.get("setup_version") or 0) >= SETUP_VERSION:
        return True
    w = SetupWizard()
    return qexec(w) == 1
