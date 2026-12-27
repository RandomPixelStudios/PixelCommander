//! The menu bar with mouse and keyboard: Alt alone goes there, like in other programs.
use crate::{app::PixelApp, commands::{self, COMMANDS, MENUS, SEPARATORS_AFTER}, config, i18n::tr, panel::Mode};
use pixelui::*;

#[derive(Default, PartialEq, Clone, Copy)]
enum AltKey { #[default] Up, /** Held, nothing else happened since. */ Alone, /** Part of a key combination or a click. */ Used }

#[derive(Default)]
pub struct MenuBar { open: Option<usize>, /** Title chosen with the keyboard. */ hot: Option<usize>, alt: AltKey }

/// Text without the "&", and the place of the letter behind it.
fn split_title(t: &str) -> (String, Option<usize>) {
    (commands::menu_title(t), t.chars().position(|c| c == '&'))
}

impl PixelApp {
    /// Was Alt pressed and released with nothing in between?
    fn alt_tapped(&mut self, ui: &Ui) -> bool {
        let (i, m) = (ui.input(), ui.mods());
        let busy = !i.keys.is_empty() || !i.pressed.is_empty() || !i.released.is_empty() || i.wheel != (0.0, 0.0) || i.down.contains(&true)
            || !self.dialogs.is_empty() || !self.jobs.is_empty() || !ui.window_has_focus();
        if m.alt {
            if self.menu.alt == AltKey::Up { self.menu.alt = AltKey::Alone; }
            if busy || m.ctrl || m.shift || m.logo { self.menu.alt = AltKey::Used; }
            return false;
        }
        std::mem::take(&mut self.menu.alt) == AltKey::Alone && !busy
    }

