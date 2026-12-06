//! The launcher's window: a header, a toolbar, the apps as cards or rows, and a footer.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use launcher_core::store::State;
use launcher_core::updater::Phase;
use launcher_core::{Manifest, Version};

use crate::config::{self, Config, PRODUCT_NAME, SUITE_LABEL};
use crate::theme::{
    self, ACCENT_INK, BAD, BG, BODY, BORDER_POPOVER, CARD_HOVER, CONTROL, DIM, INK, LINE,
    LINE_EDGE, LINE_STRONG, MUTED, ON_WHITE, SURFACE, TOP_BAR, WARN, semibold, wide, wide_heavy,
};
use crate::widgets::{self as w, Icon, Kind};

/// The jobs key for the launcher's own update (app ids can't contain a space).
const SELF: &str = "launcher self";
/// Cards are at least this wide; the grid fits as many columns as it can.
const CARD_MIN_W: f32 = 330.0;
const CARD_H: f32 = 320.0;
const ROW_H: f32 = 64.0;
const PAD: f32 = 20.0;
const SORTS: [(&str, &str); 3] = [
    ("name", "Name (A–Z)"),
    ("name-desc", "Name (Z–A)"),
    ("recent", "Recently updated"),
];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub fn run(config: anyhow::Result<Config>) -> Result<(), String> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(PRODUCT_NAME)
        .with_inner_size([1180.0, 800.0])
        .with_min_inner_size([560.0, 420.0]);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        PRODUCT_NAME,
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            Ok(match config {
                Ok(config) => Box::new(LauncherApp::new(config)) as Box<dyn eframe::App>,
                Err(e) => Box::new(ErrorApp(format!("{e:#}"))),
            })
        }),
    )
    .map_err(|e| e.to_string())
}

/// The icon for the title bar, taskbar and (when not run from the .app) the Dock. Drawn by
/// scripts/make-icon.py; macOS gets the version with Apple's margin, like other Dock icons.
fn window_icon() -> Option<egui::IconData> {
    let png: &[u8] = if cfg!(target_os = "macos") {
        include_bytes!("../../../assets/icon/icon-macos-256.png")
    } else {
        include_bytes!("../../../assets/icon/icon-256.png")
    };
    eframe::icon_data::from_png_bytes(png).ok()
}

enum Event {
    Checked {
        id: String,
        result: Result<Manifest, String>,
    },
    Progress {
        id: String,
        phase: Phase,
    },
    Finished {
        id: String,
        result: Result<String, String>,
    },
    SelfReady(Result<std::path::PathBuf, String>),
}

struct Job {
    label: String,
    /// `None` while there's nothing to measure (unpacking, removing).
    fraction: Option<f32>,
    cancel: Arc<AtomicBool>,
}

struct Toast {
    text: String,
    error: bool,
    until: Instant,
}

/// What a click asked for, carried out once the frame is drawn.
enum Act {
    Install(String),
    Cancel(String),
    Open(String),
    Rollback(String),
    AskUninstall(String),
    Uninstall(String),
    Notes(String),
    Pin(String),
    Url(String),
    SelfUpdate,
    Check,
    UpdateAll,
    Settings,
}

/// One app as the window shows it.
struct Row {
    id: String,
    name: String,
    tagline: String,
    description: String,
    badge: Option<String>,
    color: Color32,
    releases_url: Option<String>,
    installed: Option<Version>,
    previous: Option<Version>,
    latest: Option<Version>,
    has_build: bool,
    error: Option<String>,
    checking: bool,
    updated: Option<String>,
    /// `yyyymmdd` of the latest release, for "Recently updated".
    ts: u32,
    pinned: bool,
    job: Option<(String, Option<f32>)>,
}

impl Row {
    fn update(&self) -> bool {
        self.has_build && matches!((&self.installed, &self.latest), (Some(i), Some(l)) if l > i)
    }

    fn installable(&self) -> bool {
        self.installed.is_none() && self.has_build
    }

    /// The version strip: grey text, then text in the app's colour.
    fn strip(&self) -> (String, String) {
        match (&self.installed, &self.latest) {
            (Some(i), Some(l)) if self.update() => (format!("{i} → "), l.to_string()),
            (Some(i), _) => (String::new(), format!("v{i}")),
            (None, Some(l)) => (format!("v{l}"), String::new()),
            (None, None) if self.checking => ("Checking…".into(), String::new()),
            (None, None) => ("—".into(), String::new()),
        }
    }

    fn chip(&self) -> Option<(&'static str, Color32)> {
        if self.update() {
            Some(("Update available", WARN))
        } else if self.installable() {
            Some(("Available to install", ACCENT_INK))
        } else if self.error.is_some() {
            Some(("Couldn't check", BAD))
        } else if self.installed.is_none() && self.checking {
            Some(("Checking", MUTED))
        } else if self.latest.is_some() && !self.has_build {
            Some(("Not for this computer", MUTED))
        } else {
            None
        }
    }

    fn letter(&self) -> String {
        self.name
            .chars()
            .find(|c| c.is_alphanumeric())
            .map_or('?', |c| c.to_ascii_uppercase())
            .to_string()
    }
}

struct LauncherApp {
    config: Arc<Config>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    state: State,
    latest: HashMap<String, Result<Manifest, String>>,
    jobs: HashMap<String, Job>,
    pending_checks: usize,
    last_check: Option<Instant>,
    checked_at: Option<Instant>,
    last_reload: Instant,
    toasts: Vec<Toast>,
    /// Automatic updates already tried, so a failing one isn't retried on every check.
    auto_tried: HashSet<(String, Version)>,
    updates_tab: bool,
    query: String,
    notes_for: Option<String>,
    confirm_uninstall: Option<String>,
    settings_open: bool,
    bell_seen: bool,
}

impl LauncherApp {
    fn new(config: Config) -> Self {
        let (tx, rx) = channel();
        let state = config.updater.store.load();
        Self {
            config: Arc::new(config),
            tx,
            rx,
            state,
            latest: HashMap::new(),
            jobs: HashMap::new(),
            pending_checks: 0,
            last_check: None,
            checked_at: None,
            last_reload: Instant::now(),
            toasts: Vec::new(),
            auto_tried: HashSet::new(),
            updates_tab: false,
            query: String::new(),
            notes_for: None,
            confirm_uninstall: None,
            settings_open: false,
            bell_seen: false,
        }
    }

    // ---- work ----------------------------------------------------------------------------------

