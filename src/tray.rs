//! Icône de la zone de notification : un clic ouvre le panneau rapide, un double
//! clic ouvre l'app, un clic droit ouvre le menu.

use crate::auto_ui::PROFILE_KEYS;
use crate::command::{self, Command};
use crate::cooling::Timed;
use crate::engine::Engine;
use crate::lang::pick;
use crate::ui::{icon_pixels, push_status_text, App, Flyout, SETTINGS_PAGE};
use crate::{journal, system, update, QUIT, SHOW};
use slint::{ComponentHandle, PhysicalPosition, Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const PROFILE_ID: &str = "profil:";
/// Titre de la fenêtre du panneau, pour la retrouver.
const FLYOUT: &str = "Lueur, accès rapide";
/// Le relâchement qui suit un double clic, ou qui vient de fermer le panneau, ne le rouvre pas.
const DEBOUNCE: Duration = Duration::from_millis(500);

/// Partie du menu qui suit les réglages.
struct MenuState {
    open: MenuItem,
    quit: MenuItem,
    profiles: Submenu,
    lights: CheckMenuItem,
    view: CheckMenuItem,
    timed: [CheckMenuItem; 2],
    shown: Vec<(String, bool)>,
}
thread_local!(static MENU: RefCell<Option<MenuState>> = const { RefCell::new(None) });

/// Met le menu dans la langue choisie.
pub fn speak() {
    MENU.with_borrow(|t| {
        let Some(t) = t else { return };
        t.open.set_text(pick("Ouvrir Lueur", "Open Lueur"));
        t.quit.set_text(pick("Quitter", "Quit"));
        t.profiles.set_text(pick("Profils", "Profiles"));
        t.lights.set_text(pick("Lumières", "Lights"));
        t.view.set_text(pick("Petite vue", "Small view"));
        t.timed[0].set_text(pick("Silence 1 h", "Quiet for 1 h"));
        t.timed[1].set_text(pick("À fond 15 min", "Full speed for 15 min"));
    });
}

/// Met les coches du menu à jour.
pub fn sync_menu(lights_on: bool, want: Vec<(String, bool)>) {
    MENU.with_borrow_mut(|t| {
        let Some(t) = t else { return };
        t.lights.set_checked(lights_on);
        if t.shown != want {
            while t.profiles.remove_at(0).is_some() {}
            for (i, (name, active)) in want.iter().enumerate() {
                // « && » : un & seul souligne la lettre suivante
                let _ = t.profiles.append(&CheckMenuItem::with_id(format!("{PROFILE_ID}{i}"), name.replace('&', "&&"), true, *active, None));
            }
            t.shown = want;
        }
    });
}

/// Coche la petite vue si elle est ouverte.
pub fn sync_view(open: bool) {
    MENU.with_borrow(|t| t.iter().for_each(|t| t.view.set_checked(open)));
}

/// Coche le mode provisoire en cours.
fn sync_timed(engine: &Engine) {
    let now = engine.timed().map(|t| t.0);
    MENU.with_borrow(|t| {
        for (item, mode) in t.iter().flat_map(|t| t.timed.iter().zip([Timed::Quiet, Timed::Full])) {
            item.set_checked(now == Some(mode));
            item.set_enabled(engine.config().cooling.enabled);
        }
    });
}

/// Actions demandées depuis l'icône, exécutées sur le fil de l'interface.
#[derive(Clone, Copy)]
enum Action {
    Show,
    /// Montrer la mise à jour disponible.
    Update,
    /// Position et taille de l'icône : x, y, largeur, hauteur.
    Panel([i32; 4]),
    Lights,
    /// 1 = silence, 2 = à fond.
    Timed(i32),
    Profile(i32),
    /// Ouvre ou ferme la petite vue.
    View,
    /// Un jeu commence ou finit.
    Playing(bool),
    /// Les réglages ont changé hors de la fenêtre.
    Changed,
    Quit,
}
type Handler = Box<dyn Fn(Action)>;
thread_local!(static ACTIONS: RefCell<Option<Handler>> = const { RefCell::new(None) });

fn send(action: Action) {
    let _ = slint::invoke_from_event_loop(move || ACTIONS.with_borrow(|f| f.iter().for_each(|f| f(action))));
}

/// Raccourci clavier ; appelé depuis un autre fil.
pub fn hotkey(id: i32) {
    send(if id >= PROFILE_KEYS { Action::Profile(id - PROFILE_KEYS) } else { Action::Lights });
}

pub fn playing(on: bool) {
    send(Action::Playing(on));
}

pub fn quit() {
    send(Action::Quit);
}

pub fn changed() {
    send(Action::Changed);
}

#[repr(C)]
struct NotifyIcon {
    size: u32,
    window: isize,
    id: u32,
    flags: u32,
    message: u32,
    icon: isize,
    tip: [u16; 128],
    state: u32,
    mask: u32,
    text: [u16; 256],
    version: u32,
    title: [u16; 64],
    kind: u32,
    guid: [u8; 16],
    large: isize,
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(action: u32, data: *const NotifyIcon) -> i32;
}

/// Fenêtre de l'icône, pour lui faire porter les notifications.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn modify(flags: u32, change: impl FnOnce(&mut NotifyIcon)) -> bool {
    let mut n: NotifyIcon = unsafe { std::mem::zeroed() };
    (n.size, n.window, n.flags) = (std::mem::size_of::<NotifyIcon>() as u32, WINDOW.load(Relaxed), flags);
    change(&mut n);
    // tray-icon ne donne pas le numéro de l'icône : le premier est 1
    n.window != 0 && (0..4).any(|id| {
        n.id = id;
        unsafe { Shell_NotifyIconW(1, &n) != 0 }
    })
}

