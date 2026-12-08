#![recursion_limit = "512"]
#![allow(dead_code)]
mod archive;
mod config;
mod fileops;
mod i18n;
mod remote;
mod util;
mod vfs;

fn main() {
    let (fs, inner) = vfs::resolve(&std::env::args().nth(1).unwrap_or(".".into())).unwrap();
    for e in fs.list(&inner, true).unwrap() { println!("{} {} {}", e.name, e.is_dir, util::format_size(e.size)); }
}