    fn check_all(&mut self, ctx: &egui::Context) {
        self.last_check = Some(Instant::now());
        let targets: Vec<(String, String, String)> = self
            .config
            .catalog
            .apps
            .iter()
            .map(|a| (a.id.clone(), a.id.clone(), a.manifest_url.clone()))
            .chain(std::iter::once((
                SELF.to_string(),
                config::LAUNCHER_ID.to_string(),
                self.config.launcher_manifest_url.clone(),
            )))
            .collect();
        self.pending_checks += targets.len();
        for (key, app_id, url) in targets {
            let (config, tx, ctx) = (self.config.clone(), self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let result = config
                    .updater
                    .fetch_manifest(&app_id, &url)
                    .map_err(|e| format!("{e:#}"));
                if let Err(e) = &result {
                    eprintln!("{app_id}: couldn't check for updates: {e}");
                }
                let _ = tx.send(Event::Checked { id: key, result });
                ctx.request_repaint();
            });
        }
    }

    fn start_install(&mut self, ctx: &egui::Context, id: &str) {
        let Some(Ok(manifest)) = self.latest.get(id).cloned() else {
            return;
        };
        if self.jobs.contains_key(id) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.jobs.insert(
            id.to_string(),
            Job {
                label: "Starting".into(),
                fraction: None,
                cancel: cancel.clone(),
            },
        );
        let (config, tx, ctx, id) = (
            self.config.clone(),
            self.tx.clone(),
            ctx.clone(),
            id.to_string(),
        );
        std::thread::spawn(move || {
            let mut progress = progress_sender(&tx, &ctx, &id);
            let name = config
                .catalog
                .get(&id)
                .map_or(id.clone(), |a| a.name.clone());
            let result = config
                .updater
                .install(&manifest, &mut progress, &cancel)
                .map(|v| format!("{name} {v} is ready"))
                .map_err(|e| format!("{name}: {e:#}"));
            drop(progress);
            let _ = tx.send(Event::Finished { id, result });
            ctx.request_repaint();
        });
    }

    fn start_uninstall(&mut self, ctx: &egui::Context, id: &str) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.jobs.insert(
            id.to_string(),
            Job {
                label: "Removing".into(),
                fraction: None,
                cancel,
            },
        );
        let name = self.name_of(id);
        let (config, tx, ctx, id) = (
            self.config.clone(),
            self.tx.clone(),
            ctx.clone(),
            id.to_string(),
        );
        std::thread::spawn(move || {
            let result = config
                .updater
                .uninstall(&id)
                .map(|()| format!("{name} was removed"))
                .map_err(|e| format!("{name}: {e:#}"));
            let _ = tx.send(Event::Finished { id, result });
            ctx.request_repaint();
        });
    }

    fn start_self_update(&mut self, ctx: &egui::Context) {
        let Some(Ok(manifest)) = self.latest.get(SELF).cloned() else {
            return;
        };
        if self.jobs.contains_key(SELF) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.jobs.insert(
            SELF.into(),
            Job {
                label: "Starting".into(),
                fraction: None,
                cancel: cancel.clone(),
            },
        );
        let (config, tx, ctx) = (self.config.clone(), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut progress = progress_sender(&tx, &ctx, SELF);
            let dir = config::self_update_dir(&config);
            let result = std::fs::create_dir_all(&dir)
                .map_err(anyhow::Error::from)
                .and_then(|()| {
                    launcher_core::self_update::apply(
                        &config.updater.http,
                        &manifest,
                        &dir,
                        &mut progress,
                        &cancel,
                    )
                })
                .map_err(|e| format!("{PRODUCT_NAME} couldn't update: {e:#}"));
            drop(progress);
            let _ = tx.send(Event::SelfReady(result));
            ctx.request_repaint();
        });
    }

    fn handle(&mut self, ctx: &egui::Context, event: Event) {
        match event {
            Event::Checked { id, result } => {
                self.pending_checks = self.pending_checks.saturating_sub(1);
                if self.pending_checks == 0 {
                    self.checked_at = Some(Instant::now());
                }
                self.latest.insert(id.clone(), result);
                let rows = self.rows();
                let offered = rows
                    .iter()
                    .find(|r| r.id == id)
                    .filter(|r| r.update())
                    .and_then(|r| r.latest.clone());
                if self.state.settings.auto_update
                    && let Some(version) = offered
                    && self.auto_tried.insert((id.clone(), version))
                {
                    self.start_install(ctx, &id);
                }
            }
            Event::Progress { id, phase } => {
                if let Some(job) = self.jobs.get_mut(&id) {
                    (job.label, job.fraction) = match phase {
                        Phase::Downloading { done, total } => {
                            let fraction = if total == 0 {
                                0.0
                            } else {
                                done as f32 / total as f32
                            };
                            (
                                format!("Downloading {}%", (fraction * 100.0).round()),
                                Some(fraction),
                            )
                        }
                        Phase::Installing => ("Installing".into(), None),
                    };
                }
            }
            Event::Finished { id, result } => {
                self.jobs.remove(&id);
                self.state = self.config.updater.store.load();
                match result {
                    Err(e) if e.ends_with(launcher_core::http::CANCELLED) => {}
                    Err(e) => self.toast(e, true),
                    Ok(message) => self.toast(message, false),
                }
            }
            Event::SelfReady(result) => {
                self.jobs.remove(SELF);
                match result.and_then(|program| {
                    launcher_core::self_update::restart(&program, &[]).map_err(|e| format!("{e:#}"))
                }) {
                    Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(e) if e.ends_with(launcher_core::http::CANCELLED) => {}
                    Err(e) => self.toast(e, true),
                }
            }
        }
    }

    fn apply(&mut self, ctx: &egui::Context, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::Install(id) => self.start_install(ctx, &id),
                Act::Cancel(id) => {
                    if let Some(job) = self.jobs.get(&id) {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                }
                Act::Open(id) => match self.config.updater.launch(&id, &[]) {
                    Ok(_) => self.toast(format!("Opening {}…", self.name_of(&id)), false),
                    Err(e) => self.toast(format!("{e:#}"), true),
                },
                Act::Rollback(id) => {
                    match self.config.updater.rollback(&id) {
                        Ok(v) => self.toast(format!("{} is back on {v}", self.name_of(&id)), false),
                        Err(e) => self.toast(format!("{e:#}"), true),
                    }
                    self.state = self.config.updater.store.load();
                }
                Act::AskUninstall(id) => self.confirm_uninstall = Some(id),
                Act::Uninstall(id) => self.start_uninstall(ctx, &id),
                Act::Notes(id) => self.notes_for = Some(id),
                Act::Pin(id) => {
                    let mut settings = self.state.settings.clone();
                    match settings.pinned.iter().position(|p| *p == id) {
                        Some(i) => {
                            settings.pinned.remove(i);
                        }
                        None => settings.pinned.push(id),
                    }
                    self.save_settings(settings);
                }
                Act::Url(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
                Act::SelfUpdate => self.start_self_update(ctx),
                Act::Check => {
                    if self.pending_checks == 0 {
                        self.check_all(ctx);
                    }
                }
                Act::UpdateAll => {
                    let ids: Vec<String> = self
                        .rows()
                        .into_iter()
                        .filter(|r| r.update() && r.job.is_none())
                        .map(|r| r.id)
                        .collect();
                    for id in ids {
                        self.start_install(ctx, &id);
                    }
                }
                Act::Settings => self.settings_open = true,
            }
        }
    }

    fn toast(&mut self, text: String, error: bool) {
        let until = Instant::now() + Duration::from_secs(if error { 10 } else { 5 });
        self.toasts.push(Toast { text, error, until });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    fn save_settings(&mut self, settings: launcher_core::store::Settings) {
        self.state.settings = settings.clone();
        if let Err(e) = self.config.updater.store.update(|s| s.settings = settings) {
            self.toast(format!("Couldn't save settings: {e:#}"), true);
        }
    }

    fn name_of(&self, id: &str) -> String {
        self.config
            .catalog
            .get(id)
            .map_or_else(|| id.to_string(), |a| a.name.clone())
    }

    /// The launcher's own newer version, when it has a build for this computer.
    fn launcher_update(&self) -> Option<Version> {
        match self.latest.get(SELF) {
            Some(Ok(m))
                if m.version > self.config.version && m.build_for_this_computer().is_some() =>
            {
                Some(m.version.clone())
            }
            _ => None,
        }
    }

    fn rows(&self) -> Vec<Row> {
        let pinned = &self.state.settings.pinned;
        self.config
            .catalog
            .apps
            .iter()
            .enumerate()
            .map(|(i, app)| {
                let installed = self.state.apps.get(&app.id);
                let latest = self.latest.get(&app.id);
                let manifest = latest.and_then(|r| r.as_ref().ok());
                let date = manifest
                    .and_then(|m| m.pub_date.as_deref())
                    .and_then(date_parts);
                Row {
                    id: app.id.clone(),
                    name: app.name.clone(),
                    tagline: app.tagline.clone(),
                    description: app.description.clone(),
                    badge: app.badge.clone().filter(|b| !b.is_empty()),
                    color: app
                        .color
                        .as_deref()
                        .and_then(theme::parse_color)
                        .unwrap_or(theme::APP_COLORS[i % theme::APP_COLORS.len()]),
                    releases_url: releases_page(&app.manifest_url),
                    installed: installed.map(|i| i.current.clone()),
                    previous: installed.and_then(|i| i.previous.clone()),
                    latest: manifest.map(|m| m.version.clone()),
                    has_build: manifest.is_some_and(|m| m.build_for_this_computer().is_some()),
                    error: latest.and_then(|r| r.as_ref().err().cloned()),
                    checking: latest.is_none(),
                    updated: date.map(|(y, m, d)| format!("{} {d}, {y}", MONTHS[m - 1])),
                    ts: date.map_or(0, |(y, m, d)| y * 10_000 + m as u32 * 100 + d),
                    pinned: pinned.contains(&app.id),
                    job: self
                        .jobs
                        .get(&app.id)
                        .map(|j| (j.label.clone(), j.fraction)),
                }
            })
            .collect()
    }

    /// The rows to show, in order, grouped: installed first, then "Not installed".
    fn sections(&self) -> Vec<(Option<&'static str>, Vec<Row>)> {
        let q = self.query.trim().to_lowercase();
        let mut rows: Vec<Row> = self
            .rows()
            .into_iter()
            .filter(|r| {
                q.is_empty()
                    || [&r.name, &r.tagline, &r.description]
                        .iter()
                        .any(|t| t.to_lowercase().contains(&q))
            })
            .collect();
        let sort = self.state.settings.sort.as_str();
        rows.sort_by(|a, b| {
            b.pinned.cmp(&a.pinned).then_with(|| match sort {
                "name-desc" => b.name.to_lowercase().cmp(&a.name.to_lowercase()),
                "recent" => b.ts.cmp(&a.ts),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            })
        });
        if self.updates_tab {
            let updates: Vec<Row> = rows.into_iter().filter(Row::update).collect();
            return if updates.is_empty() {
                Vec::new()
            } else {
                vec![(None, updates)]
            };
        }
        let (installed, others): (Vec<Row>, Vec<Row>) =
            rows.into_iter().partition(|r| r.installed.is_some());
        [(None, installed), (Some("Not installed"), others)]
            .into_iter()
            .filter(|(_, rows)| !rows.is_empty())
            .collect()
    }

    // ---- drawing -------------------------------------------------------------------------------

    fn header(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let rect = ui.max_rect();
        let mid = rect.center().y;
        let mut job = LayoutJob::default();
        let format = TextFormat {
            font_id: FontId::new(19.0, wide_heavy()),
            color: INK,
            extra_letter_spacing: 0.6,
            ..Default::default()
        };
        job.append(&PRODUCT_NAME.to_uppercase(), 0.0, format);
        let word = w::paint_left(ui, rect.left() + 28.0, mid, w::galley(ui, job));
        let divider = (word.right() + 28.0).round();
        w::vline(ui.painter(), divider, rect.top(), rect.bottom(), LINE_EDGE);
        w::paint_left(
            ui,
            divider + 21.0,
            mid,
            w::galley(ui, w::hud_job(&[(SUITE_LABEL, MUTED)], 12.0, false)),
        );

        let gear = Rect::from_min_max(pos2(rect.right() - 48.0, rect.top()), rect.right_bottom());
        let bell = gear.translate(vec2(-48.0, 0.0));
        w::vline(
            ui.painter(),
            gear.left(),
            rect.top(),
            rect.bottom(),
            LINE_EDGE,
        );
        w::vline(
            ui.painter(),
            bell.left(),
            rect.top(),
            rect.bottom(),
            LINE_EDGE,
        );
        let bell_rect = Rect::from_min_max(pos2(bell.left() + 1.0, bell.top()), bell.max);
        let bell_resp = w::icon_button_at(
            ui,
            egui::Id::unique("bell"),
            bell_rect,
            Icon::Bell,
            "Notices",
            false,
            false,
        );
        if self.launcher_update().is_some() && !self.bell_seen {
            let dot = Rect::from_min_size(
                pos2(bell.center().x + 4.0, bell.center().y - 10.0),
                vec2(6.0, 6.0),
            );
            ui.painter()
                .rect_filled(dot, CornerRadius::ZERO, ACCENT_INK);
        }
        if bell_resp.clicked() {
            self.bell_seen = true;
        }
        egui::Popup::from_toggle_button_response(&bell_resp)
            .align(egui::RectAlign::BOTTOM_END)
            .gap(1.0)
            .width(320.0)
            .show(|ui| self.notices(ui, acts));
        let gear_rect = Rect::from_min_max(pos2(gear.left() + 1.0, gear.top()), gear.max);
        if w::icon_button_at(
            ui,
            egui::Id::unique("gear"),
            gear_rect,
            Icon::Gear,
            "Settings",
            false,
            false,
        )
        .clicked()
        {
            acts.push(Act::Settings);
        }
    }

    fn notices(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        ui.set_width(312.0);
        egui::Frame::new()
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                w::hud(ui, "Notices", 11.0, MUTED);
            });
        let line = ui.cursor().top();
        w::hline(
            ui.painter(),
            ui.max_rect().left(),
            ui.max_rect().right(),
            line,
            LINE,
        );
        egui::Frame::new()
            .inner_margin(Margin::same(12))
            .show(ui, |ui| match self.launcher_update() {
                Some(version) => {
                    ui.label(
                        RichText::new(format!("{PRODUCT_NAME} {version} is ready"))
                            .font(FontId::new(15.0, semibold()))
                            .color(INK),
                    );
                    ui.label(
                        RichText::new(
                            "It installs when the launcher restarts. Your apps stay as they are.",
                        )
                        .color(MUTED),
                    );
                    ui.add_space(6.0);
                    match self.jobs.get(SELF) {
                        Some(job) => {
                            w::hud(ui, &job.label, 12.0, ACCENT_INK);
                            if w::button(ui, "Cancel", Kind::Outline, 0.0, 34.0).clicked() {
                                job.cancel.store(true, Ordering::Relaxed);
                            }
                        }
                        None => {
                            if w::button(ui, "Restart", Kind::Solid, 0.0, 34.0).clicked() {
                                acts.push(Act::SelfUpdate);
                            }
                        }
                    }
                }
                None => {
                    ui.label(RichText::new("No new notices.").color(MUTED));
                }
            });
    }

    fn toolbar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        ui.add_space(18.0);
        let roomy = ui.available_width() >= 1000.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            self.tabs(ui);
            self.refresh(ui, acts);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                self.view_switch(ui);
                if roomy {
                    self.search(ui);
                    self.sort(ui, true);
                    self.update_all(ui, acts);
                }
            });
        });
        if !roomy {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                self.update_all(ui, acts);
                self.sort(ui, false);
                self.search(ui);
            });
        }
        ui.add_space(18.0);
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let (apps, updates) = ui
            .scope(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let kind = |on: bool| if on { Kind::TabOn } else { Kind::TabOff };
                (
                    w::button(ui, "Apps", kind(!self.updates_tab), 0.0, 36.0),
                    w::button(ui, "Updates", kind(self.updates_tab), 0.0, 36.0),
                )
            })
            .inner;
        ui.painter().rect_stroke(
            apps.rect.union(updates.rect),
            CornerRadius::ZERO,
            Stroke::new(1.0, LINE),
            StrokeKind::Inside,
        );
        if apps.clicked() {
            self.updates_tab = false;
        }
        if updates.clicked() {
            self.updates_tab = true;
        }
    }

    fn refresh(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
        let checking = self.pending_checks > 0;
        let turn = if checking {
            ui.ctx().request_repaint();
            ui.input(|i| i.time) as f32 * 6.0
        } else {
            0.0
        };
        let resp = w::icon_button_at(
            ui,
            egui::Id::unique("refresh"),
            rect,
            Icon::Refresh(turn),
            "Check for updates",
            false,
            true,
        );
        if resp.on_hover_text("Check for updates").clicked() {
            acts.push(Act::Check);
        }
    }

    fn update_all(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let count = self
            .rows()
            .iter()
            .filter(|r| r.update() && r.job.is_none())
            .count();
        if count > 0
            && w::button(ui, &format!("Update all ({count})"), Kind::Solid, 0.0, 36.0).clicked()
        {
            acts.push(Act::UpdateAll);
        }
    }

    /// `rtl`: drawn in a right-to-left row, so the combo box goes first.
    fn sort(&mut self, ui: &mut Ui, rtl: bool) {
        let mut sort = self.state.settings.sort.clone();
        let label = SORTS
            .iter()
            .find(|(v, _)| *v == sort)
            .map_or(SORTS[0].1, |(_, l)| *l);
        let mut combo = |ui: &mut Ui| {
            egui::ComboBox::from_id_salt("sort")
                .selected_text(RichText::new(label).size(15.0))
                .width(176.0)
                .show_ui(ui, |ui| {
                    for (value, text) in SORTS {
                        ui.selectable_value(
                            &mut sort,
                            value.to_string(),
                            RichText::new(text).size(15.0),
                        );
                    }
                });
        };
        if rtl {
            combo(ui);
            w::hud(ui, "Sort", 12.0, MUTED);
        } else {
            w::hud(ui, "Sort", 12.0, MUTED);
            combo(ui);
        }
        if sort != self.state.settings.sort {
            let mut settings = self.state.settings.clone();
            settings.sort = sort;
            self.save_settings(settings);
        }
    }

    fn search(&mut self, ui: &mut Ui) {
        ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text(RichText::new("Search apps").color(DIM))
                .font(FontId::new(15.0, FontFamily::Proportional))
                .desired_width(200.0)
                .min_size(vec2(200.0, 36.0))
                .margin(Margin::symmetric(12, 8))
                .align(egui::Align2::LEFT_CENTER),
        );
    }

    fn view_switch(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(70.0, 36.0), Sense::hover());
        ui.painter().rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, LINE),
            StrokeKind::Inside,
        );
        let list = self.state.settings.list_view;
        let grid_r = Rect::from_min_size(rect.min + vec2(1.0, 1.0), vec2(34.0, 34.0));
        let list_r = Rect::from_min_size(rect.min + vec2(35.0, 1.0), vec2(34.0, 34.0));
        let grid = w::icon_button_at(
            ui,
            egui::Id::unique("view-grid"),
            grid_r,
            Icon::Grid,
            "Cards",
            !list,
            false,
        );
        let rows = w::icon_button_at(
            ui,
            egui::Id::unique("view-list"),
            list_r,
            Icon::List,
            "List",
            list,
            false,
        );
        let want = if grid.clicked() {
            Some(false)
        } else if rows.clicked() {
            Some(true)
        } else {
            None
        };
        if let Some(want) = want.filter(|w| *w != list) {
            let mut settings = self.state.settings.clone();
            settings.list_view = want;
            self.save_settings(settings);
        }
    }

    fn content(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let sections = self.sections();
        if sections.is_empty() {
            let text = if self.config.catalog.apps.is_empty() {
                "No apps in catalog.json yet".to_string()
            } else if !self.query.trim().is_empty() {
                format!("No apps match \"{}\"", self.query.trim())
            } else {
                "Everything is up to date".to_string()
            };
            ui.add_space(64.0);
            ui.vertical_centered(|ui| w::hud(ui, &text, 12.0, MUTED));
            return;
        }
        for (label, rows) in &sections {
            if let Some(label) = label {
                ui.add_space(30.0);
                w::hud(ui, label, 12.0, MUTED);
                ui.add_space(14.0);
            }
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if self.state.settings.list_view {
                    self.list(ui, rows, acts)
                } else {
                    self.grid(ui, rows, acts)
                }
            });
        }
    }

    fn grid(&self, ui: &mut Ui, rows: &[Row], acts: &mut Vec<Act>) {
        let width = (ui.available_width() - 1.0).floor();
        let cols = ((width / CARD_MIN_W).floor() as usize).max(1);
        let card_w = width / cols as f32;
        let lines = rows.len().div_ceil(cols);
        let (area, _) = ui.allocate_exact_size(
            vec2(width + 1.0, lines as f32 * CARD_H + 1.0),
            Sense::hover(),
        );
        for (i, row) in rows.iter().enumerate() {
            let (line, col) = (i / cols, i % cols);
            let x0 = (area.left() + col as f32 * card_w).round();
            let x1 = (area.left() + (col + 1) as f32 * card_w).round();
            let y0 = (area.top() + line as f32 * CARD_H).round();
            let rect = Rect::from_min_max(pos2(x0, y0), pos2(x1, y0 + CARD_H));
            let last_in_line = col == cols - 1 || i == rows.len() - 1;
            self.card(ui, rect, row, last_in_line, i + cols < rows.len(), acts);
        }
    }

    fn card(
        &self,
        ui: &mut Ui,
        rect: Rect,
        row: &Row,
        right_edge: bool,
        card_below: bool,
        acts: &mut Vec<Act>,
    ) {
        let painter = ui.painter().clone();
        let (x0, x1, y0, y1) = (rect.left(), rect.right(), rect.top(), rect.bottom());
        painter.rect_filled(rect, CornerRadius::ZERO, SURFACE);
        w::hline(&painter, x0, x1 + 1.0, y0, LINE);
        w::vline(&painter, x0, y0, y1 + 1.0, LINE);
        if right_edge {
            w::vline(&painter, x1, y0, y1 + 1.0, LINE);
        }
        if !card_below {
            w::hline(&painter, x0, x1 + 1.0, y1, LINE);
        }
        if ui.rect_contains_pointer(rect) {
            let outline = Rect::from_min_max(rect.min, rect.max + vec2(1.0, 1.0));
            painter.rect_stroke(
                outline,
                CornerRadius::ZERO,
                Stroke::new(1.0, CARD_HOVER),
                StrokeKind::Inside,
            );
        }
        let id = egui::Id::unique(("card", &row.id));

        // The version strip.
        let (grey, coloured) = row.strip();
        let strip_mid = y0 + 20.5;
        w::paint_left(
            ui,
            x0 + PAD,
            strip_mid,
            w::galley(
                ui,
                w::hud_job(&[(&grey, MUTED), (&coloured, row.color)], 12.0, false),
            ),
        );
        if let Some(url) = &row.releases_url {
            let text = w::galley(ui, w::hud_job(&[("GitHub", MUTED)], 12.0, false));
            let link = Rect::from_min_size(
                pos2(x1 - PAD - text.size().x - 14.0, y0 + 8.0),
                vec2(text.size().x + 14.0, 25.0),
            );
            let resp = ui.interact(link, id.with("github"), Sense::click());
            let color = if resp.hovered() { INK } else { MUTED };
            ui.painter().galley(
                pos2(link.left(), (strip_mid - text.size().y / 2.0).round()),
                text,
                color,
            );
            w::paint_icon(
                ui.painter(),
                pos2(link.right() - 4.0, strip_mid),
                Icon::External,
                color,
            );
            w::focus_ring(ui, link, &resp);
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Link, true, "Releases on GitHub")
            });
            if resp.clicked() {
                acts.push(Act::Url(url.clone()));
            }
        }
        w::hline(&painter, x0, x1, y0 + 40.0, LINE);

        // Icon, name and tagline.
        let icon = Rect::from_min_size(pos2(x0 + PAD, y0 + 61.0), vec2(56.0, 56.0));
        painter.rect_filled(icon, CornerRadius::same(12), row.color);
        let letter = w::galley(
            ui,
            LayoutJob::simple_singleline(row.letter(), FontId::new(26.0, wide_heavy()), ON_WHITE),
        );
        painter.galley(
            (icon.center() - letter.size() / 2.0).round(),
            letter,
            ON_WHITE,
        );
        let tx = icon.right() + 14.0;
        let text_w = x1 - PAD - tx;
        let badge = row.badge.as_ref().map(|b| {
            (
                b,
                w::galley(ui, w::hud_job(&[(b, ACCENT_INK)], 10.5, true))
                    .size()
                    .x
                    + 18.0,
            )
        });
        let name_w = text_w - badge.as_ref().map_or(0.0, |(_, bw)| bw + 10.0);
        let name_mid = if row.tagline.is_empty() {
            icon.center().y
        } else {
            icon.top() + 17.0
        };
        let name = w::paint_left(
            ui,
            tx,
            name_mid,
            w::galley(ui, name_job(&row.name, row.color, 23.0, name_w.max(40.0))),
        );
        if let Some((text, _)) = badge {
            w::chip_at(
                ui,
                pos2(name.right() + 10.0, name_mid - 11.0),
                text,
                ACCENT_INK,
                10.5,
            );
        }
        if !row.tagline.is_empty() {
            let tagline = w::text_job(
                &row.tagline,
                FontId::new(15.0, FontFamily::Proportional),
                MUTED,
                text_w,
                1,
            );
            w::paint_left(ui, tx, icon.top() + 43.0, w::galley(ui, tagline));
        }

        // Status, description and date.
        let mut y = icon.bottom() + 20.0;
        if let Some((text, color)) = row.chip() {
            let chip = w::chip_at(ui, pos2(x0 + PAD, y), text, color, 11.5);
            if let Some(error) = &row.error {
                ui.interact(chip, id.with("error"), Sense::hover())
                    .on_hover_text(error);
            }
            y = chip.bottom() + 12.0;
        }
        if !row.description.is_empty() {
            let job = w::text_job(
                &row.description,
                FontId::new(15.0, FontFamily::Proportional),
                BODY,
                x1 - x0 - 2.0 * PAD,
                2,
            );
            let g = w::galley(ui, job);
            let h = g.size().y;
            painter.galley(pos2(x0 + PAD, y), g, BODY);
            y += h + 10.0;
        }
        if let Some(date) = &row.updated {
            let job = LayoutJob::simple_singleline(
                format!("Last updated: {date}"),
                FontId::new(14.0, FontFamily::Proportional),
                DIM,
            );
            painter.galley(pos2(x0 + PAD, y), w::galley(ui, job), DIM);
        }

        let actions = Rect::from_min_max(pos2(x0 + PAD, y1 - PAD - 36.0), pos2(x1 - PAD, y1 - PAD));
        self.actions(ui, actions, row, id, acts);
    }

    /// A card's bottom row: Open / Update / Install, pin and the "…" menu, or the progress.
    fn actions(&self, ui: &mut Ui, rect: Rect, row: &Row, id: egui::Id, acts: &mut Vec<Act>) {
        if let Some((label, fraction)) = &row.job {
            let cancel = Rect::from_min_max(pos2(rect.right() - 92.0, rect.top()), rect.max);
            let text = w::paint_left(
                ui,
                rect.left(),
                rect.center().y,
                w::galley(ui, w::hud_job(&[(label, ACCENT_INK)], 12.0, false)),
            );
            let track = Rect::from_min_max(
                pos2(text.right() + 12.0, rect.center().y - 1.0),
                pos2(cancel.left() - 12.0, rect.center().y + 1.0),
            );
            progress_bar(ui, track, *fraction);
            if w::button_at(ui, id.with("cancel"), cancel, "Cancel", Kind::Outline, true).clicked()
            {
                acts.push(Act::Cancel(row.id.clone()));
            }
            return;
        }
        let more = Rect::from_min_max(pos2(rect.right() - 44.0, rect.top()), rect.max);
        let pin = Rect::from_min_max(
            pos2(more.left() - 44.0, rect.top()),
            pos2(more.left() - 8.0, rect.bottom()),
        );
        let main = Rect::from_min_max(rect.min, pos2(pin.left() - 8.0, rect.bottom()));
        match &row.installed {
            Some(current) if row.update() => {
                let half = ((main.width() - 8.0) / 2.0).floor();
                let open = Rect::from_min_size(main.min, vec2(half, 36.0));
                let update = Rect::from_min_max(pos2(open.right() + 8.0, main.top()), main.max);
                if w::button_at(
                    ui,
                    id.with("open"),
                    open,
                    &format!("Open {current}"),
                    Kind::Outline,
                    true,
                )
                .clicked()
                {
                    acts.push(Act::Open(row.id.clone()));
                }
                if w::button_at(ui, id.with("update"), update, "Update", Kind::Solid, true)
                    .clicked()
                {
                    acts.push(Act::Install(row.id.clone()));
                }
            }
            Some(_) => {
                if w::button_at(ui, id.with("open"), main, "Open", Kind::Outline, true).clicked() {
                    acts.push(Act::Open(row.id.clone()));
                }
            }
            None => {
                if w::button_at(
                    ui,
                    id.with("install"),
                    main,
                    "Install",
                    Kind::Solid,
                    row.installable(),
                )
                .clicked()
                {
                    acts.push(Act::Install(row.id.clone()));
                }
            }
        }
        let pin_label = if row.pinned {
            format!("Unpin {}", row.name)
        } else {
            format!("Pin {}", row.name)
        };
        if w::icon_button_at(
            ui,
            id.with("pin"),
            pin,
            Icon::Pin(row.pinned),
            &pin_label,
            false,
            true,
        )
        .clicked()
        {
            acts.push(Act::Pin(row.id.clone()));
        }
        let more_resp = w::button_at(ui, id.with("more"), more, "…", Kind::Outline, true);
        more_menu(&more_resp, row, acts);
    }

    fn list(&self, ui: &mut Ui, rows: &[Row], acts: &mut Vec<Act>) {
        let width = (ui.available_width() - 1.0).floor();
        for (i, row) in rows.iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(width + 1.0, ROW_H), Sense::hover());
            let rect = Rect::from_min_size(rect.min.round(), vec2(width, ROW_H));
            let painter = ui.painter().clone();
            let (x0, x1, y0, y1) = (rect.left(), rect.right(), rect.top(), rect.bottom());
            painter.rect_filled(rect, CornerRadius::ZERO, SURFACE);
            w::hline(&painter, x0, x1 + 1.0, y0, LINE);
            w::vline(&painter, x0, y0, y1, LINE);
            w::vline(&painter, x1, y0, y1, LINE);
            if i == rows.len() - 1 {
                w::hline(&painter, x0, x1 + 1.0, y1, LINE);
            }
            let id = egui::Id::unique(("row", &row.id));
            let mid = rect.center().y;
            let icon = Rect::from_min_size(pos2(x0 + 16.0, mid - 18.0), vec2(36.0, 36.0));
            painter.rect_filled(icon, CornerRadius::same(8), row.color);
            let letter = w::galley(
                ui,
                LayoutJob::simple_singleline(
                    row.letter(),
                    FontId::new(17.0, wide_heavy()),
                    ON_WHITE,
                ),
            );
            painter.galley(
                (icon.center() - letter.size() / 2.0).round(),
                letter,
                ON_WHITE,
            );

            let more = Rect::from_min_max(
                pos2(x1 - 16.0 - 40.0, mid - 16.0),
                pos2(x1 - 16.0, mid + 16.0),
            );
            let main = Rect::from_min_max(
                pos2(more.left() - 8.0 - 130.0, mid - 16.0),
                pos2(more.left() - 8.0, mid + 16.0),
            );
            let wide_row = width >= 760.0;
            let version_x = x0 + (width * 0.46).round();
            let chip_x = x0 + (width * 0.62).round();
            let text_right = if wide_row {
                version_x - 16.0
            } else {
                main.left() - 16.0
            };
            let tx = icon.right() + 14.0;
            let name_mid = if row.tagline.is_empty() {
                mid
            } else {
                mid - 9.0
            };
            w::paint_left(
                ui,
                tx,
                name_mid,
                w::galley(
                    ui,
                    name_job(&row.name, row.color, 17.0, (text_right - tx).max(40.0)),
                ),
            );
            if !row.tagline.is_empty() {
                let job = w::text_job(
                    &row.tagline,
                    FontId::new(14.0, FontFamily::Proportional),
                    MUTED,
                    (text_right - tx).max(40.0),
                    1,
                );
                w::paint_left(ui, tx, mid + 11.0, w::galley(ui, job));
            }
            if wide_row {
                let (grey, coloured) = row.strip();
                w::paint_left(
                    ui,
                    version_x,
                    mid,
                    w::galley(
                        ui,
                        w::hud_job(&[(&grey, MUTED), (&coloured, row.color)], 12.0, false),
                    ),
                );
                if let Some((text, color)) = row.chip() {
                    w::chip_at(ui, pos2(chip_x, mid - 12.0), text, color, 11.0);
                }
            }
            if let Some((label, _)) = &row.job {
                if w::button_at(ui, id.with("cancel"), main, label, Kind::Outline, true)
                    .on_hover_text("Cancel")
                    .clicked()
                {
                    acts.push(Act::Cancel(row.id.clone()));
                }
            } else {
                let (label, kind, act, enabled) = match &row.installed {
                    Some(_) if row.update() => {
                        ("Update", Kind::Solid, Act::Install(row.id.clone()), true)
                    }
                    Some(_) => ("Open", Kind::Outline, Act::Open(row.id.clone()), true),
                    None => (
                        "Install",
                        Kind::Solid,
                        Act::Install(row.id.clone()),
                        row.installable(),
                    ),
                };
                if w::button_at(ui, id.with("main"), main, label, kind, enabled).clicked() {
                    acts.push(act);
                }
            }
            let more_resp = w::button_at(ui, id.with("more"), more, "…", Kind::Outline, true);
            more_menu(&more_resp, row, acts);
        }
    }

    fn footer(&self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let text = if self.pending_checks > 0 {
            "Checking for updates…".to_string()
        } else {
            match self.checked_at {
                Some(t) => format!("Checked {} · using GitHub releases", ago(t)),
                None => "Not checked yet".to_string(),
            }
        };
        w::paint_left(
            ui,
            rect.left() + 20.0,
            rect.center().y,
            w::galley(ui, w::hud_job(&[(&text, MUTED)], 11.5, false)),
        );
        let version = w::galley(
            ui,
            w::hud_job(
                &[(&format!("v{}", self.config.version), MUTED)],
                11.5,
                false,
            ),
        );
        w::paint_left(
            ui,
            rect.right() - 20.0 - version.size().x,
            rect.center().y,
            version,
        );
    }

    fn overlays(&mut self, ctx: &egui::Context, acts: &mut Vec<Act>) {
        let modal_frame = egui::Frame::new()
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER_POPOVER))
            .inner_margin(Margin::same(24));
        let backdrop = Color32::from_black_alpha(150);

        if let Some(id) = self.notes_for.clone() {
            let manifest = self.latest.get(&id).and_then(|r| r.as_ref().ok());
            let title = format!(
                "{} {}",
                self.name_of(&id),
                manifest.map(|m| m.version.to_string()).unwrap_or_default()
            );
            let notes = manifest
                .map(|m| m.notes.trim().to_string())
                .filter(|n| !n.is_empty());
            let mut close = false;
            let modal = egui::Modal::new(egui::Id::unique("notes"))
                .frame(modal_frame)
                .backdrop_color(backdrop)
                .show(ctx, |ui| {
                    ui.set_width(520.0);
                    w::hud(ui, "Release notes", 11.0, MUTED);
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(title)
                            .font(FontId::new(22.0, wide()))
                            .color(INK),
                    );
                    ui.add_space(14.0);
                    egui::ScrollArea::vertical()
                        .max_height(360.0)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(notes.as_deref().unwrap_or(
                                    "No release notes were published for this version.",
                                ))
                                .size(15.0)
                                .color(BODY),
                            );
                        });
                    ui.add_space(20.0);
                    close = w::button(ui, "Close", Kind::Outline, 120.0, 36.0).clicked();
                });
            if close || modal.should_close() {
                self.notes_for = None;
            }
        }

        if let Some(id) = self.confirm_uninstall.clone() {
            let name = self.name_of(&id);
            let (mut close, mut confirm) = (false, false);
            let modal = egui::Modal::new(egui::Id::unique("uninstall")).frame(modal_frame).backdrop_color(backdrop).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new(format!("Uninstall {name}?")).font(FontId::new(22.0, wide())).color(INK));
                ui.add_space(8.0);
                ui.label(RichText::new("Its files are removed from this computer. You can install it again at any time.").size(15.0).color(MUTED));
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    close = w::button(ui, "Cancel", Kind::Outline, 120.0, 36.0).clicked();
                    confirm = w::button(ui, "Uninstall", Kind::Solid, 120.0, 36.0).clicked();
                });
            });
            if confirm {
                acts.push(Act::Uninstall(id));
            }
            if confirm || close || modal.should_close() {
                self.confirm_uninstall = None;
            }
        }

        if self.settings_open {
            let mut settings = self.state.settings.clone();
            let mut close = false;
            let folder = self.config.updater.store.root().display().to_string();
            let version = self.config.version.to_string();
            let modal = egui::Modal::new(egui::Id::unique("settings"))
                .frame(modal_frame)
                .backdrop_color(backdrop)
                .show(ctx, |ui| {
                    ui.set_width(460.0);
                    ui.spacing_mut().item_spacing.y = 10.0;
                    ui.label(
                        RichText::new("Settings")
                            .font(FontId::new(22.0, wide()))
                            .color(INK),
                    );
                    ui.add_space(6.0);
                    setting_box(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("Install updates automatically")
                                        .font(FontId::new(15.0, semibold()))
                                        .color(INK),
                                );
                                ui.label(
                                    RichText::new("Updates install as soon as they're found.")
                                        .color(MUTED),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    w::toggle(
                                        ui,
                                        &mut settings.auto_update,
                                        "Install updates automatically",
                                    );
                                },
                            );
                        });
                    });
                    setting_box(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Check for updates")
                                    .font(FontId::new(15.0, semibold()))
                                    .color(INK),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let choices = [
                                        (15, "Every 15 minutes"),
                                        (60, "Every hour"),
                                        (360, "Every 6 hours"),
                                        (0, "Only when I ask"),
                                    ];
                                    let current = choices
                                        .iter()
                                        .find(|(m, _)| *m == settings.check_every_minutes)
                                        .map_or("Every hour", |(_, l)| *l);
                                    egui::ComboBox::from_id_salt("check-every")
                                        .selected_text(current)
                                        .width(170.0)
                                        .show_ui(ui, |ui| {
                                            for (minutes, label) in choices {
                                                ui.selectable_value(
                                                    &mut settings.check_every_minutes,
                                                    minutes,
                                                    label,
                                                );
                                            }
                                        });
                                },
                            );
                        });
                    });
                    setting_box(ui, |ui| {
                        ui.label(
                            RichText::new("Apps are kept in")
                                .font(FontId::new(15.0, semibold()))
                                .color(INK),
                        );
                        ui.add(
                            egui::Label::new(RichText::new(folder).color(MUTED)).selectable(true),
                        );
                    });
                    ui.add_space(4.0);
                    w::hud(ui, &format!("{PRODUCT_NAME} {version}"), 11.0, MUTED);
                    ui.add_space(10.0);
                    close = w::button(ui, "Done", Kind::Outline, 120.0, 36.0).clicked();
                });
            if settings.auto_update != self.state.settings.auto_update
                || settings.check_every_minutes != self.state.settings.check_every_minutes
            {
                self.save_settings(settings);
            }
            if close || modal.should_close() {
                self.settings_open = false;
            }
        }

        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if !self.toasts.is_empty() {
            let mut dismiss = None;
            egui::Area::new(egui::Id::unique("toasts"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-20.0, -52.0))
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for (i, toast) in self.toasts.iter().enumerate() {
                        let frame = egui::Frame::new()
                            .fill(CONTROL)
                            .stroke(Stroke::new(
                                1.0,
                                if toast.error { BAD } else { LINE_STRONG },
                            ))
                            .inner_margin(Margin::symmetric(16, 12));
                        let resp =
                            frame
                                .show(ui, |ui| {
                                    ui.set_max_width(380.0);
                                    ui.label(
                                        RichText::new(&toast.text)
                                            .size(14.0)
                                            .color(if toast.error { BAD } else { INK }),
                                    );
                                })
                                .response
                                .interact(Sense::click())
                                .on_hover_text("Click to dismiss");
                        if resp.clicked() {
                            dismiss = Some(i);
                        }
                    }
                });
            if let Some(i) = dismiss {
                self.toasts.remove(i);
            }
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let _ = acts;
    }
}

