//! Launcher application state and UI.

use crate::theme;
use crate::widgets;
use cabin_dsp::{CabinSettings, Preset};
use cabin_i18n::{s, t, K, Lang, S};
use cabin_inject::{
    find_player_path, find_running_pid, find_steam_exe, inject_dll, install_plugin,
    kill_player, launch_with_injection, launch_via_steam, locate_game_exe, plugin_installed,
    remove_plugin, InjectError,
};
use cabin_shared::{BusWriter, CabinConfig};
use eframe::egui;
use egui::{Color32, ScrollArea, Vec2};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const DLL_NAME: &str = "cabin_hook_game.dll";
const PLAYER_DLL_NAME: &str = "CabinRadioDSP.dll";
const ATTACH_TIMEOUT: Duration = Duration::from_secs(60);

pub struct Launcher {
    lang: Lang,
    preset: Preset,
    intensity: f32,
    rear: f32,
    position: f32,
    game_ets2: bool,

    game_exe: Option<PathBuf>,
    dll_path: Option<PathBuf>,
    player_dll_path: Option<PathBuf>,
    bus: Option<BusWriter>,
    status: Option<S>,
    status_detail: Option<String>,

    launching: bool,
    launch_started: Option<Instant>,
    generation: u32,

    // Fixed 3 toggles: [foobar2000, Spotify, Yandex Music]
    player_states: [bool; 3],
    player_status: [String; 3],
    player_busy: [bool; 3],
}

fn exe_name(ets2: bool) -> &'static str {
    if ets2 { "eurotrucks2.exe" } else { "amtrucks.exe" }
}

impl Launcher {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let game_exe = locate_game_exe("eurotrucks2.exe");
        let dll_path = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join(DLL_NAME)))
            .filter(|p| p.exists());
        let player_dll_path = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join(PLAYER_DLL_NAME)))
            .filter(|p| p.exists());

        let bus = BusWriter::create();
        let mut l = Launcher {
            lang: detect_lang(),
            preset: Preset::Premium,
            intensity: 0.72,
            rear: 0.75,
            position: 0.12,
            game_ets2: true,
            game_exe,
            dll_path,
            player_dll_path,
            bus,
            status: None,
            status_detail: None,
            launching: false,
            launch_started: None,
            generation: 1,
            player_states: [false; 3],
            player_status: Default::default(),
            player_busy: [false; 3],
        };
        l.publish();
        l
    }

    fn settings(&self) -> CabinSettings {
        CabinSettings::from_preset(self.preset, self.intensity, self.rear, self.position)
    }

    fn publish(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        let cfg = CabinConfig {
            magic: cabin_shared::BUS_MAGIC,
            version: cabin_shared::BUS_VERSION,
            generation: self.generation,
            _pad: 0,
            settings: self.settings(),
            duck: 0.0,
            enabled: 1,
        };
        if let Some(bus) = self.bus.as_mut() {
            bus.write(&cfg);
        }
    }

    fn set_status(&mut self, s: S, detail: Option<String>) {
        self.status = Some(s);
        self.status_detail = detail;
    }

    fn attach_running(&mut self) {
        let Some(dll) = self.dll_path.clone() else {
            self.set_status(S::DllMissing, None);
            return;
        };
        let name = exe_name(self.game_ets2);
        match find_running_pid(name) {
            Some(pid) => match inject_dll(pid, dll.to_string_lossy().as_ref()) {
                Ok(()) => self.set_status(S::Attached, Some(format!("pid {pid}"))),
                Err(e) => self.set_status(S::InjectFailed, Some(e.to_string())),
            },
            None => self.set_status(S::NotRunning, None),
        }
    }

    fn launch_and_attach(&mut self) {
        if self.dll_path.is_none() {
            self.set_status(S::DllMissing, None);
            return;
        }
        if find_steam_exe().is_none() {
            self.set_status(S::SteamNotFound, None);
            return;
        }
        let name = exe_name(self.game_ets2);
        if find_running_pid(name).is_some() {
            self.attach_running();
            return;
        }
        match launch_via_steam(name) {
            Ok(()) => {
                self.launching = true;
                self.launch_started = Some(Instant::now());
                self.set_status(S::WaitingGame, None);
            }
            Err(e) => self.set_status(S::InjectFailed, Some(e.to_string())),
        }
    }

    fn poll_launch(&mut self) {
        if !self.launching { return; }
        let name = exe_name(self.game_ets2);
        if let Some(pid) = find_running_pid(name) {
            self.launching = false;
            let Some(dll) = self.dll_path.clone() else { return; };
            std::thread::sleep(Duration::from_millis(1500));
            match inject_dll(pid, dll.to_string_lossy().as_ref()) {
                Ok(()) => self.set_status(S::Attached, Some(format!("pid {pid}"))),
                Err(e) => self.set_status(S::InjectFailed, Some(e.to_string())),
            }
            return;
        }
        if let Some(t0) = self.launch_started {
            if t0.elapsed() > ATTACH_TIMEOUT {
                self.launching = false;
                self.set_status(S::Timeout, None);
            }
        }
    }

    fn toggle_plugin(&mut self) {
        let Some(game) = self.game_exe.clone() else {
            self.set_status(S::GameNotFound, None);
            return;
        };
        let Some(dll) = self.dll_path.clone() else {
            self.set_status(S::DllMissing, None);
            return;
        };
        if plugin_installed(&game) {
            match remove_plugin(&game) {
                Ok(_) => self.set_status(S::PluginRemoved, None),
                Err(e) => self.set_status(S::PluginFailed, Some(e.to_string())),
            }
        } else {
            match install_plugin(&game, &dll) {
                Ok(p) => self.set_status(S::PluginInstalled, Some(p.to_string_lossy().to_string())),
                Err(e) => self.set_status(S::PluginFailed, Some(e.to_string())),
            }
        }
    }


    /// Toggle player i: ON = close running instance, launch suspended, inject,
    /// resume. OFF = kill the player.
    fn toggle_player(&mut self, i: usize) {
        let def = cabin_inject::players::def_by_index(i);
        let exe = def.exe_names[0];
        let label = def.label;
        self.player_busy[i] = true;
        let Some(dll) = self.player_dll_path.clone() else {
            self.player_status[i] = "DSP DLL missing (CabinRadioDSP.dll)".into();
            self.player_busy[i] = false;
            return;
        };
        if self.player_states[i] {
            // OFF: kill player.
            let killed = kill_player(exe);
            self.player_states[i] = false;
            self.player_status[i] = if killed > 0 {
                format!("{label}: stopped")
            } else {
                format!("{label}: not running")
            };
            self.player_busy[i] = false;
            return;
        }
        // ON: find exe, kill old instances, launch suspended + inject.
        let Some(path) = find_player_path(exe) else {
            self.player_status[i] = format!("{label}: not installed");
            self.player_busy[i] = false;
            return;
        };
        kill_player(exe);
        std::thread::sleep(Duration::from_millis(700));
        match launch_with_injection(&path, &dll) {
            Ok(pid) => {
                self.player_states[i] = true;
                self.player_status[i] = format!("{label}: DSP attached (pid {pid})");
            }
            Err(InjectError::Win32(_, 5)) => {
                self.player_status[i] = format!("{label}: admin required");
            }
            Err(e) => {
                self.player_status[i] = format!("{label}: {}", e);
            }
        }
        self.player_busy[i] = false;
    }
}

