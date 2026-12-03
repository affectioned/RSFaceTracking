//! The dashboard tab: what's tracking, what VRChat gets, which trackers
//! to listen for, and About (version, updates, help). RSOverlay's design
//! (see `theme`).

use crate::engine::Status;
use crate::settings::Settings;
use crate::steamvr_icons::Device;
use crate::theme::*;
use crate::update::{self, Install, Mode, Release};
use egui::{Color32, RichText};
use rsf_core::bridge::Source;
use rsf_core::tracking::{shape, Eye};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Status,
    Sources,
    Settings,
    About,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Status, Tab::Sources, Tab::Settings, Tab::About];
    pub fn label(self) -> &'static str {
        match self {
            Tab::Status => "Status",
            Tab::Sources => "Sources",
            Tab::Settings => "Settings",
            Tab::About => "About",
        }
    }
    fn icon(self) -> egui::ImageSource<'static> {
        match self {
            Tab::Status => icons::STATUS,
            Tab::Sources => icons::SOURCES,
            Tab::Settings => icons::SETTINGS,
            Tab::About => icons::ABOUT,
        }
    }
}

/// Something the page asks the app to do (settings changes aren't
/// actions: the app sees them by comparing).
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Ask GitHub for a newer version now.
    CheckUpdates,
    /// Download, verify and swap in the offered version.
    InstallUpdate,
    /// Start the installed version and quit this one ("Restart now").
    RestartForUpdate,
    /// A release page (or the list of them) in the browser.
    OpenReleasePage(String),
    /// A new GitHub issue with the version filled in.
    ReportProblem,
    /// The folder with rsfacetracking.log.
    OpenLogs,
}

#[derive(Default)]
pub struct Page {
    pub tab: Tab,
    /// Screenshots only: start the page scrolled down this far (points).
    pub scroll: Option<f32>,
    /// The header's "Updated to" note was followed to About (it's said
    /// there from then on).
    updated_seen: bool,
}

pub struct View<'a> {
    pub status: &'a Status,
    /// Updates: this build's kind, what the last check found, the install.
    pub update: &'a update::State,
    /// The first start of a new version: its version, said once (the
    /// next start doesn't).
    pub updated: Option<&'a str>,
}

impl Page {
    pub fn on(tab: Tab) -> Page {
        Page {
            tab,
            ..Default::default()
        }
    }

    /// Draw; returns what the user asked for. Settings are edited in
    /// place (the app compares them to see what changed).
    pub fn show(&mut self, ctx: &egui::Context, s: &mut Settings, v: &View) -> Vec<Action> {
        let mut out = Vec::new();
        let root = egui::Frame::none().fill(BG_ROOT);
        egui::TopBottomPanel::bottom("panel-bar")
            .frame(root.inner_margin(egui::Margin {
                left: 20.0,
                right: 20.0,
                top: 6.0,
                bottom: 12.0,
            }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                let top = ui.max_rect().top() - 4.0;
                ui.painter().line_segment(
                    [
                        egui::pos2(ui.max_rect().left(), top),
                        egui::pos2(ui.max_rect().right(), top),
                    ],
                    egui::Stroke::new(1.0_f32, STROKE_CARD),
                );
                ui.horizontal(|ui| {
                    ui.set_height(32.0);
                    ui.label(
                        RichText::new(format!("RSFaceTracking · {}", self.tab.label()))
                            .color(FG_MUTED)
                            .size(SIZE_BODY),
                    );
                    // Version in view, so screenshots in bug reports carry it.
                    ui.label(
                        RichText::new(update::CURRENT)
                            .color(FG_FAINT)
                            .size(SIZE_CAPTION),
                    );
                    // A newer version: say so on every tab; a click goes to About.
                    if let Some(text) = update_notice(v.update, &s.updates) {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if matches!(v.update.install, Install::Ready(_)) {
                                let r = ui.button("Restart now").on_hover_text(RESTART_HINT);
                                if track(ui, "Footer restart now", r).clicked() {
                                    out.push(Action::RestartForUpdate);
                                }
                            }
                            let b = egui::Button::new(
                                RichText::new(text).color(ACCENT).size(SIZE_BODY),
                            )
                            .frame(false);
                            let r = ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if track(ui, "Update notice", r).clicked() {
                                self.tab = Tab::About;
                            }
                        });
                    }
                });
            });
        egui::SidePanel::left("nav")
            .exact_width(RAIL_WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(root.inner_margin(egui::Margin {
                left: 14.0,
                right: 0.0,
                top: 14.0,
                bottom: 16.0,
            }))
            .show(ctx, |ui| {
                let dot = v.update.offered(&s.updates).is_some();
                self.nav_rail(ui, dot)
            });
        egui::TopBottomPanel::top("header")
            .frame(root.inner_margin(egui::Margin {
                left: 20.0,
                right: 20.0,
                top: 14.0,
                bottom: 4.0,
            }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                let updated = v.updated.filter(|_| !self.updated_seen);
                if header(ui, v.status, updated) {
                    self.tab = Tab::About;
                }
            });
        if self.tab == Tab::About {
            self.updated_seen = true;
        }
        egui::CentralPanel::default()
            .frame(root.inner_margin(egui::Margin {
                left: 20.0,
                right: 20.0,
                top: 4.0,
                bottom: 12.0,
            }))
            .show(ctx, |ui| {
                ui.set_clip_rect(ui.max_rect());
                let mut area = egui::ScrollArea::vertical()
                    .id_source(("page", self.tab.label()))
                    .auto_shrink([false, false]);
                if let Some(y) = self.scroll {
                    area = area.vertical_scroll_offset(y);
                }
                area.show(ui, |ui| {
                    page_title(ui, self.tab.label());
                    match self.tab {
                        Tab::Status => status_page(ui, v.status),
                        Tab::Sources => sources_page(ui, s, v.status),
                        Tab::Settings => settings_page(ui, s),
                        Tab::About => about_page(ui, s, v, &mut out),
                    }
                });
            });
        out
    }

    /// Wordmark, then the labelled destinations with a rose-tinted
    /// highlight under the current one. `update_dot`: a dot on About.
    fn nav_rail(&mut self, ui: &mut egui::Ui, update_dot: bool) {
        let edge = ui.max_rect().right() + 6.0;
        ui.painter().line_segment(
            [
                egui::pos2(edge, ui.max_rect().top() - 4.0),
                egui::pos2(edge, ui.max_rect().bottom()),
            ],
            egui::Stroke::new(1.0_f32, STROKE_CARD),
        );
        ui.horizontal(|ui| {
            ui.set_height(36.0);
            ui.add_space(8.0);
            ui.add(icon(icons::BRAND, 28.0, ACCENT));
            ui.add_space(2.0);
            ui.label(
                RichText::new("RSFaceTracking")
                    .font(medium(17.0))
                    .color(FG_PRIMARY),
            );
        });
        ui.add_space(6.0);
        for t in Tab::ALL {
            let sel = self.tab == t;
            let (rect, resp) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), NAV_ITEM_H),
                egui::Sense::click(),
            );
            if sel {
                ui.painter()
                    .rect_filled(rect, RADIUS_CONTROL, ACCENT.gamma_multiply(0.14));
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, RADIUS_CONTROL, BG_CARD);
            }
            let tint = if sel || resp.hovered() {
                FG_PRIMARY
            } else {
                FG_MUTED
            };
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 22.0, rect.center().y),
                egui::vec2(18.0, 18.0),
            );
            icon(t.icon(), 18.0, if sel { ACCENT } else { tint }).paint_at(ui, icon_rect);
            let font = if sel {
                medium(SIZE_BODY)
            } else {
                egui::FontId::proportional(SIZE_BODY)
            };
            ui.painter().text(
                egui::pos2(rect.left() + 42.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                t.label(),
                font,
                tint,
            );
            if t == Tab::About && update_dot {
                let at = egui::pos2(rect.right() - 18.0, rect.center().y);
                ui.painter().circle_filled(at, 4.0, ACCENT);
            }
            if track(
                ui,
                t.label(),
                resp.on_hover_cursor(egui::CursorIcon::PointingHand),
            )
            .clicked()
            {
                self.tab = t;
            }
        }
    }
}

