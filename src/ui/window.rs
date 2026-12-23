//! The real window: passes input to the app and its pixels to the screen.
use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, NamedKey, PhysicalKey};
use winit::monitor::MonitorHandle;
use winit::window::{CursorIcon, Window, WindowId};

use crate::cli::Args;
use crate::sys::{self, Volume};

use super::app::*;
use super::canvas::Canvas;
use super::input::{Key, Mods, Press};
use super::overlay::Overlay;
use super::settings::ThemeChoice;
use super::text::Fonts;

type Screen = softbuffer::Surface<Arc<Window>, Arc<Window>>;

/// Opens the window and stays until it is closed.
pub fn run(args: Args) -> Result<(), String> {
    let data_dir = sys::data_dir().ok_or("No place to keep the settings was found.")?;
    log_crashes(data_dir.clone());
    let events = EventLoop::<()>::with_user_event().build().map_err(|e| e.to_string())?;
    let mut main = Main { args: Some(args), data_dir, proxy: events.create_proxy(), open: None, failed: None };
    events.run_app(&mut main).map_err(|e| e.to_string())?;
    main.failed.map_or(Ok(()), Err)
}

/// A program without a terminal would vanish without a word.
fn log_crashes(dir: PathBuf) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = format!("DiskCanopy {} stopped: {info}\n{}\n", env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("crash.log"), text);
        before(info);
    }));
}

/// A message without a window of our own.
pub fn show_error(text: &str) {
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("DiskCanopy").set_description(text).show();
}

struct RealHost {
    window: Arc<Window>,
    clipboard: RefCell<Option<arboard::Clipboard>>,
}

impl RealHost {
    /// The window's number for Windows' own dialogs; 0 on other systems.
    fn handle(&self) -> isize {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match self.window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        }
    }

    fn with_clipboard<T>(&self, work: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>) -> Result<T, String> {
        let mut slot = self.clipboard.borrow_mut();
        if slot.is_none() {
            *slot = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        slot.as_mut().map_or(Err("no clipboard".into()), |c| work(c).map_err(|e| e.to_string()))
    }
}

impl Host for RealHost {
    fn outside(&self) -> Opener {
        Arc::new(|what, path| match what {
            Outside::Open => sys::open(path),
            Outside::Reveal => sys::reveal(path),
            Outside::Terminal => sys::open_terminal(path),
        })
    }
    fn properties(&self, path: &[u8]) {
        sys::properties(path, self.handle());
    }
    fn shell_menu(&self, path: &[u8]) -> Result<(), String> {
        sys::shell_menu(path, self.handle())
    }
    fn explorer_menu_installed(&self) -> bool {
        sys::explorer_menu_installed()
    }
    fn set_explorer_menu(&self, on: bool) -> Result<(), String> {
        sys::set_explorer_menu(on)
    }
    fn copy(&self, text: String) -> Result<(), String> {
        self.with_clipboard(|c| c.set_text(text)).map_err(|e| format!("Could not copy: {e}"))
    }
    fn paste(&self) -> Option<String> {
        self.with_clipboard(arboard::Clipboard::get_text).ok()
    }
    fn ask_path(&self, ask: AskPath, post: Post, then: Then) {
        let mut d = rfd::AsyncFileDialog::new().set_title(ask.title).set_parent(&*self.window);
        if !ask.name.is_empty() {
            d = d.set_file_name(&ask.name);
        }
        for (name, ending) in ask.types {
            d = d.add_filter(*name, &[ending]);
        }
        // The dialog is made here, but waiting for it happens elsewhere.
        let wait: Box<dyn FnOnce() -> Option<rfd::FileHandle> + Send> = match ask.kind {
            AskKind::Folder => {
                let f = d.pick_folder();
                Box::new(|| pollster::block_on(f))
            }
            AskKind::Open => {
                let f = d.pick_file();
                Box::new(|| pollster::block_on(f))
            }
            AskKind::Save => {
                let f = d.save_file();
                Box::new(|| pollster::block_on(f))
            }
        };
        let _ = std::thread::Builder::new().spawn(move || {
            if let Some(file) = wait() {
                let path = file.path().to_owned();
                post.call(move |a| then(a, path));
            }
        });
    }
    fn remover(&self) -> Remover {
        let window = self.handle();
        Arc::new(move |paths, permanent| sys::remove(paths, permanent, window))
    }
    fn volumes(&self) -> fn() -> Vec<Volume> {
        sys::volumes
    }
}

