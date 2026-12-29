//! Icône de la zone de notification : un clic ouvre le panneau rapide, un double
//! clic ouvre l'app, un clic droit ouvre le menu.

use crate::auto_ui::PROFILE_KEYS;
use crate::engine::Engine;
use crate::ui::{icon_pixels, push_status_text, App, Flyout, SETTINGS_PAGE};
use crate::{journal, system, update, QUIT, SHOW};
use slint::{ComponentHandle, PhysicalPosition, Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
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
    profiles: Submenu,
    lights: CheckMenuItem,
    shown: Vec<(String, bool)>,
}
thread_local!(static MENU: RefCell<Option<MenuState>> = const { RefCell::new(None) });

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

/// Actions demandées depuis l'icône, exécutées sur le fil de l'interface.
#[derive(Clone, Copy)]
enum Action {
    Show,
    /// Montrer la mise à jour disponible.
    Update,
    /// Position et taille de l'icône : x, y, largeur, hauteur.
    Panel([i32; 4]),
    Lights,
    Profile(i32),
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

pub fn quit() {
    send(Action::Quit);
}

pub fn changed() {
    send(Action::Changed);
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
    let (open, lights_item, quit) = (MenuItem::new("Ouvrir Lueur", true, None), CheckMenuItem::new("Lumières", true, engine.config().lights_on, None), MenuItem::new("Quitter", true, None));
    let profiles = Submenu::new("Profils", true);
    let menu = Menu::with_items(&[&open, &profiles, &lights_item, &PredefinedMenuItem::separator(), &quit])?;
    MENU.set(Some(MenuState { profiles, lights: lights_item.clone(), shown: vec![] }));
    let icon = Icon::from_rgba(icon_pixels(32), 32, 32)?;
    let tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip("Lueur").with_icon(icon).build()?;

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

    let (open_id, lights_id, quit_id) = (open.id().clone(), lights_item.id().clone(), quit.id().clone());
    MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
        if ev.id == open_id {
            send(Action::Show)
        } else if ev.id == lights_id {
            send(Action::Lights)
        } else if let Some(i) = ev.id.0.strip_prefix(PROFILE_ID).and_then(|n| n.parse().ok()) {
            send(Action::Profile(i))
        } else if ev.id == quit_id {
            journal::log("« Quitter » dans le menu");
            send(Action::Quit)
        }
    })));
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
