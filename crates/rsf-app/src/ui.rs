//! The dashboard tab: what's tracking, what VRChat gets, and which
//! trackers to listen for. RSOverlay's design (see `theme`).

use crate::engine::Status;
use crate::settings::Settings;
use crate::theme::*;
use egui::{Color32, RichText};
use rsf_core::bridge::Source;
use rsf_core::tracking::{shape, Eye};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Status,
    Sources,
}

impl Tab {
    const ALL: [Tab; 2] = [Tab::Status, Tab::Sources];
    pub fn label(self) -> &'static str {
        match self {
            Tab::Status => "Status",
            Tab::Sources => "Sources",
        }
    }
    fn icon(self) -> egui::ImageSource<'static> {
        match self {
            Tab::Status => icons::STATUS,
            Tab::Sources => icons::SOURCES,
        }
    }
}

#[derive(Default)]
pub struct Page {
    pub tab: Tab,
}

pub struct View<'a> {
    pub status: &'a Status,
    pub version: &'a str,
}

impl Page {
    pub fn on(tab: Tab) -> Page {
        Page { tab }
    }

    /// Draw; returns true when the settings changed (the bridge restarts
    /// with them).
    pub fn show(&mut self, ctx: &egui::Context, s: &mut Settings, v: &View) -> bool {
        let before = s.clone();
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
                    ui.label(RichText::new(v.version).color(FG_FAINT).size(SIZE_CAPTION));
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
            .show(ctx, |ui| self.nav_rail(ui));
        egui::TopBottomPanel::top("header")
            .frame(root.inner_margin(egui::Margin {
                left: 20.0,
                right: 20.0,
                top: 14.0,
                bottom: 4.0,
            }))
            .show_separator_line(false)
            .show(ctx, |ui| header(ui, v.status));
        egui::CentralPanel::default()
            .frame(root.inner_margin(egui::Margin {
                left: 20.0,
                right: 20.0,
                top: 4.0,
                bottom: 12.0,
            }))
            .show(ctx, |ui| {
                ui.set_clip_rect(ui.max_rect());
                egui::ScrollArea::vertical()
                    .id_source(("page", self.tab.label()))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        page_title(ui, self.tab.label());
                        match self.tab {
                            Tab::Status => status_page(ui, v.status),
                            Tab::Sources => sources_page(ui, s, v.status),
                        }
                    });
            });
        *s != before
    }

    fn nav_rail(&mut self, ui: &mut egui::Ui) {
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

/// Header: is face tracking reaching VRChat right now?
fn header(ui: &mut egui::Ui, st: &Status) {
    let (dot, text) = summary(st);
    ui.horizontal(|ui| {
        ui.set_height(36.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, dot);
        ui.label(
            RichText::new(text)
                .font(medium(SIZE_BODY + 1.0))
                .color(FG_PRIMARY),
        );
    });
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
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 150.0), egui::Sense::hover());
            let live = st.source.is_some();
            let t = &st.tracking;
            let w = rect.width() / 2.0;
            // Mirror view: your right eye on the left, like a mirror.
            draw_eye(ui.painter(), egui::Rect::from_min_size(rect.min, egui::vec2(w, rect.height())), &t.right, t.shapes[shape::EYE_WIDE_RIGHT], live);
            draw_eye(ui.painter(), egui::Rect::from_min_size(rect.min + egui::vec2(w, 0.0), egui::vec2(w, rect.height())), &t.left, t.shapes[shape::EYE_WIDE_LEFT], live);
            let pupils = if t.left.pupil_mm > 0.0 { format!("pupils {:.1} / {:.1} mm", t.right.pupil_mm, t.left.pupil_mm) } else { "no pupil data".into() };
            note(ui, &format!("Open {:.0} % / {:.0} % · {pupils}", t.right.openness * 100.0, t.left.openness * 100.0));
        });
        card(&mut c[1], icons::HEADSET, "Tracker", |ui| {
            match st.source {
                Some(s) => {
                    ui.label(RichText::new(s.label()).font(medium(SIZE_BODY + 2.0)).color(ACCENT));
                    if let (Source::Frame, Some(name)) = (s, &st.frame) {
                        note(ui, &format!("Linked to {name}"));
                    }
                }
                None => {
                    ui.label(body_muted("No eye data yet"));
                    note(ui, "Start Babble (Steam Frame) or the Bigscreen eye-tracking app with its VRCFaceTracking output on.");
                }
            }
            for p in &st.problems {
                ui.horizontal(|ui| {
                    ui.add(icon(icons::ALERT, 16.0, DANGER));
                    ui.label(RichText::new(p).size(SIZE_BODY).color(DANGER));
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

fn sources_page(ui: &mut egui::Ui, s: &mut Settings, st: &Status) {
    let live = |src: Source| st.source == Some(src);
    ui.columns(2, |c| {
        card(&mut c[0], icons::FRAME, "Steam Frame", |ui| {
            let r = ui.checkbox(&mut s.sources.frame, "Babble eye tracking (Babble Frame Runtime)");
            track(ui, "Frame", r);
            note(ui, "Babble's default VRCFaceTracking output connects here by itself. Quit VRCFaceTracking first: both can't listen at once.");
            if live(Source::Frame) {
                ui.label(RichText::new("Connected").color(ACCENT));
            }
        });
        card(&mut c[0], icons::WIFI, "Babble OSC", |ui| {
            let r = ui.checkbox(&mut s.sources.babble_osc, "Listen for Babble OSC");
            track(ui, "Babble OSC", r);
            ui.horizontal(|ui| {
                ui.label(body_muted("Port"));
                ui.add(egui::DragValue::new(&mut s.sources.babble_port).clamp_range(1024..=65535));
            });
            note(ui, "Desktop Baballonia, or the Frame's \"Babble OSC\" output.");
        });
        card(&mut c[1], icons::EYE, "Smoothing", |ui| {
            ui.horizontal(|ui| {
                for l in rsf_core::smooth::Smoothing::ALL {
                    ui.selectable_value(&mut s.smoothing, l, l.label());
                }
            });
            note(ui, "Calms the tracker's jitter so your eyes rest like real ones; quick glances still land fast. Natural suits most people.");
        });
        card(&mut c[1], icons::HEADSET, "Bigscreen Beyond 2e", |ui| {
            let r = ui.checkbox(&mut s.sources.beyond, "Beyond eye tracking");
            track(ui, "Beyond", r);
            note(ui, "In the Bigscreen Beyond eye-tracking app, turn on the VRCFT output and turn off VRChat OSC.");
            if live(Source::Beyond) {
                ui.label(RichText::new("Connected").color(ACCENT));
            }
        });
    });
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

    mod laser {
        use super::*;

        fn frame(
            ctx: &egui::Context,
            page: &mut Page,
            s: &mut Settings,
            st: &Status,
            events: Vec<egui::Event>,
            t: f64,
        ) -> bool {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1067.0, 600.0),
                )),
                time: Some(t),
                events,
                ..Default::default()
            };
            let mut changed = false;
            let _ = ctx.run(raw, |c| {
                changed = page.show(
                    c,
                    s,
                    &View {
                        status: st,
                        version: "0.1.0",
                    },
                )
            });
            changed
        }

        #[test]
        fn tabs_and_source_toggles_work_by_laser() {
            let ctx = egui::Context::default();
            install_style(&ctx);
            let (mut page, mut s, st) = (Page::default(), Settings::default(), Status::default());
            let mut t = 0.0;
            let mut click = |page: &mut Page, s: &mut Settings, name: &str| -> bool {
                frame(&ctx, page, s, &st, vec![], t);
                let pos = hit_rect(&ctx, name)
                    .unwrap_or_else(|| panic!("{name}"))
                    .center();
                let mut changed = false;
                for (ev, dt) in [
                    (egui::Event::PointerMoved(pos), 0.02),
                    (
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: Default::default(),
                        },
                        0.02,
                    ),
                    (
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: Default::default(),
                        },
                        0.02,
                    ),
                ] {
                    t += dt;
                    changed |= frame(&ctx, page, s, &st, vec![ev], t);
                }
                changed
            };
            click(&mut page, &mut s, "Sources");
            assert_eq!(page.tab, Tab::Sources);
            assert!(
                click(&mut page, &mut s, "Beyond"),
                "a settings change is reported"
            );
            assert!(!s.sources.beyond);
        }
    }
}