struct Main {
    args: Option<Args>,
    data_dir: PathBuf,
    proxy: EventLoopProxy<()>,
    open: Option<Open>,
    failed: Option<String>,
}

/// Everything that exists while the window is open.
struct Open {
    app: App,
    canvas: Canvas,
    screen: Screen,
    window: Arc<Window>,
    /// The menu item under a pressed button; it runs when the button is let go.
    menu_press: bool,
    last_click: Option<(Instant, f32, f32)>,
    minimized: bool,
    shown_theme: Option<(bool, ThemeChoice)>,
    typing: bool,
    next_frame: Option<Instant>,
    closing: bool,
}

/// The fastest that moving parts are drawn.
const FRAME: Duration = Duration::from_millis(8);
const DOUBLE_CLICK: Duration = Duration::from_millis(450);
/// The smallest window, in units that grow with the screen's scale.
const MIN_SIZE: (u32, u32) = (760, 480);

/// Makes a window size fit a screen of `screen` pixels, with room for the title bar and a task bar.
fn fit(size: (u32, u32), screen: (u32, u32), scale: f64) -> (u32, u32) {
    let room = |pixels: u32, border: u32| ((f64::from(pixels) / scale) as u32).saturating_sub(border);
    (size.0.min(room(screen.0, 40)).max(MIN_SIZE.0), size.1.min(room(screen.1, 100)).max(MIN_SIZE.1))
}

impl Main {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<Open, String> {
        let settings = super::settings::Settings::load(&self.data_dir.join("settings.ini"));
        let mut look = Window::default_attributes()
            .with_title("DiskCanopy")
            .with_visible(false) // until the first picture is ready
            .with_min_inner_size(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1))
            .with_maximized(settings.maximized);
        // A remembered place may be on a screen that is gone.
        let holds = |m: &MonitorHandle, (x, y): (i32, i32)| {
            let (p, s, w) = (m.position(), m.size(), f64::from(settings.size.0) * m.scale_factor());
            x + w as i32 > p.x + 60 && x < p.x + s.width as i32 - 60 && y >= p.y - 20 && y < p.y + s.height as i32 - 60
        };
        let remembered = settings.position.and_then(|at| events.available_monitors().find(|m| holds(m, at)).map(|m| (m, at)));
        let place = remembered.as_ref().map(|(_, at)| *at);
        let monitor = remembered.map(|(m, _)| m).or_else(|| events.primary_monitor()).or_else(|| events.available_monitors().next());
        let mut size = settings.size;
        let mut at = place.map(|(x, y)| PhysicalPosition::new(x, y));
        if let Some(m) = monitor.filter(|m| m.size().width > 0) {
            let (p, s) = (m.position(), m.size());
            size = fit(size, (s.width, s.height), m.scale_factor());
            let middle =
                |start: i32, room: u32, part: u32| start + ((f64::from(room) - f64::from(part) * m.scale_factor()) / 2.0).max(0.0) as i32;
            // The title bar and a task bar need room too, so a little above the middle.
            at = at.or_else(|| Some(PhysicalPosition::new(middle(p.x, s.width, size.0), middle(p.y, s.height, size.1 + 80))));
        }
        look = look.with_inner_size(LogicalSize::new(size.0, size.1));
        if let Some(at) = at {
            look = look.with_position(at);
        }
        let window = Arc::new(events.create_window(decorate(look)).map_err(|e| e.to_string())?);
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let screen = Screen::new(&context, window.clone()).map_err(|e| e.to_string())?;
        let scale = window.scale_factor() as f32;
        let fonts = Fonts::new(scale).ok_or("No font was found on this computer.")?;
        let size = window.inner_size();
        let host = RealHost { window: window.clone(), clipboard: RefCell::new(None) };
        let dark = window.theme() == Some(winit::window::Theme::Dark);
        let proxy = self.proxy.clone();
        let wake = Arc::new(move || _ = proxy.send_event(()));
        let mut app = App::new(Box::new(host), self.data_dir.clone(), dark, wake);
        for path in self.args.take().map(|a| a.paths).unwrap_or_default() {
            if PathBuf::from(&path).extension().is_some_and(|e| e.eq_ignore_ascii_case("dcscan")) {
                app.open_saved(path.into());
            } else {
                app.start_scan_at(&path);
            }
        }
        let canvas = Canvas::new(fonts, size.width as usize, size.height as usize, scale);
        Ok(Open {
            app,
            canvas,
            screen,
            window,
            menu_press: false,
            last_click: None,
            minimized: false,
            shown_theme: None,
            typing: false,
            next_frame: None,
            closing: false,
        })
    }
}