fn detect_lang() -> Lang {
    if let Some(l) = std::env::var_os("LANG").and_then(|v| v.into_string().ok()) {
        if l.to_ascii_lowercase().starts_with("ru") {
            return Lang::Ru;
        }
    }
    Lang::En
}

impl eframe::App for Launcher {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_launch();

        egui::CentralPanel::default()
            .frame(egui::Frame::none().inner_margin(egui::Margin::same(18.0)))
            .show(ctx, |ui| {
                ui.set_min_width(ui.available_width());

                // ── Header ──
                ui.horizontal(|ui| {
                    // Logo square
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(36.0, 36.0), egui::Sense::hover());
                    let c = rect.center();
                    ui.painter().rect_filled(rect, egui::Rounding::same(10.0), theme::ACCENT);
                    ui.painter().text(
                        c,
                        egui::Align2::CENTER_CENTER,
                        "♪",
                        egui::FontId::proportional(19.0),
                        Color32::WHITE,
                    );
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            theme::heading(ui, "Cabin Radio");
                        });
                        theme::caption(ui, "4.1 spatial audio · ETS2 / ATS · players");
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(t(self.lang, K::LangSwitch)).clicked() {
                            self.lang = self.lang.toggle();
                        }
                    });
                });
                ui.add_space(4.0);

                ScrollArea::vertical().show(ui, |ui| {
                    // ── Game ──
                    widgets::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            theme::section(ui, t(self.lang, K::SectionLaunch));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.selectable_label(self.game_ets2, "ETS2").clicked() && !self.game_ets2 {
                                    self.game_ets2 = true;
                                    self.game_exe = locate_game_exe(exe_name(true));
                                }
                                if ui.selectable_label(!self.game_ets2, "ATS").clicked() && self.game_ets2 {
                                    self.game_ets2 = false;
                                    self.game_exe = locate_game_exe(exe_name(false));
                                }
                            });
                        });
                        ui.add_space(2.0);
                        if let Some(g) = &self.game_exe {
                            theme::caption(ui, &g.display().to_string());
                        } else {
                            theme::caption(ui, if self.lang == Lang::Ru { "игра не найдена" } else { "game not found" });
                        }
                        ui.add_space(8.0);
                        if widgets::primary_button(ui, t(self.lang, K::BtnSteam), !self.launching) {
                            self.launch_and_attach();
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui.button(t(self.lang, K::BtnAttach)).clicked() {
                                self.attach_running();
                            }
                            let installed = self.game_exe.as_ref().map(|g| plugin_installed(g)).unwrap_or(false);
                            let label = if installed { t(self.lang, K::BtnPluginRemove) } else { t(self.lang, K::BtnPluginInstall) };
                            if ui.button(label).clicked() {
                                self.toggle_plugin();
                            }
                        });
                    });

                    ui.add_space(6.0);

                    // ── Sound ──
                    widgets::card(ui, |ui| {
                        theme::section(ui, t(self.lang, K::SectionSound));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for p in Preset::all() {
                                let label = match p {
                                    Preset::Premium => t(self.lang, K::PresetPremium),
                                    Preset::Warm => t(self.lang, K::PresetWarm),
                                    Preset::Stock => t(self.lang, K::PresetStock),
                                    Preset::Spatial => t(self.lang, K::PresetSpatial),
                                };
                                if widgets::chip(ui, label, self.preset == p) {
                                    self.preset = p;
                                    self.publish();
                                }
                            }
                        });
                        let summary = match self.preset {
                            Preset::Premium => t(self.lang, K::SumPremium),
                            Preset::Warm => t(self.lang, K::SumWarm),
                            Preset::Stock => t(self.lang, K::SumStock),
                            Preset::Spatial => t(self.lang, K::SumSpatial),
                        };
                        theme::caption(ui, summary);
                        ui.add_space(8.0);

                        let si = ui.add(egui::Slider::new(&mut self.intensity, 0.0..=1.0).text(t(self.lang, K::LabelIntensity)));
                        let sr = ui.add(egui::Slider::new(&mut self.rear, 0.0..=1.0).text(t(self.lang, K::LabelRear)));
                        let pos_label = if self.position < -0.15 {
                            t(self.lang, K::PosLeft)
                        } else if self.position > 0.15 {
                            t(self.lang, K::PosRight)
                        } else {
                            t(self.lang, K::PosCenter)
                        };
                        let sp = ui.add(
                            egui::Slider::new(&mut self.position, -1.0..=1.0)
                                .text(format!("{} — {}", t(self.lang, K::LabelPosition), pos_label)),
                        );
                        if si.changed() || sr.changed() || sp.changed() {
                            self.publish();
                        }
                    });

                    ui.add_space(6.0);

                    // ── Music players ──
                    widgets::card(ui, |ui| {
                        theme::section(ui, if self.lang == Lang::Ru { "музыкальные плееры" } else { "music players" });
                        ui.add_space(6.0);
                        let labels: [String; 3] = [
                            "foobar2000".into(),
                            "Spotify".into(),
                            if self.lang == Lang::Ru { "Яндекс Музыка".into() } else { "Yandex Music".into() },
                        ];
                        for i in 0..3 {
                            if i > 0 {
                                widgets::divider(ui);
                            }
                            ui.horizontal(|ui| {
                                let mut on = self.player_states[i];
                                let resp = widgets::toggle(ui, &mut on);
                                if resp.changed() {
                                    self.toggle_player(i);
                                }
                                let enabled = !self.player_busy[i];
                                let txt = egui::RichText::new(&labels[i])
                                    .size(13.5)
                                    .color(if enabled { theme::TEXT } else { theme::TEXT_DIM });
                                ui.label(txt);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let st = &self.player_status[i];
                                    if st.contains("attached") {
                                        widgets::badge(ui, st, theme::GREEN);
                                    } else if st.contains("admin") || st.contains("failed") {
                                        widgets::badge(ui, st, theme::RED);
                                    } else if st.is_empty() {
                                        widgets::badge(
                                            ui,
                                            if self.lang == Lang::Ru { "выкл" } else { "off" },
                                            theme::TEXT_DIM,
                                        );
                                    } else {
                                        widgets::badge(ui, st, theme::TEXT_DIM);
                                    }
                                });
                            });
                        }
                        ui.add_space(2.0);
                        theme::caption(
                            ui,
                            if self.lang == Lang::Ru {
                                "Включение: плеер перезапускается с встроенным DSP."
                            } else {
                                "Turning on restarts the player with the DSP injected."
                            },
                        );
                    });

                    // ── Status ──
                    if let Some(st) = self.status {
                        ui.add_space(8.0);
                        let color = match st {
                            S::Attached | S::PluginInstalled => theme::GREEN,
                            S::InjectFailed | S::PluginFailed | S::Timeout | S::SteamNotFound | S::DllMissing => theme::RED,
                            S::WaitingGame => theme::ACCENT,
                            _ => theme::TEXT_DIM,
                        };
                        ui.label(egui::RichText::new(s(self.lang, st)).size(13.0).color(color));
                        if let Some(d) = &self.status_detail {
                            ui.label(egui::RichText::new(d).size(11.5).color(theme::TEXT_DIM));
                        }
                    }
                });
            });
    }
}