/// Header: is face tracking reaching VRChat right now? On a new
/// version's first start, also "Updated to ..." on the right. True when
/// that note was clicked (it leads to About).
fn header(ui: &mut egui::Ui, st: &Status, updated: Option<&str>) -> bool {
    let (dot, text) = summary(st);
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.set_height(36.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, dot);
        ui.label(
            RichText::new(text)
                .font(medium(SIZE_BODY + 1.0))
                .color(FG_PRIMARY),
        );
        if let Some(v) = updated {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let b = egui::Button::new(
                    RichText::new(format!("Updated to {} · what's new", tagged(v)))
                        .color(ACCENT)
                        .size(SIZE_BODY),
                )
                .frame(false);
                let r = ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand);
                clicked = track(ui, "Updated note", r).clicked();
            });
        }
    });
    clicked
}

pub fn summary(st: &Status) -> (Color32, String) {
    if !st.problems.is_empty() {
        return (DANGER, st.problems[0].clone());
    }
    match (st.source, &st.avatar) {
        (Some(src), Some(a)) if st.afk => (FG_MUTED, format!("{} · {a} · AFK", src.label())),
        (Some(src), Some(a)) => (ACCENT, format!("{} → {a}", src.label())),
        (Some(src), None) => (FG_MUTED, format!("{}: waiting for VRChat", src.label())),
        (None, _) => (FG_MUTED, "Waiting for eye tracking".to_string()),
    }
}

fn status_page(ui: &mut egui::Ui, st: &Status) {
    ui.columns(2, |c| {
        card(&mut c[0], icons::EYE, "Your eyes", |ui| {
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), 104.0),
                egui::Sense::hover(),
            );
            let live = st.source.is_some();
            let t = &st.tracking;
            let w = rect.width() / 2.0;
            // Mirror view: your right eye on the left, like a mirror.
            draw_eye(
                ui.painter(),
                egui::Rect::from_min_size(rect.min, egui::vec2(w, rect.height())),
                &t.right,
                t.shapes[shape::EYE_WIDE_RIGHT],
                live,
            );
            draw_eye(
                ui.painter(),
                egui::Rect::from_min_size(
                    rect.min + egui::vec2(w, 0.0),
                    egui::vec2(w, rect.height()),
                ),
                &t.left,
                t.shapes[shape::EYE_WIDE_LEFT],
                live,
            );
            let pupils = if t.left.pupil_mm > 0.0 {
                format!("pupils {:.1} / {:.1} mm", t.right.pupil_mm, t.left.pupil_mm)
            } else {
                "no pupil data".into()
            };
            note(
                ui,
                &format!(
                    "Open {:.0} % / {:.0} % · {pupils}",
                    t.right.openness * 100.0,
                    t.left.openness * 100.0
                ),
            );
        });
        card(&mut c[1], icons::FACE, "Your face", |ui| {
            let t = &st.tracking;
            let live = st.source.is_some() && crate::face::has_face(t);
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(150.0, 172.0), egui::Sense::hover());
                crate::face::draw(ui.painter(), rect, t, live);
                ui.vertical(|ui| {
                    let top = crate::face::top_shapes(t, 4);
                    if top.is_empty() {
                        ui.label(body_muted(if st.source.is_some() {
                            "No face data: this tracker sends eyes only"
                        } else {
                            "No face data yet"
                        }));
                    }
                    for (name, v) in top {
                        ui.label(
                            RichText::new(crate::face::pretty(name))
                                .size(SIZE_CAPTION)
                                .color(FG_MUTED),
                        );
                        let (r, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width().min(260.0), 8.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(r, 4.0, STROKE_CARD);
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(r.min, egui::vec2(r.width() * v, r.height())),
                            4.0,
                            ACCENT,
                        );
                    }
                });
            });
        });
    });
    // Second row: where the data comes from and where it goes.
    ui.columns(2, |c| {
        card(&mut c[0], icons::HEADSET, "Tracker", |ui| {
            match st.source {
                Some(s) => {
                    ui.label(RichText::new(s.label()).font(medium(SIZE_BODY + 2.0)).color(ACCENT));
                    if let (Source::Frame, Some(name)) = (s, &st.frame) {
                        note(ui, &format!("Linked to {name}"));
                    }
                }
                None => {
                    ui.label(body_muted("No tracking data yet"));
                    note(ui, "Start Babble (Steam Frame) or the Bigscreen eye-tracking app with its VRCFaceTracking output on.");
                }
            }
            // Wrapped: a long one ran into the VRChat card next to it.
            for p in &st.problems {
                ui.horizontal_top(|ui| {
                    ui.add(icon(icons::ALERT, 16.0, DANGER));
                    ui.add(egui::Label::new(RichText::new(p).size(SIZE_BODY).color(DANGER)).wrap(true));
                });
            }
        });
        card(&mut c[1], icons::AVATAR, "VRChat", |ui| match &st.avatar {
            Some(a) => {
                ui.label(RichText::new(a).font(medium(SIZE_BODY + 2.0)).color(FG_PRIMARY));
                let mode = st.mode.unwrap_or("");
                if st.driven > 0 {
                    note(ui, &format!("{mode}: {} parameters", st.driven));
                } else {
                    note(ui, mode);
                }
                if st.afk {
                    note(ui, "AFK: eyes resting until you're back.");
                }
            }
            None => {
                ui.label(body_muted(if st.vrchat { "Reading your avatar…" } else { "VRChat isn't running" }));
                note(ui, "Turn on OSC in VRChat's Action Menu › Options › OSC.");
            }
        });
    });
}