/// The "…" menu of a card or row.
fn more_menu(button: &egui::Response, row: &Row, acts: &mut Vec<Act>) {
    egui::Popup::menu(button)
        .align(egui::RectAlign::TOP_END)
        .gap(4.0)
        .width(220.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if row.latest.is_some()
                && w::button(ui, "Release notes", Kind::Menu, 212.0, 34.0).clicked()
            {
                acts.push(Act::Notes(row.id.clone()));
            }
            if let Some(url) = &row.releases_url
                && w::button(ui, "Open on GitHub", Kind::Menu, 212.0, 34.0).clicked()
            {
                acts.push(Act::Url(url.clone()));
            }
            if let (Some(previous), Some(_)) = (&row.previous, &row.installed)
                && w::button(
                    ui,
                    &format!("Go back to {previous}"),
                    Kind::Menu,
                    212.0,
                    34.0,
                )
                .clicked()
            {
                acts.push(Act::Rollback(row.id.clone()));
            }
            if row.installed.is_some()
                && w::button(ui, "Uninstall", Kind::MenuDanger, 212.0, 34.0).clicked()
            {
                acts.push(Act::AskUninstall(row.id.clone()));
            }
        });
}

/// A hairline box round one setting.
fn setting_box(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .stroke(Stroke::new(1.0, LINE))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// A 2-point bar; without a fraction a segment slides along it.
fn progress_bar(ui: &Ui, track: Rect, fraction: Option<f32>) {
    let painter = ui.painter();
    painter.rect_filled(track, CornerRadius::ZERO, LINE);
    let fill = match fraction {
        Some(f) => Rect::from_min_max(
            track.min,
            pos2(
                track.left() + track.width() * f.clamp(0.0, 1.0),
                track.bottom(),
            ),
        ),
        None => {
            ui.ctx().request_repaint();
            let t = (ui.input(|i| i.time) * 0.8).fract() as f32;
            let left = track.left() + (track.width() * 1.3 * t - track.width() * 0.3);
            Rect::from_min_max(
                pos2(left.max(track.left()), track.top()),
                pos2(
                    (left + track.width() * 0.3).min(track.right()),
                    track.bottom(),
                ),
            )
        }
    };
    painter.rect_filled(fill, CornerRadius::ZERO, ACCENT_INK);
}

/// An app name in the wide face, its last word in the app's colour, cut to one line.
fn name_job(name: &str, color: Color32, size: f32, max_width: f32) -> LayoutJob {
    let font = FontId::new(size, wide());
    let mut job = LayoutJob::default();
    match name.rsplit_once(' ') {
        Some((first, last)) => {
            job.append(first, 0.0, TextFormat::simple(font.clone(), INK));
            job.append(&format!(" {last}"), 0.0, TextFormat::simple(font, color));
        }
        None => job.append(name, 0.0, TextFormat::simple(font, INK)),
    }
    job.wrap = TextWrapping {
        max_width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    job
}

/// `https://github.com/o/r/releases` from `https://github.com/o/r/releases/latest/download/latest.json`.
fn releases_page(manifest_url: &str) -> Option<String> {
    manifest_url
        .find("/releases/")
        .map(|i| format!("{}/releases", &manifest_url[..i]))
}

/// `(year, month, day)` from the start of an RFC 3339 date.
fn date_parts(text: &str) -> Option<(u32, usize, u32)> {
    let year = text.get(0..4)?.parse().ok()?;
    let month: usize = text.get(5..7)?.parse().ok()?;
    let day = text.get(8..10)?.parse().ok()?;
    (1..=12).contains(&month).then_some((year, month, day))
}

fn ago(t: Instant) -> String {
    match t.elapsed().as_secs() {
        0..60 => "just now".into(),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

fn progress_sender<'a>(
    tx: &'a Sender<Event>,
    ctx: &'a egui::Context,
    id: &'a str,
) -> impl FnMut(Phase) + 'a {
    let mut last = Instant::now() - Duration::from_secs(1);
    move |phase| {
        // Downloads report thousands of times; the window needs a few updates a second.
        if matches!(phase, Phase::Downloading { done, total } if done != total)
            && last.elapsed() < Duration::from_millis(100)
        {
            return;
        }
        last = Instant::now();
        let _ = tx.send(Event::Progress {
            id: id.to_string(),
            phase,
        });
        ctx.request_repaint();
    }
}

impl eframe::App for LauncherApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.rx.try_recv() {
            self.handle(ctx, event);
        }
        let every = self.state.settings.check_every_minutes;
        let due = match self.last_check {
            None => true,
            Some(t) => every > 0 && t.elapsed() >= Duration::from_secs(every * 60),
        };
        if due && self.pending_checks == 0 {
            self.check_all(ctx);
        }
        // An app may have asked the launcher (another process) to update it meanwhile.
        if self.last_reload.elapsed() >= Duration::from_secs(3) && self.jobs.is_empty() {
            self.last_reload = Instant::now();
            self.state = self.config.updater.store.load();
        }
        ctx.request_repaint_after(Duration::from_secs(3));
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let mut acts = Vec::new();
        egui::Panel::top("header")
            .exact_size(48.0)
            .frame(egui::Frame::new().fill(TOP_BAR))
            .show(ui, |ui| self.header(ui, &mut acts));
        egui::Panel::bottom("footer")
            .exact_size(36.0)
            .frame(egui::Frame::new().fill(TOP_BAR))
            .show(ui, |ui| self.footer(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(Margin {
                                left: 20,
                                right: 20,
                                top: 0,
                                bottom: 28,
                            })
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                self.toolbar(ui, &mut acts);
                                self.content(ui, &mut acts);
                            });
                    });
            });
        self.overlays(ui.ctx(), &mut acts);
        self.apply(ui.ctx(), acts);
    }
}

/// Shown instead of the launcher when its configuration is missing or broken.
struct ErrorApp(String);

impl eframe::App for ErrorApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(40)))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("{PRODUCT_NAME} isn't set up yet"))
                        .font(FontId::new(24.0, wide()))
                        .color(INK),
                );
                ui.add_space(12.0);
                ui.label(RichText::new(&self.0).size(15.0).color(BODY));
            });
    }
}
