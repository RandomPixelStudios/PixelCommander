//! Bridge between the Rust core and the QML user interface.
#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        include!("cxx-qt-lib/qstringlist.h");
        type QString = cxx_qt_lib::QString;
        type QStringList = cxx_qt_lib::QStringList;
    }
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, path)]
        #[qproperty(QStringList, entries)]
        type Panel = super::PanelRust;

        #[qinvokable]
        fn open(self: Pin<&mut Panel>, name: &QString);
    }
}

use core::pin::Pin;
use cxx_qt_lib::{QString, QStringList};
use std::path::PathBuf;

pub struct PanelRust {
    path: QString,
    entries: QStringList,
}

impl Default for PanelRust {
    fn default() -> Self {
        let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or("/".into());
        Self { path: QString::from(&home), entries: list_dir(&PathBuf::from(&home)) }
    }
}

/// "[name]" for folders (Total Commander style), folders first, then files.
fn list_dir(dir: &PathBuf) -> QStringList {
    let mut dirs = vec![];
    let mut files = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) { dirs.push(format!("[{n}]")) } else { files.push(n) }
        }
    }
    dirs.sort_by_key(|s| s.to_lowercase());
    files.sort_by_key(|s| s.to_lowercase());
    let mut l = QStringList::default();
    if dir.parent().is_some() { l.append(QString::from("[..]")); }
    for s in dirs.into_iter().chain(files) { l.append(QString::from(&s)); }
    l
}

impl qobject::Panel {
    fn open(mut self: Pin<&mut Self>, name: &QString) {
        let name = name.to_string();
        let cur = PathBuf::from(self.path().to_string());
        let target = if name == "[..]" {
            cur.parent().map(|p| p.to_path_buf()).unwrap_or(cur)
        } else if name.starts_with('[') && name.ends_with(']') {
            cur.join(&name[1..name.len() - 1])
        } else {
            let _ = open::that_detached(cur.join(&name));
            return;
        };
        let entries = list_dir(&target);
        self.as_mut().set_path(QString::from(target.to_string_lossy().as_ref()));
        self.set_entries(entries);
    }
}
