"""Persistent configuration stored as JSON in ~/.config/pixelcommander/config.json."""
import json
import os
import shutil
import sys

IS_WINDOWS = os.name == "nt"
# Windows portable build: settings live next to the .exe when a "portable" marker file is there
_EXE_DIR = os.path.dirname(sys.executable) if getattr(sys, "frozen", False) else ""
PORTABLE = bool(_EXE_DIR) and os.path.exists(os.path.join(_EXE_DIR, "portable"))
if PORTABLE:
    CONFIG_DIR = os.path.join(_EXE_DIR, "settings")
elif IS_WINDOWS:
    CONFIG_DIR = os.path.join(os.environ.get("APPDATA") or os.path.expanduser("~"), "pixelcommander")
else:
    CONFIG_DIR = os.path.join(os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config"), "pixelcommander")
CONFIG_FILE = os.path.join(CONFIG_DIR, "config.json")
_OLD_CONFIG_DIR = os.path.join(os.path.dirname(CONFIG_DIR), "speedcommander")
if not os.path.exists(CONFIG_DIR) and os.path.isdir(_OLD_CONFIG_DIR):
    # renamed from SpeedCommander: take over the old settings
    try:
        shutil.copytree(_OLD_CONFIG_DIR, CONFIG_DIR)
    except OSError:
        pass


def _first_installed(candidates, fallback):
    for c in candidates:
        if shutil.which(c.split()[0]):
            return c
    return fallback


DEFAULT_BUTTONS = [
    ["cm_RereadSource", "view-refresh", "Refresh"],
    ["cm_BriefView", "view-list-details", "Brief view"],
    ["cm_FullView", "view-list-text", "Full view"],
    ["cm_ThumbnailsView", "view-list-icons", "Thumbnails"],
    ["cm_TreeView", "view-list-tree", "Folder tree"],
    ["-", "", ""],
    ["cm_SelectAll", "edit-select-all", "Mark all"],
    ["cm_InvertSelection", "edit-select-invert", "Invert selection"],
    ["-", "", ""],
    ["cm_PackFiles", "package-x-generic", "Pack"],
    ["cm_UnpackFiles", "archive-extract", "Unpack"],
    ["-", "", ""],
    ["cm_SearchFor", "edit-find", "Find files"],
    ["cm_MultiRenameFiles", "edit-rename", "Multi-rename"],
    ["cm_CompareDirs", "view-split-left-right", "Compare folders"],
    ["cm_SyncDirs", "folder-sync", "Synchronize folders"],
    ["cm_CompareFilesByContent", "document-compare", "Compare by content"],
    ["-", "", ""],
    ["cm_OpenTerminal", "utilities-terminal", "Open terminal"],
    ["cm_ConfigShowHidden", "view-hidden", "Hidden files"],
    ["cm_Config", "preferences-system", "Settings"],
]

OLD_DEFAULT_BUTTONS = [list(b) for b in DEFAULT_BUTTONS]

DEFAULT_BUTTONS = [
    ["cm_RereadSource", "", "Refresh"],
    ["-", "", ""],
    ["cm_BriefView", "", "Brief view"],
    ["cm_FullView", "", "Full view"],
    ["cm_ThumbnailsView", "", "Thumbnails"],
    ["cm_TreeView", "", "Folder tree"],
    ["cm_QuickView", "", "Quick view"],
    ["-", "", ""],
    ["cm_View", "", "View"],
    ["cm_Edit", "", "Edit"],
    ["cm_Copy", "", "Copy"],
    ["cm_RenMov", "", "Move/rename"],
    ["cm_MkDir", "", "New folder"],
    ["cm_Delete", "", "Delete"],
    ["-", "", ""],
    ["cm_SelectAll", "", "Mark all"],
    ["cm_InvertSelection", "", "Invert selection"],
    ["cm_CopyNamesToClip", "", "Copy file names"],
    ["-", "", ""],
    ["cm_PackFiles", "", "Pack"],
    ["cm_UnpackFiles", "", "Unpack"],
    ["-", "", ""],
    ["cm_SearchFor", "", "Find files"],
    ["cm_MultiRenameFiles", "", "Multi-rename"],
    ["cm_CompareDirs", "", "Compare folders"],
    ["cm_SyncDirs", "", "Synchronize folders"],
    ["cm_CompareFilesByContent", "", "Compare by content"],
    ["cm_CalcSpace", "", "Calculate occupied space"],
    ["-", "", ""],
    ["cm_DirHotlist", "", "Folder hotlist"],
    ["cm_SwapPanels", "", "Swap panels"],
    ["cm_TargetEqualSource", "", "Target = source"],
    ["cm_OpenNewTab", "", "New tab"],
    ["-", "", ""],
    ["cm_ConnectNetwork", "", "FTP/network connection"],
    ["cm_DisconnectNetwork", "", "Disconnect"],
    ["-", "", ""],
    ["cm_OpenTerminal", "", "Open terminal"],
    ["cm_ConfigShowHidden", "", "Hidden files"],
    ["cm_Config", "", "Settings"],
]

DEFAULTS = {
    "show_hidden": False,
    "dirs_first": True,
    "confirm_delete": True,
    "use_trash": True,
    "confirm_overwrite": True,
    "quicksearch_mode": "alt",  # letters | ctrlalt | alt
    "editor": "",
    "viewer": "",  # empty = internal Lister
    "terminal": "",
    "font_family": "",
    "font_size": 0,
    "date_format": "yyyy-MM-dd HH:mm",
    "size_format": "bytes",  # bytes | dynamic
    "show_buttonbar": True,
    "show_drivebar": True,
    "show_cmdline": True,
    "show_fkeys": True,
    "show_tabs_always": False,
    "show_icons": True,
    "mark_with_right_mouse": False,
    "geometry": None,
    "splitter": None,
    "left": {"tabs": [], "active": 0},
    "right": {"tabs": [], "active": 0},
    "active_panel": "left",
    "hotlist": [],
    "cmd_history": [],
    "search_history": [],
    "rename_history": [],
    "buttons": DEFAULT_BUTTONS,
    "user_hotkeys": {},
    "columns": [260, 60, 100, 130, 90],
    # added in 1.1
    "show_drivebuttons": True,
    "show_dotdot": True,
    "natural_sort": True,
    "case_sensitive_sort": False,
    "alt_rows": False,
    "col_ext": True,
    "col_size": True,
    "col_date": True,
    "col_attr": True,
    "theme": "system",
    "color_mark": "",
    "color_text": "",
    "color_bg": "",
    "color_cursor": "",
    "color_cursor_text": "",
    "confirm_exit": False,
    "check_updates_on_start": True,
    "confirm_drop": True,
    "dblclick_up": True,
    "space_moves_down": True,
    "use_internal_editor": True,
    "editor_wrap": False,
    "editor_line_numbers": True,
    "editor_tab_width": 4,
    "editor_font_size": 0,
    "lister_wrap": True,
    "start_left": "",
    "start_right": "",
    "drive_letters": {},
    # added in 1.2
    "qs_mode_v2": False,
    "qs_show_dialog": True,
    "qs_match_begin": True,
    "qs_match_end": False,
    "qs_filter": False,
    "qs_kind": "both",
    "select_all_dirs": True,
    "select_group_dirs": False,
    "plusminus_main": True,
}


class Config(dict):
    def __init__(self):
        super().__init__(json.loads(json.dumps(DEFAULTS)))
        self.load()
        if not self.get("qs_alt_only"):
            # 1.3: quick search only with Alt+letters by default
            self["quicksearch_mode"] = "alt"
            self["qs_alt_only"] = True
        if [list(b) for b in self.get("buttons", [])] == OLD_DEFAULT_BUTTONS:
            # untouched old button bar: switch to the new, larger default set
            self["buttons"] = json.loads(json.dumps(DEFAULT_BUTTONS))
        if not self.get("qs_tc_dialog"):
            # 1.4: like Total Commander, Alt+letters shows the search box below the panel
            self["qs_show_dialog"] = True
            self["qs_tc_dialog"] = True
        if IS_WINDOWS:
            if not self.get("editor"):
                self["editor"] = "notepad"
            if not self.get("terminal"):
                self["terminal"] = "cmd"
        if not self.get("editor"):
            self["editor"] = _first_installed(
                ["gnome-text-editor", "gedit", "kate", "kwrite", "mousepad", "xed", "pluma", "featherpad",
                 "geany", "code"], "xdg-open")
        if not self.get("terminal"):
            self["terminal"] = _first_installed(
                ["x-terminal-emulator", "gnome-terminal", "konsole", "xfce4-terminal", "mate-terminal",
                 "tilix", "kitty", "alacritty", "lxterminal", "xterm"], "xterm")

    def load(self):
        try:
            with open(CONFIG_FILE, "r", encoding="utf-8") as fh:
                data = json.load(fh)
            if isinstance(data, dict):
                if data and "setup_done" not in data:
                    data["setup_done"] = True  # existing installation (before 2.0): no first-start setup
                self.update(data)
        except (OSError, ValueError):
            pass

    def save(self):
        try:
            os.makedirs(CONFIG_DIR, exist_ok=True)
            tmp = CONFIG_FILE + ".tmp"
            with open(tmp, "w", encoding="utf-8") as fh:
                json.dump(self, fh, indent=1, ensure_ascii=False)
            os.replace(tmp, CONFIG_FILE)
        except OSError:
            pass

    def push_history(self, key, value, limit=50):
        if not value:
            return
        hist = [h for h in self.get(key, []) if h != value]
        hist.insert(0, value)
        self[key] = hist[:limit]


config = Config()
