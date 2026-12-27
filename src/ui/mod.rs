//! Fenêtre principale.

mod assets;
mod chart;
mod pages;
mod theme;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::Result;
use gpui::{
    AnyElement, App as Gpui, AppContext, Bounds, Context, FocusHandle, Image, ImageFormat, KeyBinding, Menu, MenuItem,
    RenderImage, SharedString, TitlebarOptions, Window, WindowBounds, WindowOptions, actions, div, img, prelude::*, px,
    rgb, size,
};

use crate::{
    apps::{self, App},
    controller::{Controller, Phase},
    model::{ANY_VPN, AppId, AppRule, Config, Kind, KnownIface},
    monitor::{self, Monitor},
};
use assets::{Assets, LOADING, LOGO, LOGO_INTRO, LOGO_INTRO_DURATION};
use theme::*;

actions!(netpick, [Quit]);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Overview,
    Apps,
    Interfaces,
    Settings,
}

enum Logo {
    /// L'intro se décode : la place reste vide.
    Pending,
    Intro(Arc<RenderImage>),
    Still,
}

pub struct NetPick {
    page: Page,
    logo: Logo,
    config: Config,
    controller: Controller,
    monitor: Monitor,
    phase: Phase,
    installed: BTreeMap<AppId, String>,
    selected: Option<AppId>,
    search: String,
    search_focus: FocusHandle,
    /// Durée affichée par les graphiques, en secondes.
    range: usize,
    /// Graphique survolé et position du curseur.
    hover: Option<(SharedString, f32)>,
    error: Option<String>,
}

pub fn run() -> Result<()> {
    let config = Config::load()?;
    let controller = Controller::new(config.clone())?;
    gpui_platform::application().with_assets(Assets).run(move |cx: &mut Gpui| {
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus([Menu::new("NetPick").items([MenuItem::action("Quitter NetPick", Quit)])]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1120.), px(760.)), cx))),
            window_min_size: Some(size(px(900.), px(560.))),
            titlebar: Some(TitlebarOptions { title: Some("NetPick".into()), ..Default::default() }),
            ..Default::default()
        };
        cx.open_window(options, |_, cx| cx.new(|cx| NetPick::new(config, controller, cx))).detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}

impl NetPick {
    fn new(config: Config, controller: Controller, cx: &mut Context<Self>) -> Self {
        cx.on_app_quit(|this, _| {
            if !this.config.keep_engine {
                this.controller.stop();
            }
            async {}
        })
        .detach();

        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let installed = executor.spawn(async { apps::installed() }).await;
            let known = this.update(cx, |this, _| {
                this.installed.extend(installed.into_iter().map(|a| (a.id, a.name)));
            });
            if known.is_err() {
                return;
            }
            for tick in 0u64.. {
                // Le parcours des sockets est plus coûteux : une fois sur deux.
                let sample = executor.spawn(async move { monitor::sample(tick.is_multiple_of(2)) }).await;
                let alive = this.update(cx, |this, cx| {
                    this.monitor.ingest(sample);
                    this.refresh();
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
                executor.timer(Duration::from_secs(1)).await;
            }
        })
        .detach();
        Self::play_intro(cx);

        Self {
            page: Page::Overview,
            logo: Logo::Pending,
            config,
            controller,
            monitor: Monitor::default(),
            phase: Phase::Stopped,
            installed: BTreeMap::new(),
            selected: None,
            search: String::new(),
            search_focus: cx.focus_handle(),
            range: 60,
            hover: None,
            error: None,
        }
    }