fn fill(to: &mut [u16], text: &str) {
    let mut end = 0;
    for c in text.chars() {
        if end + c.len_utf16() >= to.len() {
            break;
        }
        end += c.encode_utf16(&mut to[end..]).len();
    }
}

/// `kind` : 1 information, 2 attention, 3 erreur.
fn balloon(title: &str, text: &str, kind: u32) {
    const INFO: u32 = 0x10;
    let shown = modify(INFO, |n| {
        fill(&mut n.title, title);
        fill(&mut n.text, text);
        n.kind = kind;
    });
    if !shown {
        journal::log("notification refusée par Windows");
    }
}

/// Simple information, sans signe d'alerte.
pub fn inform(title: &str, text: &str) {
    balloon(title, text, 1);
}

/// Notification Windows, depuis n'importe quel fil.
pub fn notify(title: &str, text: &str, critical: bool) {
    balloon(title, text, if critical { 3 } else { 2 });
    // pendant un jeu, Windows range les notifications sans les montrer
    if critical {
        system::alarm();
    }
}

/// Texte au survol de l'icône.
pub fn tip(text: &str) {
    const TIP: u32 = 4;
    modify(TIP, |n| fill(&mut n.tip, text));
}

struct Panel {
    app: slint::Weak<App>,
    engine: Arc<Engine>,
    window: Flyout,
    timer: Timer,
    hidden: Cell<Option<Instant>>,
    ticks: Cell<u32>,
}

impl Panel {
    fn new(app: &App, engine: &Arc<Engine>) -> Result<Rc<Self>, slint::PlatformError> {
        let window = Flyout::new()?;
        window.set_window_title(FLYOUT.into());
        window.set_app_icon(app.get_app_icon());
        let p = Rc::new(Self { app: app.as_weak(), engine: engine.clone(), window, timer: Timer::default(), hidden: Cell::new(None), ticks: Cell::new(0) });
        let w = &p.window;
        // le panneau passe par les mêmes actions que la fenêtre principale
        let on = |f: fn(&App)| {
            let p = Rc::downgrade(&p);
            move || {
                if let Some(p) = p.upgrade() {
                    f(&p.app.unwrap());
                    p.push();
                }
            }
        };
        let pick = |f: fn(&App, i32)| {
            let p = Rc::downgrade(&p);
            move |i| {
                if let Some(p) = p.upgrade() {
                    f(&p.app.unwrap(), i);
                    p.push();
                }
            }
        };
        w.on_profile_applied(pick(|a, i| a.invoke_profile_applied(i)));
        w.on_curve_picked(pick(|a, i| a.invoke_curve_picked(i)));
        w.on_lights_toggled(on(|_| send(Action::Lights)));
        w.on_timed_picked(|i| send(Action::Timed(i)));
        let weak = app.as_weak();
        w.on_brightness_changed(move |v| {
            let a = weak.unwrap();
            a.set_brightness(v);
            a.invoke_params_changed();
        });
        w.on_open_clicked(|| send(Action::Show));
        w.on_update_clicked(|| send(Action::Update));
        w.on_quit_clicked(|| {
            journal::log("« Quitter » dans le panneau rapide");
            send(Action::Quit)
        });
        Ok(p)
    }