/// An eye: almond outline that closes with the lid, the pupil following
/// the gaze, widen opening it past normal.
fn draw_eye(p: &egui::Painter, area: egui::Rect, e: &Eye, widen: f32, live: bool) {
    let c = area.center();
    let half_w = area.width().min(area.height() * 1.6) * 0.38;
    let open = (e.openness + widen * 0.3).clamp(0.0, 1.3);
    let half_h = half_w * 0.55 * open;
    let color = if live { ACCENT } else { FG_FAINT };
    let n = 24;
    // Nearly shut: draw a closed lid (a soft downward curve), not a
    // flat outline across the eye (tester: "a straight pink line").
    if open < 0.12 {
        let sag = half_w * 0.18;
        let lid: Vec<egui::Pos2> = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let x = -half_w * 0.85 + 1.7 * half_w * t;
                c + egui::vec2(x, (1.0 - (2.0 * t - 1.0).powi(2)) * sag)
            })
            .collect();
        p.add(egui::Shape::line(lid, egui::Stroke::new(3.0_f32, color)));
        return;
    }
    let mut pts = Vec::with_capacity(n * 2);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let x = -half_w + 2.0 * half_w * t;
        let y = (1.0 - (2.0 * t - 1.0).powi(2)) * half_h;
        pts.push(c + egui::vec2(x, -y));
    }
    for i in (0..=n).rev() {
        let t = i as f32 / n as f32;
        let x = -half_w + 2.0 * half_w * t;
        let y = (1.0 - (2.0 * t - 1.0).powi(2)) * half_h;
        pts.push(c + egui::vec2(x, y));
    }
    p.add(egui::Shape::closed_line(
        pts,
        egui::Stroke::new(3.0_f32, color),
    ));
    if open > 0.15 {
        // Gaze -1..1 maps to the eye's width; +y up is up on screen.
        let g = egui::vec2(e.gaze[0], -e.gaze[1]);
        let pupil = c + egui::vec2(
            g.x * half_w * 0.55,
            (g.y * half_h * 0.5).clamp(-half_h * 0.5, half_h * 0.5),
        );
        let r = (half_w * 0.18).min(half_h * 0.8);
        p.circle_filled(pupil, r, color);
    }
}

fn settings_page(ui: &mut egui::Ui, s: &mut Settings) {
    ui.columns(2, |c| {
        card(&mut c[0], icons::EYE, "Smoothing", |ui| {
            ui.label("Eyes");
            ui.horizontal(|ui| {
                for l in rsf_core::smooth::Smoothing::ALL {
                    ui.selectable_value(&mut s.smoothing, l, l.label());
                }
            });
            note(ui, "Calms the tracker's jitter so your eyes rest like real ones; quick glances still land fast. Natural suits most people.");
            ui.add_space(8.0);
            ui.label("Face");
            ui.horizontal(|ui| {
                for l in rsf_core::smooth::Smoothing::ALL {
                    ui.selectable_value(&mut s.face_smoothing, l, l.label());
                }
            });
            note(ui, "Steadies held expressions (smiles, brows, cheeks); the mouth stays quick so it keeps up with your voice. Light suits most people; more helps with a phone or webcam.");
        });
        card(&mut c[1], icons::EYE, "Eye movement", |ui| {
            ui.horizontal(|ui| {
                for p in [75, 100, 125, 150, 200] {
                    let r = ui.selectable_value(&mut s.eye_movement, p, format!("{p}%"));
                    track(ui, format!("Eye movement {p}"), r);
                }
            });
            note(ui, "How far your avatar's eyes turn. Raise it if they barely move, lower it if they go too far.");
        });
    });
}

/// Which source drives the eyes (or the face): Automatic, or one only.
fn source_picker(
    ui: &mut egui::Ui,
    ic: egui::ImageSource<'static>,
    title: &str,
    pick: &mut Option<Source>,
    now: Option<Source>,
) {
    card(ui, ic, title, |ui| {
        let text = match (*pick, now) {
            (Some(p), _) => p.label().to_string(),
            (None, Some(n)) => format!("Automatic: {}", n.label()),
            (None, None) => "Automatic".to_string(),
        };
        let r = egui::ComboBox::from_id_source(title)
            .selected_text(text)
            .width(280.0)
            .height(320.0)
            .show_ui(ui, |ui| {
                let r = ui.selectable_value(pick, None, "Automatic");
                track(ui, format!("{title}: Automatic"), r);
                for s in Source::ALL {
                    let r = ui.selectable_value(pick, Some(s), s.label());
                    track(ui, format!("{title}: {}", s.label()), r);
                }
            });
        track(ui, title, r.response);
        note(
            ui,
            match (*pick, now) {
                (Some(_), None) => {
                    "Nothing from this source yet. Pick Automatic to use whatever is sending."
                }
                _ => "Only matters when several sources send at once.",
            },
        );
    });
}

