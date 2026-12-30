//! The command table (internal cm_ command ids), menus, F-key bar and default buttons.

/// (command, English label, default shortcut, menu)
pub const COMMANDS: &[(&str, &str, &str, &str)] = &[
    ("cm_View", "View (Lister, read-only)", "F3", "files"), ("cm_ViewExternal", "View with external program", "Alt+F3", "files"),
    ("cm_ImageView", "Image viewer", "Shift+F3", "files"), ("cm_Edit", "Edit (editor)", "F4", "files"), ("cm_EditNewFile", "Edit new file", "Shift+F4", "files"),
    ("cm_Copy", "Copy", "F5", "files"), ("cm_CopySamePanel", "Copy within the same panel", "Shift+F5", "files"), ("cm_RenMov", "Rename/move", "F6", "files"),
    ("cm_RenameOnly", "Rename (in place)", "Shift+F6", "files"), ("cm_MkDir", "Create folder", "F7", "files"), ("cm_Delete", "Delete", "F8", "files"),
    ("cm_DeleteDel", "Delete (Del)", "Del", ""), ("cm_DeletePermanent", "Delete permanently", "Shift+Del", "files"),
    ("cm_DeletePermanentF8", "Delete permanently (Shift+F8)", "Shift+F8", ""), ("cm_CreateLink", "Create link…", "Ctrl+Shift+F5", "files"),
    ("cm_ChangeAttributes", "Change attributes…", "Ctrl+Shift+A", "files"), ("cm_Properties", "Properties…", "Ctrl+Return", "files"),
    ("cm_PropertiesAlt", "Properties (Alt+Enter)", "Alt+Return", ""),
    ("cm_OpenWith", "Open with…", "", "files"), ("cm_RunAsAdmin", "Run as administrator", "Ctrl+Alt+Return", "files"), ("cm_PackFiles", "Pack…", "Alt+F5", "files"), ("cm_UnpackFiles", "Unpack…", "Alt+F9", "files"),
    ("cm_TestArchive", "Test archive", "Alt+Shift+F9", "files"), ("cm_CompareFilesByContent", "Compare files (by content)…", "Ctrl+Shift+K", "files"),
    ("cm_MultiRenameFiles", "Multi-rename…", "Ctrl+M", "files"), ("cm_CRCCreate", "Create checksums (MD5/SHA)…", "", "files"),
    ("cm_CRCVerify", "Verify checksums…", "", "files"), ("cm_SplitFile", "Split file…", "", "files"), ("cm_CombineFiles", "Combine files…", "", "files"),
    ("cm_CalcSpace", "Calculate occupied space", "Ctrl+L", "files"), ("cm_Exit", "Exit", "Alt+F4", "files"),
    ("cm_SelectGroup", "Mark group…", "", "mark"), ("cm_UnselectGroup", "Unmark group…", "", "mark"), ("cm_SelectAll", "Mark all (as configured)", "Ctrl+A", "mark"),
    ("cm_SelectAllFiles", "Mark all files", "", "mark"), ("cm_SelectAllFolders", "Mark all folders", "", "mark"), ("cm_SelectAllBoth", "Mark all files and folders", "", "mark"),
    ("cm_ClearAll", "Unmark all", "Ctrl+Shift+D", "mark"), ("cm_UnselectAllFiles", "Unmark all files", "", "mark"), ("cm_UnselectAllFolders", "Unmark all folders", "", "mark"),
    ("cm_InvertSelection", "Invert selection (as configured)", "", "mark"), ("cm_ExchangeSelFiles", "Invert selection (files only)", "", "mark"),
    ("cm_ExchangeSelBoth", "Invert selection (files and folders)", "", "mark"), ("cm_SelectCurrentExtension", "Mark same extension", "", "mark"),
    ("cm_SaveSelection", "Save selection", "", "mark"), ("cm_RestoreSelection", "Restore selection", "", "mark"), ("cm_CopyNamesToClip", "File names to clipboard", "", "mark"),
    ("cm_CopyFullNamesToClip", "Names with path to clipboard", "Ctrl+Shift+C", "mark"), ("cm_CompareDirs", "Compare folders", "Shift+F2", "mark"),
    ("cm_SearchFor", "Find files…", "Alt+F7", "commands"), ("cm_SyncDirs", "Synchronize folders…", "", "commands"), ("cm_DirHotlist", "Folder hotlist", "Ctrl+D", "commands"),
    ("cm_SwapPanels", "Swap panels", "Ctrl+U", "commands"), ("cm_TargetEqualSource", "Target = source", "Ctrl+Shift+E", "commands"),
    ("cm_TransferLeft", "Open folder under cursor on the left", "Ctrl+Left", "commands"), ("cm_TransferRight", "Open folder under cursor on the right", "Ctrl+Right", "commands"),
    ("cm_OpenTerminal", "Open terminal here", "Ctrl+Shift+T", "commands"), ("cm_CopyToClipboard", "Copy (clipboard)", "Ctrl+C", "commands"),
    ("cm_CutToClipboard", "Cut (clipboard)", "Ctrl+X", "commands"), ("cm_PasteFromClipboard", "Paste (clipboard)", "Ctrl+V", "commands"),
    ("cm_QuickFilter", "Quick search with filter", "Ctrl+S", "commands"), ("cm_QuickSearch", "Quick search", "", "commands"),
    ("cm_LeftOpenDrives", "Drive list left", "Alt+F1", "commands"), ("cm_RightOpenDrives", "Drive list right", "Alt+F2", "commands"),
    ("cm_CmdLineHistory", "Command line history", "Alt+F8", "commands"), ("cm_AddPathToCmdline", "Path to command line", "Ctrl+P", "commands"),
    ("cm_AddFilenameToCmdline", "File name to command line", "Ctrl+J", "commands"), ("cm_AddPathAndNameToCmdline", "Path+name to command line", "Ctrl+Shift+Return", "commands"),
    ("cm_NetworkBrowse", "Browse network (Windows shares)", "", "net"),
    ("cm_ConnectNetwork", "Network connection (SFTP/FTP/SMB/WebDAV)…", "Ctrl+F", "net"), ("cm_DisconnectNetwork", "Disconnect network connection…", "Ctrl+Shift+F", "net"),
    ("cm_BriefView", "Brief", "Ctrl+F1", "view"), ("cm_FullView", "Full", "Ctrl+F2", "view"), ("cm_ThumbnailsView", "Thumbnails", "Ctrl+Shift+F1", "view"),
    ("cm_TreeView", "Folder tree", "Ctrl+F8", "view"), ("cm_QuickView", "Quick view", "Ctrl+Q", "view"), ("cm_SortByName", "Sort by name", "Ctrl+F3", "view"),
    ("cm_SortByExt", "Sort by extension", "Ctrl+F4", "view"), ("cm_SortByDate", "Sort by date", "Ctrl+F5", "view"), ("cm_SortBySize", "Sort by size", "Ctrl+F6", "view"),
    ("cm_SortByAttr", "Sort by attributes", "Ctrl+F7", "view"), ("cm_ReverseOrder", "Reverse sort order", "", "view"), ("cm_AllFiles", "All files", "Ctrl+F10", "view"),
    ("cm_ExecutablesOnly", "Programs only", "Ctrl+F11", "view"), ("cm_UserFilter", "Custom (filter)…", "Ctrl+F12", "view"), ("cm_RereadSource", "Refresh", "Ctrl+R", "view"),
    ("cm_RereadF2", "Refresh (F2)", "F2", ""), ("cm_ConfigShowHidden", "Show hidden files", "Ctrl+H", "view"), ("cm_OpenNewTab", "New tab", "Ctrl+T", "view"),
    ("cm_OpenDirInNewTab", "Folder in new tab", "Ctrl+Up", "view"), ("cm_OpenDirInNewTabOther", "Folder in new tab (other panel)", "Ctrl+Shift+Up", "view"),
    ("cm_CloseCurrentTab", "Close tab", "Ctrl+W", "view"), ("cm_CloseAllTabs", "Close all other tabs", "Ctrl+Shift+W", "view"),
    ("cm_LockTab", "Lock / unlock tab", "Ctrl+Shift+L", "view"), ("cm_LockTabNav", "Lock tab, folder changes allowed", "", "view"),
    ("cm_RenameTab", "Rename tab…", "", "view"),
    ("cm_NextTab", "Next tab", "Ctrl+Tab", "view"), ("cm_PrevTab", "Previous tab", "Ctrl+Shift+Tab", "view"),
    ("cm_Config", "Settings…", "", "config"), ("cm_ConfigHotlist", "Configure hotlist…", "", "config"), ("cm_AddToButtonBar", "Add to button bar", "", "config"), ("cm_SaveSettings", "Save settings", "", "config"),
    ("cm_Keyboard", "Keyboard shortcuts", "F1", "help"), ("cm_CheckUpdates", "Check for updates…", "", "help"), ("cm_About", "About PixelCommander", "", "help"),
    ("cm_SwitchPanel", "Switch panel (Tab)", "", ""), ("cm_FocusCmdLine", "Focus command line", "", ""),
];

