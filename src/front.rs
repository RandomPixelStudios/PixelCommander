//! Started programs come to the front. Window managers often leave a new window (or the old one of a program that
//! was running already) in the background, because they do not know that the user asked for it.
//! Wayland has no way for a program to do that; there the desktop decides.

#[cfg(all(windows, not(test)))]
pub fn before() -> Watch {
    #[link(name = "user32")]
    unsafe extern "system" { fn AllowSetForegroundWindow(pid: u32) -> i32; }
    // any program may take the foreground until the next click or key
    unsafe { AllowSetForegroundWindow(u32::MAX); }
    Watch
}
#[cfg(all(windows, not(test)))]
pub struct Watch;
#[cfg(all(windows, not(test)))]
impl Watch { pub fn prepare(&self, _: &mut std::process::Command) {} pub fn go(self) {} }

#[cfg(all(unix, not(test)))]
pub use x11::before;

#[cfg(all(unix, not(test)))]
mod x11 {
    use std::time::Duration;
    use x11rb::{connection::Connection, protocol::{xproto::*, Event}, rust_connection::RustConnection, wrapper::ConnectionExt as _};

    type Res<T> = Result<T, Box<dyn std::error::Error>>;
    struct Atoms { list: u32, active: u32, state: u32, attention: u32, kind: u32, normal: u32, dialog: u32, pid: u32 }
    struct Seen { c: RustConnection, root: u32, a: Atoms, windows: Vec<u32>, active: u32, urgent: Vec<u32>, time: u32 }
    /// The windows there were before the program was started (None: no X11).
    pub struct Watch(Option<Seen>);

    pub fn before() -> Watch {
        if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) { return Watch(None); }
        Watch(look().ok())
    }

    fn look() -> Res<Seen> {
        let (c, sn) = x11rb::connect(None)?;
        let root = c.setup().roots[sn].root;
        let at = |n: &str| -> Res<u32> { Ok(c.intern_atom(false, n.as_bytes())?.reply()?.atom) };
        let a = Atoms { list: at("_NET_CLIENT_LIST")?, active: at("_NET_ACTIVE_WINDOW")?, state: at("_NET_WM_STATE")?, attention: at("_NET_WM_STATE_DEMANDS_ATTENTION")?,
            kind: at("_NET_WM_WINDOW_TYPE")?, normal: at("_NET_WM_WINDOW_TYPE_NORMAL")?, dialog: at("_NET_WM_WINDOW_TYPE_DIALOG")?, pid: at("_NET_WM_PID")? };
        // the time of the X server, from a change of an own property
        let w = c.generate_id()?;
        c.create_window(0, w, root, -10, -10, 1, 1, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE))?.check()?;
        c.change_property8(PropMode::REPLACE, w, AtomEnum::WM_NAME, AtomEnum::STRING, b"x")?.check()?;
        let time = loop { if let Event::PropertyNotify(e) = c.wait_for_event()? { break e.time; } };
        c.destroy_window(w)?;
        let mut s = Seen { c, root, a, windows: vec![], active: 0, urgent: vec![], time };
        s.windows = s.values(root, s.a.list)?;
        s.active = s.values(root, s.a.active)?.first().copied().unwrap_or(0);
        s.urgent = s.windows.iter().copied().filter(|w| s.is_urgent(*w)).collect();
        Ok(s)
    }

    impl Seen {
        fn values(&self, w: u32, prop: u32) -> Res<Vec<u32>> {
            Ok(self.c.get_property(false, w, prop, AtomEnum::ANY, 0, 4096)?.reply()?.value32().map(|v| v.collect()).unwrap_or_default())
        }
        fn is_urgent(&self, w: u32) -> bool { self.values(w, self.a.state).is_ok_and(|v| v.contains(&self.a.attention)) }
        /// An ordinary window of another program: no splash screen, notification or panel.
        fn is_program(&self, w: u32) -> bool {
            self.values(w, self.a.kind).is_ok_and(|k| k.is_empty() || k.contains(&self.a.normal) || k.contains(&self.a.dialog))
                && self.values(w, self.a.pid).is_ok_and(|p| p.first() != Some(&std::process::id()))
        }
        /// Wait for the window and bring it to the front, unless it is there already or the user went somewhere else.
        fn bring(&self) -> Res<()> {
            let mut asked = 0;
            for _ in 0..200 {
                std::thread::sleep(Duration::from_millis(100));
                let active = self.values(self.root, self.a.active)?.first().copied().unwrap_or(0);
                if active != 0 && active != self.active && self.values(active, self.a.kind).is_ok_and(|k| k.is_empty() || k.contains(&self.a.normal) || k.contains(&self.a.dialog)) { return Ok(()); }
                let found = self.values(self.root, self.a.list)?.into_iter().rev().find(|w| {
                    (!self.windows.contains(w) || (self.is_urgent(*w) && !self.urgent.contains(w))) && self.is_program(*w)
                });
                let Some(w) = found else { continue };
                // 2: asked for by the user
                let e = ClientMessageEvent::new(32, w, self.a.active, [2, 0, self.active, 0, 0]);
                self.c.send_event(false, self.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e)?;
                self.c.flush()?;
                asked += 1;
                if asked == 5 { return Ok(()); }
            }
            Ok(())
        }
    }

    impl Watch {
        /// Tell the program when the user started it; many then come to the front by themselves.
        pub fn prepare(&self, c: &mut std::process::Command) {
            if let Some(s) = &self.0 && std::env::var_os("WAYLAND_DISPLAY").is_none() { c.env("DESKTOP_STARTUP_ID", format!("pixelcommander-{}-{}_TIME{}", std::process::id(), s.time, s.time)); }
        }
        pub fn go(self) { if let Some(s) = self.0 { std::thread::spawn(move || { let _ = s.bring(); }); } }
    }
}