    /// Joue le logo animé une fois, puis laisse la place au logo fixe.
    fn play_intro(cx: &mut Context<Self>) {
        let svg = cx.svg_renderer();
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let image = Image::from_bytes(ImageFormat::Webp, LOGO_INTRO.to_vec());
            let intro = executor.spawn(async move { image.to_image_data(svg) }).await.ok();
            if let Some(intro) = intro.clone() {
                let _ = this.update(cx, |this, cx| {
                    this.logo = Logo::Intro(intro);
                    cx.notify();
                });
                executor.timer(LOGO_INTRO_DURATION).await;
            }
            let _ = this.update(cx, |this, cx| {
                this.logo = Logo::Still;
                // Une vingtaine de mégaoctets une fois décodée.
                if let Some(intro) = intro {
                    cx.drop_image(intro, None);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh(&mut self) {
        let (phase, status) = self.controller.snapshot();
        self.phase = phase;
        self.monitor.merge(status);

        // Retenir les nouvelles interfaces : elles restent proposées (et gardent
        // leur couleur) quand elles sont débranchées.
        let mut changed = false;
        for iface in &self.monitor.host.ifaces {
            let seen = KnownIface { key: iface.key.clone(), label: iface.label.clone(), kind: iface.kind };
            match self.config.known.iter_mut().find(|k| k.key == seen.key) {
                Some(known) if *known == seen => {}
                Some(known) => {
                    *known = seen;
                    changed = true;
                }
                None if iface.online => {
                    self.config.known.push(seen);
                    changed = true;
                }
                None => {}
            }
        }
        if changed {
            self.save();
        }
    }

    fn save(&mut self) {
        self.error = self.config.save().err().map(|e| format!("Configuration non enregistrée : {e:#}"));
        self.controller.set_config(&self.config);
    }

    /// Modifie la configuration, l'enregistre et la transmet au moteur.
    fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Config)) {
        change(&mut self.config);
        self.save();
        cx.notify();
    }

    fn edit_rule(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut AppRule)) {
        let Some(id) = self.selected.clone() else { return };
        let name = self.app_name(&id);
        self.edit(cx, |config| {
            let rule = config.rules.entry(id.clone()).or_default();
            rule.name = name;
            change(rule);
            // Une règle qui ne dit rien équivaut à la politique par défaut.
            if rule.is_default() {
                config.rules.remove(&id);
            }
        });
    }

    fn app_name(&self, id: &str) -> String {
        let used = self.monitor.usage.get(id).map(|u| u.name.clone());
        let ruled = || self.config.rules.get(id).map(|r| r.name.clone());
        let installed = || self.installed.get(id).cloned();
        used.or_else(ruled).or_else(installed).unwrap_or_else(|| id.to_owned())
    }

    fn add_app(&mut self, app: App) {
        self.installed.insert(app.id.clone(), app.name);
        self.selected = Some(app.id);
        self.search.clear();
    }

    fn is_online(&self, key: &str) -> bool {
        self.monitor.host.ifaces.iter().any(|i| i.online && (i.key == key || (key == ANY_VPN && i.kind == Kind::Vpn)))
    }

    fn iface_label(&self, key: &str) -> String {
        if key == ANY_VPN {
            return "N'importe quel VPN".into();
        }
        self.config.known.iter().find(|k| k.key == key).map_or_else(|| key.to_owned(), |k| k.label.clone())
    }

    fn iface_color(&self, key: &str) -> gpui::Rgba {
        series(self.config.known.iter().position(|k| k.key == key).unwrap_or(usize::MAX))
    }

    fn nav(&self, page: Page, label: &'static str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.page == page;
        div()
            .id(label)
            .px_3()
            .py_2()
            .rounded_md()
            .text_sm()
            .cursor_pointer()
            .text_color(rgb(if current { TEXT } else { MUTED }))
            .when(current, |d| d.bg(rgb(RAISED)))
            .hover(|s| s.bg(rgb(RAISED)))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.page = page;
                this.hover = None;
                cx.notify();
            }))
    }

    fn logo(&self) -> impl IntoElement + use<> {
        let image = match &self.logo {
            Logo::Pending => None,
            Logo::Intro(intro) => Some(img(intro.clone()).id("logo-intro")),
            Logo::Still => Some(img(LOGO).id("logo")),
        };
        div().w(px(141.)).h(px(24.)).mx_3().mt_2().mb_4().children(image.map(|i| i.size_full()))
    }

    fn engine_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (color, state, detail) = match &self.phase {
            Phase::Running => (GOOD, "● Règles appliquées", None),
            Phase::Starting => (WARNING, "Démarrage…", Some("Autorisation demandée par le système".to_string())),
            Phase::Stopped => (WARNING, "○ Règles inactives", Some("Le système choisit seul les interfaces".into())),
            Phase::Failed(e) => (CRITICAL, "✕ Échec", Some(e.clone())),
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(rgb(BG))
            .border_1()
            .border_color(rgb(color))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .when(self.phase == Phase::Starting, |d| d.child(img(LOADING).id("loading").size(px(32.))))
                    .child(state),
            )
            .children(detail.map(muted))
            .child(match self.phase {
                Phase::Running => button("engine", "Désactiver", RAISED)
                    .on_click(cx.listener(|this, _, _, _| this.controller.stop()))
                    .into_any_element(),
                Phase::Starting => div().into_any_element(),
                _ => button("engine", "Activer", ACCENT)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.controller.start();
                        this.phase = Phase::Starting;
                        cx.notify();
                    }))
                    .into_any_element(),
            })
    }
}

impl Render for NetPick {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page: AnyElement = match self.page {
            Page::Overview => self.overview(cx).into_any_element(),
            Page::Apps => self.apps_page(cx).into_any_element(),
            Page::Interfaces => self.interfaces(cx).into_any_element(),
            Page::Settings => self.settings(cx).into_any_element(),
        };
        div()
            .flex()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .justify_between()
                    .w(px(210.))
                    .h_full()
                    .p_3()
                    .bg(rgb(SURFACE))
                    .border_r_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(self.logo())
                            .child(self.nav(Page::Overview, "Vue d'ensemble", cx))
                            .child(self.nav(Page::Apps, "Applications", cx))
                            .child(self.nav(Page::Interfaces, "Interfaces", cx))
                            .child(self.nav(Page::Settings, "Réglages", cx)),
                    )
                    .child(self.engine_panel(cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(self.error.clone().map(|e| div().p_2().text_sm().bg(rgb(CRITICAL)).child(e)))
                    .child(div().flex_1().min_h_0().child(page)),
            )
    }
}