pub const MENUS: &[(&str, &str)] = &[("files", "&Files"), ("mark", "&Mark"), ("commands", "&Commands"), ("net", "&Net"), ("view", "&View"), ("config", "C&onfiguration"), ("help", "&Help")];

pub const SEPARATORS_AFTER: &[&str] = &["cm_Edit", "cm_RenameOnly", "cm_DeletePermanent", "cm_RunAsAdmin", "cm_TestArchive", "cm_MultiRenameFiles", "cm_CombineFiles",
    "cm_CalcSpace", "cm_UnselectGroup", "cm_SelectCurrentExtension", "cm_RestoreSelection", "cm_SelectAllBoth", "cm_UnselectAllFolders", "cm_ExchangeSelBoth",
    "cm_CopyFullNamesToClip", "cm_DirHotlist", "cm_TransferRight", "cm_OpenTerminal", "cm_PasteFromClipboard", "cm_RightOpenDrives", "cm_QuickView", "cm_ReverseOrder",
    "cm_UserFilter", "cm_ConfigShowHidden", "cm_TreeView"];

pub const BUTTON_ABBR: &[(&str, &str)] = &[("cm_RereadSource", "↻"), ("cm_BriefView", "≡"), ("cm_FullView", "☰"), ("cm_ThumbnailsView", "▦"), ("cm_TreeView", "T"),
    ("cm_SelectAll", "✓*"), ("cm_InvertSelection", "±"), ("cm_PackFiles", "ZIP"), ("cm_UnpackFiles", "UNZ"), ("cm_SearchFor", "?"), ("cm_MultiRenameFiles", "MR"),
    ("cm_CompareDirs", "⇄"), ("cm_SyncDirs", "⟳"), ("cm_CompareFilesByContent", "≠"), ("cm_OpenTerminal", ">_"), ("cm_ConfigShowHidden", ".*"), ("cm_Config", "⚙"),
    ("cm_Copy", "F5"), ("cm_RenMov", "F6"), ("cm_QuickView", "QV"), ("cm_DirHotlist", "★"), ("cm_SwapPanels", "↔")];