    fn push(&self) {
        let (a, w) = (self.app.unwrap(), &self.window);
        push_status_text(&a, &self.engine);
        update::push(&a);
        w.set_update_version(a.get_update_version());
        w.set_profiles(a.get_profiles());
        w.set_lights_on(a.get_lights_on());
        w.set_brightness(a.get_brightness());
        w.set_curve(if a.get_cooling_enabled() { a.get_curve() } else { -1 });
        w.set_liquid(a.get_liquid());
        w.set_gpu(a.get_gpu());
        w.set_cpu(a.get_cpu());
        w.set_battery(a.get_battery());
        w.set_timed(a.get_timed());
        w.set_timed_text(a.get_timed_text());
        w.set_cooling_enabled(a.get_cooling_enabled());
        sync_timed(&self.engine);
    }

    fn open(self: &Rc<Self>, icon: [i32; 4]) {
        if self.timer.running() {
            return self.close();
        }
        if self.hidden.get().is_some_and(|t| t.elapsed() < DEBOUNCE) {
            return;
        }
        self.engine.watched.store(true, Relaxed);
        self.engine.refresh();
        self.push();
        let w = self.window.window();
        // d'abord hors de l'écran : la taille n'est connue qu'une fois affiché
        w.set_position(PhysicalPosition::new(-32000, -32000));
        if self.window.show().is_err() {
            return;
        }
        system::style_popup(FLYOUT);
        let size = w.size();
        let area = system::work_area(icon[0], icon[1]);
        let (sw, sh) = (size.width as i32, size.height as i32);
        let gap = (12.0 * w.scale_factor()) as i32;
        let x = (icon[0] + icon[2] / 2 - sw / 2).min(area[2] - sw - gap).max(area[0] + gap);
        let above = icon[1].min(area[3]) - sh - gap;
        let y = if above >= area[1] { above } else { (icon[1] + icon[3]).max(area[1]) + gap };
        w.set_position(PhysicalPosition::new(x, y));
        system::focus_window(FLYOUT);
        let p = Rc::downgrade(self);
        self.ticks.set(0);
        self.timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
            let Some(p) = p.upgrade() else { return };
            let n = p.ticks.get() + 1;
            p.ticks.set(n);
            // comme les panneaux de Windows : un clic ailleurs le ferme
            if n > 3 && !system::is_foreground(FLYOUT) {
                p.close();
            } else if n % 10 == 0 {
                p.push();
            }
        });
    }

    fn close(&self) {
        if self.timer.running() {
            self.timer.stop();
            let _ = self.window.hide();
            self.hidden.set(Some(Instant::now()));
            self.engine.watched.store(self.app.unwrap().window().is_visible(), Relaxed);
        }
    }
}