fn sources_page(ui: &mut egui::Ui, s: &mut Settings, st: &Status) {
    let used = |src: Source| st.eye_source == Some(src) || st.face_source == Some(src);
    // What a source's card says about it; false when it isn't sending.
    let sending = |ui: &mut egui::Ui, src: Source| {
        if used(src) {
            ui.label(RichText::new("Connected").color(ACCENT));
        } else if st.sending.contains(&src) {
            ui.label(body_muted("Sending, but another source is in use"));
        }
        used(src) || st.sending.contains(&src)
    };
    ui.columns(2, |c| {
        source_picker(
            &mut c[0],
            icons::EYE,
            "Eyes from",
            &mut s.eye_source,
            st.eye_source,
        );
        source_picker(
            &mut c[1],
            icons::STATUS,
            "Face from",
            &mut s.face_source,
            st.face_source,
        );
    });
    ui.columns(2, |c| {
        device_card(&mut c[0], Device::SteamFrame, icons::FRAME, "Steam Frame", |ui| {
            let r = ui.checkbox(&mut s.sources.frame, "Babble eye tracking (Babble Frame Runtime)");
            track(ui, "Frame", r);
            note(ui, "Babble's default VRCFaceTracking output connects here by itself. Quit VRCFaceTracking first: both can't listen at once.");
            sending(ui, Source::Frame);
        });
        card(&mut c[0], icons::WIFI, "Babble OSC", |ui| {
            let r = ui.checkbox(&mut s.sources.babble_osc, "Listen for Babble OSC");
            track(ui, "Babble OSC", r);
            ui.horizontal(|ui| {
                ui.label(body_muted("Port"));
                ui.add(egui::DragValue::new(&mut s.sources.babble_port).clamp_range(1024..=65535));
            });
            note(ui, "Desktop Baballonia, or the Frame's \"Babble OSC\" output.");
            sending(ui, Source::BabbleOsc);
        });
        device_card(&mut c[1], Device::Beyond, icons::HEADSET, "Bigscreen Beyond 2e", |ui| {
            if !cfg!(windows) {
                return windows_only(ui, "Bigscreen's eye-tracking app is Windows software and hands its data over through Windows shared memory.");
            }
            let r = ui.checkbox(&mut s.sources.beyond, "Beyond eye tracking");
            track(ui, "Beyond", r);
            note(ui, "In the Bigscreen Beyond eye-tracking app, turn on the VRCFT output and turn off VRChat OSC.");
            sending(ui, Source::Beyond);
        });
    });
    // More headsets: one card per family.
    // Shown right under the source's own checkbox, so it doesn't repeat
    // the source's name (tester: the card read as duplicated).
    let state = |ui: &mut egui::Ui, src: Source| {
        if sending(ui, src) {
        } else if let Some((_, n)) = st.notes.iter().find(|(s, _)| *s == src) {
            ui.label(RichText::new(n).size(SIZE_CAPTION).color(FG_MUTED));
        }
    };
    let path_row = |ui: &mut egui::Ui, label: &str, v: &mut String| {
        ui.horizontal(|ui| {
            ui.label(body_muted(label));
            ui.add(
                egui::TextEdit::singleline(v)
                    .hint_text("found automatically")
                    .desired_width(260.0),
            );
        });
    };
    ui.columns(2, |c| {
        device_card(&mut c[0], Device::Quest, icons::HEADSET, "Meta Quest Pro", |ui| {
            if cfg!(windows) {
                let r = ui.checkbox(&mut s.sources.virtual_desktop, "Virtual Desktop");
                track(ui, "Virtual Desktop", r);
                state(ui, Source::VirtualDesktop);
            } else {
                ui.label(body_muted("Virtual Desktop: Windows only"));
            }
            let r = ui.checkbox(&mut s.sources.alvr, "ALVR");
            track(ui, "ALVR", r);
            state(ui, Source::Alvr);
            let r = ui.checkbox(&mut s.sources.steam_link, "Steam Link");
            track(ui, "Steam Link", r);
            state(ui, Source::SteamLink);
        });
        device_card(&mut c[0], Device::ViveFocus, icons::HEADSET, "HTC Vive", |ui| {
            if !cfg!(windows) {
                return windows_only(ui, "These use HTC's own Windows DLLs (SRanipal, Vive Streaming) from your SRanipal / VIVE Hub install.");
            }
            let r = ui.checkbox(&mut s.sources.sranipal, "Vive Pro Eye / Facial Tracker (SRanipal)");
            track(ui, "SRanipal", r);
            state(ui, Source::SRanipal);
            path_row(ui, "SRanipal.dll", &mut s.sources.sranipal_dll);
            let r = ui.checkbox(&mut s.sources.vive_streaming, "Focus 3 / XR Elite / Focus Vision (Vive Streaming)");
            track(ui, "Vive Streaming", r);
            state(ui, Source::ViveStreaming);
            path_row(ui, "VS_PC_SDK.dll", &mut s.sources.vive_streaming_dll);
            note(ui, "Uses HTC's own files from your SRanipal / VIVE Hub install (or VRCFaceTracking's HTC modules). Turn off VIVE's own \"send to VRChat\" so values don't arrive twice.");
        });
        card(&mut c[0], icons::HEADSET, "Pimax", |ui| {
            let r = ui.checkbox(&mut s.sources.brokeneye, "Crystal / Crystal Super (BrokenEye)");
            track(ui, "BrokenEye", r);
            state(ui, Source::BrokenEye);
            if cfg!(windows) {
                note(ui, "Calibrate eye tracking in Pimax Play, then run BrokenEye.");
            } else {
                note(ui, "BrokenEye is Windows software: this connects to its API on 127.0.0.1:5555, so it only finds it when something serves that here (for example BrokenEye under Wine / Proton).");
            }
        });
        device_card(&mut c[1], Device::Pico, icons::HEADSET, "PICO 4 Pro / Enterprise", |ui| {
            let r = ui.checkbox(&mut s.sources.pico, "PICO Connect / Streaming Assistant");
            track(ui, "PICO", r);
            state(ui, Source::Pico);
            if cfg!(windows) {
                note(ui, "Turn on eye and face tracking in the headset's LAB settings. PICO Connect: with it closed, set \"faceTrackingTransferProtocol\": 2 under \"lab\" in %APPDATA%\\PICO Connect\\settings.json, then start it again.");
            } else {
                note(ui, "PICO's own PC software is Windows only: this just listens on UDP 29765 / 29763 for what it would send. PICO through ALVR is the ALVR entry under Meta Quest Pro.");
            }
        });
        card(&mut c[1], icons::HEADSET, "PlayStation VR2", |ui| {
            if !cfg!(windows) {
                return windows_only(ui, "PSVR2 Toolkit is a Windows SteamVR driver and library.");
            }
            let r = ui.checkbox(&mut s.sources.psvr2, "PSVR2 Toolkit");
            track(ui, "PS VR2", r);
            state(ui, Source::Psvr2);
            note(ui, "Install PSVR2 Toolkit and turn on its eye tracking, then start SteamVR with the headset once.");
        });
        card(&mut c[1], icons::HEADSET, "Varjo", |ui| {
            if !cfg!(windows) {
                return windows_only(ui, "Varjo Base and its VarjoLib.dll are Windows only.");
            }
            let r = ui.checkbox(&mut s.sources.varjo, "Aero / XR-3 / XR-4");
            track(ui, "Varjo", r);
            state(ui, Source::Varjo);
            path_row(ui, "VarjoLib.dll", &mut s.sources.varjo_dll);
            note(ui, "Varjo Base › Allow eye tracking.");
        });
        card(&mut c[1], icons::WIFI, "EyeTrackVR", |ui| {
            let r = ui.checkbox(&mut s.sources.etvr, "EyeTrackVR OSC");
            track(ui, "EyeTrackVR", r);
            state(ui, Source::Etvr);
            note(ui, "Send its VRCFT v2 OSC output to port 8889 (not straight to VRChat).");
        });
    });
    // No headset needed: test an avatar's face in desktop VRChat.
    ui.columns(2, |c| {
        card(&mut c[0], icons::PHONE, "iPhone", |ui| {
            let r = ui.checkbox(&mut s.sources.ifacialmocap, "iFacialMocap");
            track(ui, "iFacialMocap", r);
            state(ui, Source::IFacialMocap);
            let r = ui.checkbox(&mut s.sources.live_link_face, "Live Link Face");
            track(ui, "Live Link Face", r);
            state(ui, Source::LiveLinkFace);
        });
        card(&mut c[1], icons::CAMERA, "Android and webcam", |ui| {
            let r = ui.checkbox(&mut s.sources.meowface, "MeowFace (Android)");
            track(ui, "MeowFace", r);
            state(ui, Source::MeowFace);
            let r = ui.checkbox(&mut s.sources.vmc, "Webcam: VSeeFace and other VMC apps");
            track(ui, "VMC", r);
            state(ui, Source::Vmc);
        });
    });
}