pub const FKEYS: &[(&str, &str, &str)] = &[("F3", "View", "cm_View"), ("F4", "Edit", "cm_Edit"), ("F5", "Copy", "cm_Copy"), ("F6", "Move", "cm_RenMov"),
    ("F7", "New folder", "cm_MkDir"), ("F8", "Delete", "cm_Delete"), ("Alt+F4", "Exit", "cm_Exit")];

pub fn label(cmd: &str) -> Option<&'static str> { COMMANDS.iter().find(|c| c.0 == cmd).map(|c| c.1) }

/// Effective shortcut (user hotkeys override the defaults).
pub fn shortcut(cmd: &str) -> String {
    if let Some(s) = crate::config::with(|c| c.get("user_hotkeys").get(cmd).and_then(|v| v.as_str()).map(String::from)) { return s; }
    COMMANDS.iter().find(|c| c.0 == cmd).map(|c| c.2.to_string()).unwrap_or_default()
}

/// The command for a key. Shortcuts of the user come before the default ones of other commands.
pub fn for_key(key: pixelui::Shortcut) -> Option<&'static str> {
    type Keys = (serde_json::Value, std::collections::HashMap<pixelui::Shortcut, &'static str>);
    thread_local! { static KEYS: std::cell::RefCell<Option<Keys>> = const { std::cell::RefCell::new(None) }; }
    KEYS.with(|k| {
        let mut k = k.borrow_mut();
        // the table is made again when the settings change
        if k.as_ref().is_none_or(|k| crate::config::with(|c| *c.get("user_hotkeys") != k.0)) {
            let user = crate::config::get("user_hotkeys");
            let mut map = std::collections::HashMap::new();
            for own in [true, false] {
                for (cmd, _, _, _) in COMMANDS {
                    if user.get(*cmd).is_some_and(|v| v.is_string()) == own && let Some(s) = pixelui::Shortcut::parse(&shortcut(cmd)) { map.entry(s).or_insert(*cmd); }
                }
            }
            *k = Some((user, map));
        }
        k.as_ref().and_then(|k| k.1.get(&key).copied())
    })
}

/// Menu text without the '&' accelerator marker.
pub fn menu_title(t: &str) -> String { t.replace('&', "") }
