//! PixelCommander 2.0.1 (Rust port, built on pixelui). Work in progress: two panels so far.
mod panel;
use pixelui::prelude::*;

fn main() {
    let home = std::path::PathBuf::from(std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or("/".into()));
    App::new("PixelCommander").size(1100, 700).run(
        Column::new()
            .push(Row::new().spacing(4.0).push(panel::new(home.clone())).push(panel::new(home)))
            .push(Row::new()
                .push(Button::new("F3 View")).push(Button::new("F4 Edit")).push(Button::new("F5 Copy"))
                .push(Button::new("F6 Move")).push(Button::new("F7 New folder")).push(Button::new("F8 Delete"))
                .push(Button::new("F10 Quit").on_click(|c| c.quit()))),
    );
}