/// What a source that needs Windows software shows on Linux, in place of
/// its checkboxes (they'd do nothing).
fn windows_only(ui: &mut egui::Ui, why: &str) {
    ui.label(body_muted("Windows only"));
    note(ui, why);
}

// ── About: version, updates, release notes, help ──────────────────────

/// A version as its tag reads: "0.1.0-beta.3" → "v0.1.0-beta.3".
fn tagged(v: &str) -> String {
    if v.starts_with('v') {
        v.to_string()
    } else {
        format!("v{v}")
    }
}

/// "Restart now"'s hover text.
const RESTART_HINT: &str = "Closes RSFaceTracking and starts the new version. Your settings are kept; eye and face tracking pause for a moment.";

/// "vX is installed: ...": the footer and About once an update is in.
fn installed_line(tag: &str) -> String {
    format!("{tag} is installed: it starts next time SteamVR starts RSFaceTracking")
}

/// The footer's line when a newer version is waiting.
fn update_notice(u: &update::State, prefs: &crate::settings::UpdatesCfg) -> Option<String> {
    let r = u.offered(prefs)?;
    Some(match &u.install {
        Install::Ready(tag) => installed_line(tag),
        Install::Downloading { .. } | Install::Installing => format!("Installing {}…", r.tag),
        _ if r.prerelease => format!("Test build {} available", r.tag),
        _ => format!("RSFaceTracking {} available", r.tag),
    })
}

fn about_page(ui: &mut egui::Ui, s: &mut Settings, v: &View, out: &mut Vec<Action>) {
    ui.columns(2, |c| {
        card(&mut c[0], icons::UPDATE, "Updates", |ui| {
            // The version first: what a bug report needs.
            ui.horizontal(|ui| {
                ui.label(body_muted("Version"));
                ui.label(RichText::new(update::CURRENT).font(medium(SIZE_BODY)).color(FG_PRIMARY));
                if let Some(commit) = update::COMMIT {
                    ui.label(caption(&format!("commit {commit}")));
                }
            });
            if let Some(v) = v.updated {
                let r = ui.label(
                    RichText::new(format!("Updated to {}: see What's new", tagged(v)))
                        .size(SIZE_BODY)
                        .color(ACCENT),
                );
                track(ui, "Updated line", r);
            }
            updates_card(ui, s, v.update, out);
        });
        card(&mut c[1], icons::HELP, "Something wrong?", |ui| {
            ui.label(body_muted("Report it with your version and headset filled in, and attach rsfacetracking.log from the logs folder. It starts fresh each run, so grab it before restarting SteamVR."));
            ui.horizontal_wrapped(|ui| {
                let r = ui.button("Report a problem").on_hover_text("Opens a new GitHub issue in your browser");
                if track(ui, "Report a problem", r).clicked() {
                    out.push(Action::ReportProblem);
                }
                let r = ui.button("Open logs folder");
                if track(ui, "Open logs", r).clicked() {
                    out.push(Action::OpenLogs);
                }
            });
        });
        card(&mut c[1], icons::NOTES, "What's new", |ui| {
            match update::NOTES.filter(|n| !n.trim().is_empty()) {
                Some(notes) => notes_ui(ui, notes),
                None => {
                    ui.label(body_muted("Release builds show their release notes here."));
                    let r = ui.button("All releases");
                    if track(ui, "All releases", r).clicked() {
                        out.push(Action::OpenReleasePage(update::RELEASES_URL.into()));
                    }
                }
            }
        });
    });
}