pub fn start(app: &App, engine: &Arc<Engine>, show: impl Fn() + 'static, lights: impl Fn() + 'static, changed: impl Fn() + 'static) -> Result<TrayIcon, Box<dyn std::error::Error>> {
    let (open, lights_item, quit) = (MenuItem::new("", true, None), CheckMenuItem::new("", true, engine.config().lights_on, None), MenuItem::new("", true, None));
    let profiles = Submenu::new("", true);
    let view = CheckMenuItem::new("", true, false, None);
    let timed = [CheckMenuItem::new("", true, false, None), CheckMenuItem::new("", true, false, None)];
    let menu = Menu::with_items(&[&open, &profiles, &lights_item, &view, &PredefinedMenuItem::separator(), &timed[0], &timed[1], &PredefinedMenuItem::separator(), &quit])?;
    let timed_ids = [timed[0].id().clone(), timed[1].id().clone()];
    MENU.set(Some(MenuState { open: open.clone(), quit: quit.clone(), profiles, lights: lights_item.clone(), view: view.clone(), timed, shown: vec![] }));
    speak();
    let icon = Icon::from_rgba(icon_pixels(32), 32, 32)?;
    let tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip("Lueur").with_icon(icon).build()?;
    WINDOW.store(tray.window_handle() as isize, Relaxed);

    let (panel, weak) = (Panel::new(app, engine)?, app.as_weak());
    ACTIONS.set(Some(Box::new(move |action| match action {
        Action::Show => {
            panel.close();
            show();
        }
        Action::Update => {
            panel.close();
            weak.unwrap().set_page(SETTINGS_PAGE);
            show();
        }
        Action::Panel(icon) => panel.open(icon),
        Action::Lights => {
            lights();
            panel.push();
        }
        Action::Timed(i) => {
            weak.unwrap().invoke_timed_picked(i);
            panel.push();
        }
        Action::View => weak.unwrap().invoke_view_toggled(),
        Action::Playing(on) => weak.unwrap().invoke_game_changed(on),
        Action::Profile(i) => {
            // Windows a déjà basculé la coche cliquée : on redessine le menu
            MENU.with_borrow_mut(|t| t.iter_mut().for_each(|t| t.shown.clear()));
            weak.unwrap().invoke_profile_applied(i);
            panel.push();
        }
        Action::Changed => {
            changed();
            panel.push();
        }
        Action::Quit => {
            panel.close();
            let _ = slint::quit_event_loop();
        }
    })));

    let (open_id, lights_id, quit_id, view_id) = (open.id().clone(), lights_item.id().clone(), quit.id().clone(), view.id().clone());
    MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
        if ev.id == open_id {
            send(Action::Show)
        } else if ev.id == lights_id {
            send(Action::Lights)
        } else if ev.id == view_id {
            send(Action::View)
        } else if let Some(i) = timed_ids.iter().position(|id| ev.id == *id) {
            send(Action::Timed(i as i32 + 1))
        } else if let Some(i) = ev.id.0.strip_prefix(PROFILE_ID).and_then(|n| n.parse().ok()) {
            send(Action::Profile(i))
        } else if ev.id == quit_id {
            journal::log("« Quitter » dans le menu");
            send(Action::Quit)
        }
    })));
    let e = engine.clone();
    std::thread::spawn(move || {
        command::listen(|c| match c {
            Command::Profile(name) => e.config().profiles.iter().position(|p| p.name == name).into_iter().for_each(|i| send(Action::Profile(i as i32))),
            Command::Lights(on) if on == Some(e.config().lights_on) => {}
            Command::Lights(_) => send(Action::Lights),
        })
    });
    let doubled = std::sync::Mutex::new(None::<Instant>);
    TrayIconEvent::set_event_handler(Some(move |ev| {
        let mut doubled = doubled.lock().unwrap_or_else(|e| e.into_inner());
        match ev {
            TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
                *doubled = Some(Instant::now());
                send(Action::Show)
            }
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } if doubled.is_none_or(|t| t.elapsed() > DEBOUNCE) => {
                send(Action::Panel([rect.position.x as i32, rect.position.y as i32, rect.size.width as i32, rect.size.height as i32]))
            }
            _ => {}
        }
    }));
    for (name, action) in [(SHOW, Action::Show), (QUIT, Action::Quit)] {
        let signal = system::Signal::new(name);
        std::thread::spawn(move || {
            while signal.wait() {
                if name == QUIT {
                    journal::log("lueur --quitter");
                }
                send(action);
            }
        });
    }
    Ok(tray)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_layout() {
        assert_eq!(std::mem::size_of::<NotifyIcon>(), 976);
        let mut t = [0u16; 4];
        fill(&mut t, "éé🔋");
        assert_eq!(t, [233, 233, 0, 0], "jamais un caractère coupé en deux");
        fill(&mut t, "abcdef");
        assert_eq!(t[3], 0);
    }
}