#[cfg(windows)]
fn decorate(look: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    use winit::platform::windows::IconExtWindows;
    look.with_window_icon(winit::window::Icon::from_resource(1, None).ok())
}
#[cfg(target_os = "macos")]
fn decorate(look: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    look
}
#[cfg(target_os = "linux")]
fn decorate(look: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    // Both kinds of Linux desktop use this name to find the icon in the .desktop file.
    use winit::platform::{wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11};
    let look = WindowAttributesExtX11::with_name(look, "diskcanopy", "DiskCanopy");
    WindowAttributesExtWayland::with_name(look, "diskcanopy", "DiskCanopy")
}

impl ApplicationHandler for Main {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_some() {
            return;
        }
        match self.open(events) {
            Ok(mut o) => {
                o.draw();
                o.window.set_visible(true);
                self.open = Some(o);
            }
            Err(e) => {
                self.failed = Some(e);
                events.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, (): ()) {
        if let Some(o) = &mut self.open {
            o.app.pump();
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let Some(o) = &mut self.open {
            o.event(event);
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(o) = &mut self.open else { return };
        if o.closing && !o.app.removing {
            o.close();
            return events.exit();
        }
        let now = Instant::now();
        o.app.pump();
        o.app.tick(now, !o.minimized);
        o.follow_app();
        let mut next = o.app.next_tick();
        if !o.minimized {
            if o.app.dirty {
                o.window.request_redraw();
            } else if o.app.animating {
                let frame = o.next_frame.unwrap_or(now);
                if now >= frame {
                    o.window.request_redraw();
                } else {
                    next = next.min(frame);
                }
            }
        }
        events.set_control_flow(ControlFlow::WaitUntil(next));
    }
}

impl Open {
    fn draw(&mut self) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        let scale = self.window.scale_factor() as f32;
        if (self.canvas.width, self.canvas.height, self.canvas.scale) != (size.width as usize, size.height as usize, scale) {
            self.canvas.resize(size.width as usize, size.height as usize, scale);
        }
        self.app.paint(&mut self.canvas);
        self.next_frame = Some(Instant::now() + FRAME);
        let shown = self.screen.resize(w, h).and_then(|()| {
            let mut buffer = self.screen.buffer_mut()?;
            for (to, from) in buffer.iter_mut().zip(&self.canvas.pixels) {
                *to = from & 0xFF_FFFF;
            }
            self.window.pre_present_notify();
            buffer.present()
        });
        if shown.is_err() {
            self.next_frame = Some(Instant::now() + Duration::from_millis(500)); // the screen may be away
        }
    }

    /// Makes the real window fit what the app shows.
    fn follow_app(&mut self) {
        let look = (self.app.theme.dark, self.app.settings.theme);
        if self.shown_theme != Some(look) {
            self.shown_theme = Some(look);
            let own = if look.0 { winit::window::Theme::Dark } else { winit::window::Theme::Light };
            self.window.set_theme((look.1 != ThemeChoice::System).then_some(own));
            #[cfg(windows)]
            {
                use winit::platform::windows::{Color, WindowExtWindows};
                let c = self.app.theme.window;
                self.window.set_title_background_color(Some(Color::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)));
            }
        }
        let typing = self.app.focused_edit().is_some();
        if typing != self.typing {
            self.typing = typing;
            self.window.set_ime_allowed(typing);
        }
        if typing {
            let c = self.app.caret;
            let at = winit::dpi::LogicalPosition::new(c.x, c.y);
            self.window.set_ime_cursor_area(at, LogicalSize::new(c.w, c.h));
        }
        let id = self.app.drag.or(self.app.hover.as_ref().map(|h| h.id));
        self.window.set_cursor(match id {
            Some(Id::Splitter) => CursorIcon::ColResize,
            Some(Id::Search | Id::DialogField) => CursorIcon::Text,
            _ => CursorIcon::Default,
        });
    }

    fn event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(size) => {
                self.minimized = size.width == 0 || size.height == 0 || self.window.is_minimized() == Some(true);
                self.remember_place();
                self.app.redraw();
            }
            WindowEvent::Moved(_) => self.remember_place(),
            WindowEvent::Occluded(hidden) => {
                self.minimized = hidden;
                self.app.redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => self.app.redraw(),
            WindowEvent::ThemeChanged(theme) => {
                if self.app.settings.theme == ThemeChoice::System {
                    self.app.system_dark = theme == winit::window::Theme::Dark;
                    self.app.apply_theme();
                }
            }
            WindowEvent::CloseRequested => {
                self.closing = true;
                if self.app.removing {
                    self.app.toast("The window closes when deleting is finished.");
                }
            }
            WindowEvent::DroppedFile(path) => self.app.drop_path(path),
            WindowEvent::Focused(false) => {
                self.app.mods = Mods::default();
                self.app.release();
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                let command = if cfg!(target_os = "macos") { s.super_key() } else { s.control_key() };
                self.app.mods = Mods { command, shift: s.shift_key(), alt: s.alt_key() };
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => self.key(&event),
            WindowEvent::Ime(Ime::Preedit(text, _)) => self.app.preedit(&text),
            WindowEvent::Ime(Ime::Commit(text)) => self.app.text(&text),
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(self.window.scale_factor());
                self.app.mouse_move(&self.canvas, p.x, p.y);
            }
            WindowEvent::CursorLeft { .. } if self.app.drag.is_none() => self.app.mouse_leave(),
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 3.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / self.canvas.scale / ROW_H,
                };
                if let Some((x, y)) = self.app.mouse {
                    self.app.wheel(x, y, lines);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => self.button(state == ElementState::Pressed, button),
            _ => {}
        }
    }