fn updates_card(ui: &mut egui::Ui, s: &mut Settings, u: &update::State, out: &mut Vec<Action>) {
    match u.mode {
        Mode::Dev => {
            ui.label(body_muted(
                "Local build: no update checks. Release builds ask GitHub for new versions.",
            ));
            return;
        }
        Mode::Steam => {
            ui.label(body_muted("Steam keeps RSFaceTracking up to date."));
            return;
        }
        Mode::Github => {}
    }
    match (u.offered(&s.updates).cloned(), &u.status) {
        (Some(r), _) => available_ui(ui, s, u, &r, out),
        (None, update::Status::Checking) => {
            ui.label(body_muted("Checking…"));
        }
        (None, update::Status::Failed(_)) => {
            ui.label(body_muted(
                "Couldn't reach GitHub. RSFaceTracking tries again later.",
            ));
        }
        (None, update::Status::UpToDate | update::Status::Available(_)) => {
            ui.label(body_muted("You're up to date."));
        }
        (None, update::Status::Idle) => {
            ui.label(body_muted("Not checked yet."));
        }
    }
    ui.add_space(2.0);
    let checking = u.status == update::Status::Checking;
    let r = ui.add_enabled(!checking, egui::Button::new("Check now"));
    if track(ui, "Check now", r).clicked() {
        out.push(Action::CheckUpdates);
    }
    let r = ui.checkbox(&mut s.updates.check, "Check at start and every 6 hours");
    track(ui, "Check automatically", r);
    let r = ui
        .checkbox(&mut s.updates.auto_install, "Install updates automatically")
        .on_hover_text("Downloads a new version in the background, checks its SHA-256 and swaps it in. It starts the next time SteamVR starts RSFaceTracking; tracking is never interrupted.");
    track(ui, "Install automatically", r);
    let r = ui
        .checkbox(&mut s.updates.prereleases, "Include test builds")
        .on_hover_text(
            "Pre-release builds for testers. On by default when you're running a test build.",
        );
    track(ui, "Include test builds", r);
    note(
        ui,
        if s.updates.auto_install {
            "Asks GitHub which version is newest. A new one is downloaded from GitHub, its SHA-256 checked, and used from the next SteamVR start."
        } else {
            "Only asks GitHub which version is newest. Nothing installs until you press Install."
        },
    );
}

/// A newer version: its notes, then Install (with progress) or its page.
fn available_ui(
    ui: &mut egui::Ui,
    s: &mut Settings,
    u: &update::State,
    r: &Release,
    out: &mut Vec<Action>,
) {
    let kind = if r.prerelease {
        "Test build"
    } else {
        "Version"
    };
    // Once installed, the installed line below says it all.
    if !matches!(u.install, Install::Ready(_)) {
        ui.label(
            RichText::new(format!("{kind} {} is available", r.tag))
                .font(medium(SIZE_BODY + 1.0))
                .color(ACCENT),
        );
    }
    if !r.notes.trim().is_empty() {
        egui::CollapsingHeader::new(body_muted(&format!("What's new in {}", r.tag)))
            .id_source(("whats-new", r.tag.as_str()))
            .show(ui, |ui| notes_ui(ui, &r.notes));
    }
    let mb = |b: u64| b as f32 / (1024.0 * 1024.0);
    match &u.install {
        Install::Downloading { done, total } => {
            let (frac, text) = match total.filter(|t| *t > 0) {
                Some(t) => (
                    (*done as f32 / t as f32).clamp(0.0, 1.0),
                    format!("Downloading {:.1} / {:.1} MB", mb(*done), mb(t)),
                ),
                None => (0.0, format!("Downloading {:.1} MB", mb(*done))),
            };
            ui.add(
                egui::ProgressBar::new(frac)
                    .text(text)
                    .animate(total.is_none()),
            );
        }
        Install::Installing => {
            ui.add(egui::ProgressBar::new(1.0).text("Checking and installing…"));
        }
        Install::Ready(tag) => {
            let l = ui.label(
                RichText::new(installed_line(tag))
                    .font(medium(SIZE_BODY + 1.0))
                    .color(ACCENT),
            );
            track(ui, "Installed line", l);
            let r = ui.button("Restart now").on_hover_text(RESTART_HINT);
            if track(ui, "Restart now", r).clicked() {
                out.push(Action::RestartForUpdate);
            }
            note(
                ui,
                "Checked against its SHA-256. Tracking keeps running meanwhile.",
            );
        }
        Install::Failed(e) if s.updates.auto_install => {
            // Quietly: it tries again at the next check by itself.
            ui.label(body_muted(&format!(
                "Couldn't install it yet ({e}). Nothing was changed; RSFaceTracking tries again at the next check."
            )));
            update_buttons(ui, s, r, true, out);
        }
        Install::Failed(e) => {
            ui.label(
                RichText::new(format!("The update didn't finish: {e}"))
                    .size(SIZE_BODY)
                    .color(FG_PRIMARY),
            );
            note(ui, "Nothing was changed.");
            update_buttons(ui, s, r, true, out);
        }
        Install::Idle => update_buttons(ui, s, r, false, out),
    }
}

fn update_buttons(
    ui: &mut egui::Ui,
    s: &mut Settings,
    r: &Release,
    failed: bool,
    out: &mut Vec<Action>,
) {
    ui.horizontal_wrapped(|ui| {
        if r.exe_url.is_some() {
            let label = if failed { "Try again" } else { "Install update" };
            let b = ui.button(label).on_hover_text("Downloads the new version, checks its SHA-256 and swaps it in. You restart when it suits you.");
            if track(ui, "Install update", b).clicked() {
                out.push(Action::InstallUpdate);
            }
        }
        let b = ui.button("Release page");
        if track(ui, "Release page", b).clicked() {
            out.push(Action::OpenReleasePage(r.url.clone()));
        }
        let b = ui.button("Skip this version");
        if track(ui, "Skip this version", b).clicked() {
            s.updates.skipped = r.tag.clone();
        }
    });
    if r.exe_url.is_none() {
        note(ui, "This release can only be downloaded from its page.");
    }
}