    pub fn draw_menu(&mut self, ui: &mut Ui, r: Rect) {
        let t = ui.theme().clone();
        let n = MENUS.len();
        let titles: Vec<(String, Option<usize>)> = MENUS.iter().map(|m| split_title(&tr(m.1))).collect();
        let pid = |i: usize| Id::new(("menubar", i));
        let mut x = r.x + 2.0;
        let rects: Vec<Rect> = titles.iter().map(|l| { let w = ui.text_width(&l.0) + 16.0; let q = Rect::new(x, r.y + 1.0, w, r.h - 2.0); x += w; q }).collect();
        ui.fill(r, t.window);

        // keyboard
        if self.alt_tapped(ui) {
            if let Some(i) = self.menu.open.take() { ui.close_popup(pid(i)); self.menu.hot = None; }
            else if self.menu.hot.take().is_none() {
                self.menu.hot = Some(0);
                for id in ["ctx-menu", "hotlist-menu", "btn-menu"] { ui.close_popup(Id::new(id)); }
                for s in 0..2 { for id in ["tab-menu", "hist-menu", "drive-menu"] { ui.close_popup(Id::new((id, s))); } }
            }
            ui.repaint();
        } else if self.menu.open.is_none() && let Some(h) = self.menu.hot {
            if !ui.input().pressed.is_empty() || !ui.window_has_focus() || !self.dialogs.is_empty() { self.menu.hot = None; }
            else {
                for (k, key, _) in ui.pending_keys() {
                    if self.menu.open.is_some() { break; }
                    match key {
                        Key::Left => self.menu.hot = Some((h + n - 1) % n),
                        Key::Right => self.menu.hot = Some((h + 1) % n),
                        // not consumed: the opened menu takes it and chooses its first (last) entry
                        Key::Down | Key::Up => { self.menu.open = Some(h); break; }
                        Key::Enter | Key::Space => self.menu.open = Some(h),
                        Key::Char(c) => if let Some(i) = titles.iter().position(|l| l.1.and_then(|p| l.0.chars().nth(p)).is_some_and(|x| x.to_lowercase().eq(c.to_lowercase()))) { self.menu.hot = Some(i); self.menu.open = Some(i); },
                        Key::Escape | Key::Tab => self.menu.hot = None,
                        _ => {}
                    }
                    ui.consume_key(k);
                }
                let _ = ui.take_text();
                if let Some(i) = self.menu.open { ui.open_popup(pid(i), rects[i].x, rects[i].bottom()); }
                ui.repaint();
            }
        }

        // mouse
        for (i, q) in rects.iter().enumerate() {
            let resp = ui.interact(*q, pid(i).with("title"));
            let old = self.menu.open;
            if resp.pressed {
                self.menu.hot = None;
                if let Some(o) = old { ui.close_popup(pid(o)); self.menu.open = None; }
                if old != Some(i) { self.menu.open = Some(i); ui.open_popup(pid(i), q.x, q.bottom()); }
            } else if resp.hovered && self.menu.hot.is_none() && let Some(o) = old && o != i {
                ui.close_popup(pid(o)); self.menu.open = Some(i); ui.open_popup(pid(i), q.x, q.bottom());
            }
            let on = self.menu.open == Some(i) || self.menu.hot == Some(i);
            if on { ui.fill_rounded(*q, t.selection, t.radius - 1.0); }
            else if resp.hovered { ui.fill_rounded(*q, t.mid.with_alpha(150), t.radius - 1.0); }
            let (title, key) = &titles[i];
            let c = if on { t.selection_text } else { t.window_text };
            ui.text_in(*q, title, FontId::Sans, t.font_size, c, 0.5);
            if self.menu.hot.is_some() && let Some(p) = key {
                // the letter that opens it
                let x0 = q.x + (q.w - ui.text_width(title)) / 2.0;
                let part = |k: usize| ui.text_width(&title.chars().take(k).collect::<String>());
                let (a, b) = (part(*p), part(*p + 1));
                ui.hline(x0 + a, x0 + b, q.y + q.h / 2.0 + t.font_size * 0.55, c);
            }
        }

        let Some(i) = self.menu.open else { return };
        let (mut chosen, mut step) = (None, 0);
        let still = ui.popup_menu_ex(pid(i), &[r], |m| {
            if m.key(Key::Left) { step = n - 1; } else if m.key(Key::Right) { step = 1; }
            chosen = self.menu_items(m, MENUS[i].0);
        });
        if step != 0 {
            let j = (i + step) % n;
            if self.menu.hot.is_some() { self.menu.hot = Some(j); }
            self.menu.open = Some(j); ui.open_popup(pid(j), rects[j].x, rects[j].bottom());
        } else if !still {
            self.menu.open = None;
            // Esc goes back to the titles
            if chosen.is_some() || !ui.input().keys.iter().any(|k| k.key == Key::Escape) { self.menu.hot = None; }
        }
        if let Some(c) = chosen { self.run_cmd(ui, &c); }
    }

    fn menu_items(&self, m: &mut Menu, key: &str) -> Option<String> {
        let mut chosen = None;
        let (mode, col) = (self.ap().mode, self.ap().sort_col);
        for (cmd, label, _sc, menu) in COMMANDS {
            if *menu != key { continue; }
            let checked = match *cmd {
                "cm_ConfigShowHidden" => Some(config::b("show_hidden")), "cm_QuickView" => Some(self.quick_view),
                "cm_BriefView" => Some(mode == Mode::Brief), "cm_FullView" => Some(mode == Mode::Full),
                "cm_ThumbnailsView" => Some(mode == Mode::Thumbs), "cm_TreeView" => Some(mode == Mode::Tree),
                "cm_SortByName" => Some(col == 0), "cm_SortByExt" => Some(col == 1), "cm_SortBySize" => Some(col == 2),
                "cm_SortByDate" => Some(col == 3), "cm_SortByAttr" => Some(col == 4), "cm_ReverseOrder" => Some(self.ap().sort_desc),
                _ => None,
            };
            if m.item_ex(&tr(label), &commands::shortcut(cmd), true, checked) { chosen = Some(cmd.to_string()); }
            if SEPARATORS_AFTER.contains(cmd) { m.separator(); }
            if *cmd == "cm_DisconnectNetwork" { m.separator(); }
        }
        if key == "config" {
            m.separator();
            if m.item(&tr("Run setup wizard…"), "") { chosen = Some("pc_SetupWizard".into()); }
        }
        chosen
    }
}