    fn button(&mut self, down: bool, button: MouseButton) {
        let Some((x, y)) = self.app.mouse else { return };
        match (button, down) {
            (MouseButton::Left, true) => {
                let on_item = self.app.hover.as_ref().is_some_and(|h| h.id != Id::Shade);
                if matches!(self.app.overlay, Some(Overlay::Menu(_))) && on_item {
                    self.menu_press = true;
                    return;
                }
                let now = Instant::now();
                let near = |(t, px, py): (Instant, f32, f32)| now - t < DOUBLE_CLICK && (px - x).abs() < 5.0 && (py - y).abs() < 5.0;
                let twice = self.last_click.is_some_and(near);
                self.last_click = (!twice).then_some((now, x, y));
                self.app.press(x, y, if twice { Press::Twice } else { Press::Once });
            }
            (MouseButton::Left, false) => {
                if std::mem::take(&mut self.menu_press) {
                    self.last_click = None;
                    self.app.press(x, y, Press::Once);
                }
                self.app.release();
            }
            (MouseButton::Right, true) => self.app.press(x, y, Press::Right),
            (MouseButton::Back, true) => _ = self.app.key(Key::Back),
            _ => {}
        }
    }

    fn key(&mut self, e: &KeyEvent) {
        let mods = self.app.mods;
        let typed = e.text.as_deref().filter(|t| !t.chars().any(char::is_control));
        // AltGr arrives as Ctrl+Alt on Windows, but it only types a character.
        if let (Some(text), true) = (typed, mods.command && mods.alt) {
            self.app.mods = Mods { shift: mods.shift, ..Mods::default() };
            self.app.text(text);
            self.app.mods = mods;
            return;
        }
        let named = match &e.logical_key {
            WKey::Named(n) => match n {
                NamedKey::ArrowUp => Some(Key::Up),
                NamedKey::ArrowDown => Some(Key::Down),
                NamedKey::ArrowLeft => Some(Key::Left),
                NamedKey::ArrowRight => Some(Key::Right),
                NamedKey::PageUp => Some(Key::PageUp),
                NamedKey::PageDown => Some(Key::PageDown),
                NamedKey::Home => Some(Key::Home),
                NamedKey::End => Some(Key::End),
                NamedKey::Enter => Some(Key::Enter),
                NamedKey::Escape => Some(Key::Esc),
                NamedKey::Tab => Some(Key::Tab),
                NamedKey::Backspace => Some(Key::Backspace),
                NamedKey::Delete => Some(Key::Delete),
                NamedKey::Space => Some(Key::Space),
                NamedKey::F1 => Some(Key::F1),
                NamedKey::F5 => Some(Key::F5),
                NamedKey::F10 => Some(Key::F10),
                NamedKey::ContextMenu => Some(Key::Menu),
                NamedKey::BrowserBack => Some(Key::Back),
                _ => None,
            },
            // With Ctrl held, the letter may arrive changed, or be Arabic on such a keyboard.
            WKey::Character(c) if mods.command => {
                let latin = c.chars().next().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase());
                latin.or_else(|| latin_key(e.physical_key)).map(Key::Char)
            }
            _ => None,
        };
        let used = named.is_some_and(|k| self.app.key(k));
        let writes = !used || named == Some(Key::Space) && self.typing;
        let alt = mods.alt && !cfg!(target_os = "macos");
        if let Some(text) = typed.filter(|_| writes && !mods.command && !alt) {
            self.app.text(text);
        }
    }

    fn remember_place(&mut self) {
        let s = &mut self.app.settings;
        s.maximized = self.window.is_maximized();
        if s.maximized || self.minimized || self.window.fullscreen().is_some() {
            return;
        }
        let size = self.window.inner_size();
        if size.width > 0 && size.height > 0 {
            let size = size.to_logical::<f64>(self.window.scale_factor());
            s.size = (size.width.round() as u32, size.height.round() as u32);
        }
        if let Ok(p) = self.window.outer_position() {
            s.position = Some((p.x, p.y));
        }
    }

    /// Gives running work, such as saving a file, a moment to end properly.
    fn close(&mut self) {
        self.window.set_visible(false);
        self.app.shut_down();
        let end = Instant::now() + Duration::from_secs(10);
        while self.app.jobs_running() > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// The letter or digit printed on a key of a Latin keyboard.
fn latin_key(key: PhysicalKey) -> Option<char> {
    let PhysicalKey::Code(code) = key else { return None };
    let name = format!("{code:?}"); // "KeyA" or "Digit1"
    let one = name.strip_prefix("Key").or_else(|| name.strip_prefix("Digit"))?;
    one.chars().next().map(|c| c.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn the_window_fits_the_screen() {
        assert_eq!(fit((1320, 840), (1920, 1080), 1.0), (1320, 840));
        assert_eq!(fit((1320, 840), (1024, 768), 1.0), (984, 668));
        assert_eq!(fit((1320, 840), (2880, 1800), 2.0), (1320, 800));
        assert_eq!(fit((9999, 9999), (640, 400), 1.0), (760, 480));
    }
}