/// Release notes (GitHub Markdown) as plain, readable text: headings
/// bold, bullets kept, emphasis markers dropped, links as their text.
/// Screenshot lines are for the release page and are skipped.
fn notes_ui(ui: &mut egui::Ui, md: &str) {
    for line in md.lines() {
        let t = line.trim_end();
        if t.trim_start().starts_with("![") {
            continue;
        }
        if t.is_empty() {
            ui.add_space(2.0);
            continue;
        }
        if let Some(h) = t.strip_prefix("## ").or_else(|| t.strip_prefix("### ")) {
            ui.add_space(4.0);
            ui.label(
                RichText::new(plain(h))
                    .font(medium(SIZE_BODY))
                    .color(FG_PRIMARY),
            );
        } else if let Some(b) = t
            .trim_start()
            .strip_prefix("- ")
            .or_else(|| t.trim_start().strip_prefix("* "))
        {
            ui.label(body_muted(&format!("•  {}", plain(b))));
        } else if t.starts_with("**") && t.ends_with("**") {
            ui.label(RichText::new(plain(t)).size(SIZE_BODY).color(FG_PRIMARY));
        } else {
            ui.label(body_muted(&plain(t)));
        }
    }
}

/// Markdown line → text: `**` and backticks dropped, `[text](url)` → text.
fn plain(md: &str) -> String {
    let mut out = String::new();
    let mut rest = md;
    while let Some(i) = rest.find('[') {
        let after = &rest[i + 1..];
        match after
            .find("](")
            .and_then(|j| after[j..].find(')').map(|k| (j, j + k)))
        {
            Some((j, end)) => {
                out.push_str(&rest[..i]);
                out.push_str(&after[..j]);
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[..=i]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_names_problems_first() {
        let mut st = Status::default();
        assert_eq!(summary(&st).1, "Waiting for eye tracking");
        st.source = Some(Source::Beyond);
        st.avatar = Some("Cat".into());
        assert_eq!(summary(&st).1, "Bigscreen Beyond 2e → Cat");
        st.problems.push("port 6767 is taken".into());
        assert_eq!(summary(&st).0, DANGER);
    }

    #[test]
    fn every_tab_renders() {
        let ctx = egui::Context::default();
        install_style(&ctx);
        let (mut page, mut s, st) = (Page::default(), Settings::default(), Status::default());
        let up = update::State::default();
        for t in Tab::ALL {
            page.tab = t;
            let _ = ctx.run(Default::default(), |c| {
                page.show(
                    c,
                    &mut s,
                    &View {
                        status: &st,
                        update: &up,
                        updated: Some("0.1.0-beta.3"),
                    },
                );
            });
        }
    }

    #[test]
    fn release_notes_read_as_text() {
        assert_eq!(
            plain("**Eyes** `x` [vrcft#12](https://github.com/x) ok"),
            "Eyes x vrcft#12 ok"
        );
        assert_eq!(plain("a [b c"), "a [b c");
        assert_eq!(plain("[a](b)[c](d)"), "ac");
    }

    /// The dashboard tab driven like SteamVR's laser mouse: real egui
    /// frames, pointer moves and clicks at the controls' drawn spots.
    mod laser {
        use super::*;

        struct Rig {
            ctx: egui::Context,
            page: Page,
            s: Settings,
            st: Status,
            update: update::State,
            updated: Option<String>,
            t: f64,
        }

        impl Rig {
            fn new() -> Rig {
                let ctx = egui::Context::default();
                install_style(&ctx);
                let mut r = Rig {
                    ctx,
                    page: Page::default(),
                    s: Settings::default(),
                    st: Status::default(),
                    update: update::State::default(),
                    updated: None,
                    t: 0.0,
                };
                r.frame(vec![]);
                r
            }

            fn frame(&mut self, events: Vec<egui::Event>) -> Vec<Action> {
                self.t += 0.02;
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1067.0, 600.0),
                    )),
                    time: Some(self.t),
                    events,
                    ..Default::default()
                };
                let v = View {
                    status: &self.st,
                    update: &self.update,
                    updated: self.updated.as_deref(),
                };
                let (page, s) = (&mut self.page, &mut self.s);
                let mut out = Vec::new();
                let _ = self.ctx.run(raw, |c| out = page.show(c, s, &v));
                out
            }

            /// Point at control `name` and pull the trigger (down, up).
            fn click(&mut self, name: &str) -> Vec<Action> {
                self.frame(vec![]);
                let pos = hit_rect(&self.ctx, name)
                    .unwrap_or_else(|| panic!("{name} isn't on screen"))
                    .center();
                let btn = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                };
                let mut out = self.frame(vec![egui::Event::PointerMoved(pos)]);
                out.extend(self.frame(vec![btn(true)]));
                out.extend(self.frame(vec![btn(false)]));
                out.extend(self.frame(vec![]));
                out
            }

            /// Whether control `name` is drawn now (its last spot dropped
            /// first, then two fresh frames).
            fn shown(&mut self, name: &str) -> bool {
                self.ctx
                    .data_mut(|d| d.remove::<egui::Rect>(egui::Id::new(("hit", name.to_string()))));
                self.frame(vec![]);
                self.frame(vec![]);
                hit_rect(&self.ctx, name).is_some()
            }
        }

        #[test]
        fn eye_source_and_movement_are_picked_by_laser() {
            let mut r = Rig::new();
            r.click("Sources");
            r.click("Eyes from");
            r.click("Eyes from: Babble OSC");
            assert_eq!(r.s.eye_source, Some(Source::BabbleOsc));
            assert_eq!(r.s.face_source, None);
            r.click("Settings");
            r.click("Eye movement 150");
            assert_eq!(r.s.eye_movement, 150);
            let text = toml::to_string_pretty(&r.s).unwrap();
            assert_eq!(toml::from_str::<Settings>(&text).unwrap(), r.s);
        }

        #[test]
        fn tabs_and_source_toggles_work_by_laser() {
            let mut r = Rig::new();
            r.click("Sources");
            assert_eq!(r.page.tab, Tab::Sources);
            let before = r.s.clone();
            r.click("Frame");
            assert!(!r.s.sources.frame);
            assert!(
                r.s.bridge_differs(&before),
                "a source change restarts the bridge"
            );
        }

        /// A GitHub build that found `v9.9.9` with an in-app download.
        fn found(r: &mut Rig) -> Release {
            let dl = "https://github.com/rsvr-apps/RSFaceTracking/releases/download/v9.9.9";
            let rel = Release {
                tag: "v9.9.9".into(),
                url: format!("{}/tag/v9.9.9", update::RELEASES_URL),
                prerelease: true,
                notes: "## New\n- a thing\n![shot](https://example/x.png)".into(),
                exe_url: Some(format!("{dl}/x.exe")),
                sha_url: Some(format!("{dl}/x.exe.sha256")),
            };
            r.update = update::State {
                mode: Mode::Github,
                status: update::Status::Available(rel.clone()),
                install: Install::Idle,
            };
            r.frame(vec![]);
            rel
        }

        #[test]
        fn about_tab_renders_and_its_buttons_ask_the_app() {
            let mut r = Rig::new();
            r.click("About");
            assert_eq!(r.page.tab, Tab::About);
            // Help works in every build.
            assert_eq!(r.click("Report a problem"), vec![Action::ReportProblem]);
            assert_eq!(r.click("Open logs"), vec![Action::OpenLogs]);
            if update::NOTES.is_none() {
                assert_eq!(
                    r.click("All releases"),
                    vec![Action::OpenReleasePage(update::RELEASES_URL.into())]
                );
            }
            // A local build has no update buttons.
            assert!(!r.shown("Check now"));

            let rel = found(&mut r);
            assert_eq!(r.click("Check now"), vec![Action::CheckUpdates]);
            assert_eq!(r.click("Install update"), vec![Action::InstallUpdate]);
            assert_eq!(
                r.click("Release page"),
                vec![Action::OpenReleasePage(rel.url.clone())]
            );
            assert_eq!(
                r.s.updates.prereleases,
                update::is_prerelease_build(),
                "test builds follow this build's channel"
            );
            let (pre, before) = (r.s.updates.prereleases, r.s.clone());
            r.click("Include test builds");
            assert_eq!(r.s.updates.prereleases, !pre);
            r.click("Check automatically");
            assert!(!r.s.updates.check);
            assert!(
                r.s.updates.auto_install,
                "automatic installs are on by default"
            );
            r.click("Install automatically");
            assert!(!r.s.updates.auto_install);
            assert!(
                !r.s.bridge_differs(&before),
                "update preferences leave the bridge alone"
            );
        }

        #[test]
        fn a_failed_check_says_so_quietly() {
            // A private repository answers anonymous requests with 404.
            let mut r = Rig::new();
            r.update.mode = Mode::Github;
            r.update.status = update::Status::Failed("api.github.com answered HTTP 404".into());
            r.click("About");
            assert!(r.shown("Check now"));
            assert!(!r.shown("Update notice"));
            assert!(!r.shown("Install update"));
        }

        #[test]
        fn install_progress_then_restart() {
            let mut r = Rig::new();
            r.click("About");
            found(&mut r);
            r.update.install = Install::Downloading {
                done: 3 << 20,
                total: Some(6 << 20),
            };
            assert!(
                !r.shown("Install update"),
                "no second install while downloading"
            );
            r.update.install = Install::Ready("v9.9.9".into());
            r.frame(vec![]);
            assert_eq!(r.click("Restart now"), vec![Action::RestartForUpdate]);
        }

        #[test]
        fn installed_by_itself_then_restart_now_or_next_time() {
            // Installed in the background: no Install button, the line
            // says when it starts, and Restart now is there (About and
            // the footer) but never pressed for you.
            let mut r = Rig::new();
            found(&mut r);
            r.update.install = Install::Ready("v9.9.9".into());
            assert!(r.frame(vec![]).is_empty(), "no restart by itself");
            assert!(r.shown("Update notice"), "the footer says it");
            assert!(r.shown("Footer restart now"));
            assert!(r.frame(vec![]).is_empty());
            r.click("About");
            assert!(r.shown("Installed line"));
            assert!(!r.shown("Install update"));
            assert_eq!(r.click("Restart now"), vec![Action::RestartForUpdate]);
            r.click("Status");
            assert_eq!(
                r.click("Footer restart now"),
                vec![Action::RestartForUpdate]
            );
            assert_eq!(
                update_notice(&r.update, &r.s.updates).as_deref(),
                Some("v9.9.9 is installed: it starts next time SteamVR starts RSFaceTracking")
            );
        }

        #[test]
        fn a_failed_background_install_is_shown_quietly_with_try_again() {
            let mut r = Rig::new();
            r.click("About");
            found(&mut r);
            r.update.install = Install::Failed("download is damaged (checksum mismatch)".into());
            assert!(!r.shown("Installed line"));
            assert!(!r.shown("Footer restart now"));
            assert_eq!(r.click("Install update"), vec![Action::InstallUpdate]);
        }

        #[test]
        fn updated_note_once_then_about() {
            let mut r = Rig::new();
            assert!(
                !r.shown("Updated note"),
                "only on a new version's first start"
            );
            r.updated = Some("0.1.0-beta.3".into());
            assert!(r.shown("Updated note"));
            r.click("Updated note");
            assert_eq!(r.page.tab, Tab::About);
            assert!(r.shown("Updated line"), "About says it");
            assert!(!r.shown("Updated note"), "the header doesn't any more");
            r.click("Status");
            assert!(!r.shown("Updated note"));
            // Visiting About counts too.
            let mut r = Rig::new();
            r.updated = Some("0.1.0-beta.3".into());
            r.click("About");
            r.click("Sources");
            assert!(!r.shown("Updated note"));
        }

        #[test]
        fn the_footer_says_an_update_is_waiting_and_skip_hides_it() {
            let mut r = Rig::new();
            assert!(!r.shown("Update notice"));
            found(&mut r);
            // From any tab, the notice leads to About.
            r.click("Sources");
            r.click("Update notice");
            assert_eq!(r.page.tab, Tab::About);
            assert!(r.click("Skip this version").is_empty());
            assert_eq!(r.s.updates.skipped, "v9.9.9");
            assert!(!r.shown("Update notice"));
            assert!(!r.shown("Install update"));
        }

        #[test]
        fn steam_builds_leave_updates_to_steam() {
            let mut r = Rig::new();
            r.update.mode = Mode::Steam;
            r.click("About");
            assert!(!r.shown("Check now"));
            assert!(r.shown("Report a problem"));
        }
    }
}
