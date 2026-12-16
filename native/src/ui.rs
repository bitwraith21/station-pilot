use crate::theme::{palette, Palette};
use crate::{audio, dock::Command, media, model::*, studio::*};
use chrono::Local;
use eframe::egui::{Frame, *};
use serde_json::json;
use std::{collections::HashSet, fs, thread, time::Duration};
fn btn(ui: &mut Ui, text: &str, color: Color32) -> bool {
    let colors = palette(ui.ctx());
    ui.add(Button::new(RichText::new(text).color(colors.on_accent).strong()).fill(color))
        .clicked()
}
fn card(colors: &Palette) -> Frame {
    Frame::new()
        .fill(colors.card)
        .inner_margin(10)
        .corner_radius(8)
        .stroke(Stroke::new(1.0_f32, colors.line))
}
fn muted(ui: &mut Ui, s: impl Into<String>) {
    let colors = palette(ui.ctx());
    ui.label(RichText::new(s).color(colors.muted).size(12.));
}
fn small(ui: &mut Ui, s: &str) -> bool {
    ui.add(Button::new(RichText::new(s).size(12.)).min_size(vec2(25., 24.)))
        .clicked()
}
fn slider(ui: &mut Ui, val: &mut f32, lo: f32, hi: f32, step: f32, suffix: &str) {
    let r = ui.add(
        Slider::new(val, lo..=hi)
            .step_by(step as f64)
            .suffix(suffix),
    );
    if r.hovered() {
        let dy = ui.input(|i| i.raw_scroll_delta.y);
        if dy != 0. {
            *val = ((*val + step * dy.signum()) / step).round() * step;
            *val = val.clamp(lo, hi);
            ui.ctx().input_mut(|i| i.smooth_scroll_delta.y = 0.);
        }
    }
}
fn line(ui: &mut Ui, text: &str, color: Color32, size: f32) -> Response {
    ui.add(Label::new(RichText::new(text).size(size).color(color)).truncate())
        .on_hover_text(text)
}
fn support(ui: &mut Ui) {
    let colors = palette(ui.ctx());
    if btn(ui, "Support me on Ko-fi", colors.blue) {
        let _ = webbrowser::open("https://ko-fi.com/bitwraith21");
    }
}
impl Studio {
    fn header(&mut self, ui: &mut Ui) {
        let colors = palette(ui.ctx());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(33., 33.), Sense::hover());
            let p = ui.painter();
            p.rect_filled(r, 8., colors.green);
            for (i, h) in [7., 17., 11., 6.].iter().enumerate() {
                let c = r.center() + vec2((i as f32 - 1.5) * 5., 0.);
                p.line_segment(
                    [c - vec2(0., h * 0.5), c + vec2(0., h * 0.5)],
                    Stroke::new(3.0_f32, colors.on_accent),
                );
            }
            ui.label(RichText::new("Station Pilot").strong().size(22.));
            ui.add_space(6.);
            muted(ui, "0.5.0");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Settings").clicked() {
                    self.panel = Panel::Settings
                }
                if ui.button("Output").clicked() {
                    self.devices = audio::devices();
                    self.device = self.data.settings.device.clone();
                    self.panel = Panel::Output
                }
                if ui
                    .button(if self.data.settings.processor.enabled {
                        "Processor • On"
                    } else {
                        "Processor"
                    })
                    .clicked()
                {
                    self.panel = Panel::Processor
                }
                ui.add_space(8.);
                let now = Local::now();
                ui.label(
                    RichText::new(clock(now, &self.data.settings))
                        .monospace()
                        .size(19.),
                );
                if self.data.settings.show_clock_date {
                    muted(ui, date(now, &self.data.settings))
                }
                let (label, color) = if self.output.is_none() {
                    ("NO OUTPUT", colors.red)
                } else if self.views.iter().any(|v| v.playing) {
                    ("ON AIR", colors.red)
                } else {
                    ("STANDBY", colors.muted)
                };
                ui.colored_label(color, label);
            });
        });
        ui.add_space(3.);
    }
    fn scope(&mut self, ui: &mut Ui, i: usize) {
        let colors = palette(ui.ctx());
        let (rect, r) =
            ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4., colors.base);
        let c = rect.center();
        let color = colors.accent(i);
        p.line_segment(
            [rect.left_center(), rect.right_center()],
            Stroke::new(1.0_f32, colors.line),
        );
        p.text(
            rect.left_center() + vec2(9., 0.),
            Align2::LEFT_CENTER,
            letter(i),
            FontId::monospace(13.),
            color,
        );
        let source = self.mixer.lock().unwrap().decks[i].source.clone();
        let v = &mut self.views[i];
        if let Some(src) = source {
            const SPAN: f64 = 12.;
            let scale = SPAN / rect.width().max(1.) as f64;
            v.wave.refresh(&src.peaks, scale);
            let pos = v.wave.position(
                ui.input(|input| input.time),
                v.pos,
                v.speed,
                v.playing && v.angle.is_none() && !r.dragged(),
            );
            // Join successive peaks into a continuous envelope. A transparent
            // one-pixel edge avoids flickering gaps at fractional pixel offsets.
            let mut mesh = Mesh::default();
            let edge = 1. / ui.ctx().pixels_per_point();
            for (offset, peak) in v.wave.visible(pos, SPAN) {
                let x = c.x + (offset / scale) as f32;
                let h = (peak.sqrt() * 15.).min(16.);
                let fill = color.gamma_multiply(if x < c.x { 0.43 } else { 0.85 });
                let n = mesh.vertices.len() as u32;
                mesh.colored_vertex(pos2(x, c.y - h - edge), Color32::TRANSPARENT);
                mesh.colored_vertex(pos2(x, c.y - h), fill);
                mesh.colored_vertex(pos2(x, c.y + h), fill);
                mesh.colored_vertex(pos2(x, c.y + h + edge), Color32::TRANSPARENT);
                if n > 0 {
                    for j in n..n + 3 {
                        mesh.add_triangle(j - 4, j, j + 1);
                        mesh.add_triangle(j - 4, j + 1, j - 3);
                    }
                }
            }
            if !mesh.indices.is_empty() {
                p.with_clip_rect(Rect::from_min_max(rect.min + vec2(24., 0.), rect.max))
                    .add(mesh);
            }
            if r.dragged() && v.duration > 0. {
                let t = (v.pos - r.drag_delta().x as f64 * 12. / rect.width() as f64)
                    .clamp(0., v.duration);
                self.mixer.lock().unwrap().decks[i].seek(t);
            }
        }
        p.line_segment(
            [pos2(c.x, rect.top()), pos2(c.x, rect.bottom())],
            Stroke::new(1.5_f32, colors.text),
        );
    }
    fn disc(&mut self, ui: &mut Ui, i: usize) {
        let colors = &crate::theme::DARK;
        let v = &mut self.views[i];
        let color = colors.accent(i);
        let (rect, r) = ui.allocate_exact_size(vec2(106., 106.), Sense::click_and_drag());
        let c = rect.center();
        let p = ui.painter();
        p.circle_filled(c, 52., colors.base);
        for rad in (28..51).step_by(3) {
            p.circle_stroke(c, rad as f32, Stroke::new(1.0_f32, colors.line));
        }
        p.circle_stroke(
            c,
            51.,
            Stroke::new(
                2.0_f32,
                color.gamma_multiply(if v.playing { 1. } else { 0.45 }),
            ),
        );
        let label = |cover: Option<&TextureHandle>, pos: f64, opacity: f32| {
            let mut p = p.clone();
            p.multiply_opacity(opacity);
            let ang = if self.data.settings.rotate_artwork {
                pos as f32 * 3.49
            } else {
                0.
            };
            if let Some(tex) = cover.filter(|_| self.data.settings.artwork) {
                let mut mesh = Mesh::with_texture(tex.id());
                mesh.vertices.push(epaint::Vertex {
                    pos: c,
                    uv: pos2(0.5, 0.5),
                    color: Color32::WHITE,
                });
                for n in 0..=64 {
                    let a = n as f32 * std::f32::consts::TAU / 64.;
                    let dir = Vec2::angled(a);
                    mesh.vertices.push(epaint::Vertex {
                        pos: c + Vec2::angled(a + ang) * 40.,
                        uv: pos2(0.5, 0.5) + dir * 0.5,
                        color: Color32::WHITE,
                    });
                    if n > 0 {
                        mesh.add_triangle(0, n, n + 1)
                    }
                }
                p.add(Shape::mesh(mesh));
            } else {
                p.circle_filled(c, 22., color.gamma_multiply(0.66));
                p.circle_stroke(c, 19., Stroke::new(1.0_f32, colors.base));
            }
            let mark = Vec2::angled(ang - std::f32::consts::FRAC_PI_2);
            p.line_segment(
                [c + mark * 42., c + mark * 49.],
                Stroke::new(3.0_f32, color),
            );
        };
        label(v.cover.as_ref(), v.pos, v.fade_opacity());
        p.circle_filled(c, 5., colors.base);
        p.circle_filled(c, 2., colors.text);
        if v.ready && r.is_pointer_button_down_on() {
            if let Some(point) = r.interact_pointer_pos() {
                let a = (point - c).angle();
                if let Some(last) = v.angle {
                    let d = a - last;
                    v.scratch = (v.scratch + (d.sin().atan2(d.cos()) / 3.49) as f64)
                        .clamp(0., v.duration.max(v.pos + 1.))
                } else {
                    v.scratch = v.pos
                }
                v.angle = Some(a);
                self.mixer.lock().unwrap().decks[i].scratch = Some(v.scratch)
            }
        } else if v.angle.take().is_some() {
            self.mixer.lock().unwrap().decks[i].scratch = None;
        }
        r.on_hover_text("Drag around the platter to scratch. Drop a track to cue.");
    }
    fn deck(&mut self, ui: &mut Ui, i: usize) {
        let colors = palette(ui.ctx());
        let color = colors.accent(i);
        let outer = card(colors).show(ui, |ui| {
            ui.set_min_size(vec2(ui.available_width(), 178.));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("DECK  {}", letter(i)))
                        .color(color)
                        .strong(),
                );
                let v = &self.views[i];
                muted(
                    ui,
                    if v.failed {
                        "UNAVAILABLE"
                    } else if v.preparing() {
                        "LOADING NEXT"
                    } else if let Some(f) = v.fading {
                        if f.incoming {
                            "FADING IN"
                        } else {
                            "FADING OUT"
                        }
                    } else if v.playing {
                        "PLAYING"
                    } else if v.reserved {
                        "CUED • NEXT"
                    } else if v.ready {
                        "CUED"
                    } else if v.track.is_some() {
                        "LOADING"
                    } else {
                        "EMPTY"
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let eject = ui.add_enabled(
                        self.views[i].track.is_some(),
                        Button::new("").small().min_size(vec2(27., 21.)),
                    );
                    let center = eject.rect.center();
                    let ink = if eject.enabled() {
                        color
                    } else {
                        colors.outline
                    };
                    let p = ui.painter();
                    p.add(Shape::convex_polygon(
                        vec![
                            center + vec2(-6., 1.),
                            center + vec2(0., -6.),
                            center + vec2(6., 1.),
                        ],
                        ink,
                        Stroke::NONE,
                    ));
                    p.rect_filled(
                        Rect::from_center_size(center + vec2(0., 4.), vec2(12., 2.)),
                        0.,
                        ink,
                    );
                    if eject
                        .on_hover_text(format!("Eject deck {} • Keep library and queue", letter(i)))
                        .clicked()
                    {
                        self.request_eject(i);
                    }
                    if self.active == i {
                        ui.colored_label(color, "PROGRAM");
                    }
                });
            });
            ui.horizontal(|ui| {
                self.disc(ui, i);
                ui.add_space(4.);
                ui.vertical(|ui| {
                    let v = &self.views[i];
                    let t = v.track.as_ref();
                    let opacity = v.fade_opacity();
                    ui.add_space(10.);
                    line(
                        ui,
                        t.map(|v| v.title.as_str()).unwrap_or("Drop a track"),
                        colors.text.gamma_multiply(opacity),
                        20.,
                    );
                    line(
                        ui,
                        t.map(|v| v.artist.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or(if t.is_none() {
                                "Drag from Library or Queue"
                            } else {
                                "—"
                            }),
                        colors.muted.gamma_multiply(opacity),
                        14.,
                    );
                    ui.add_space(4.);
                    ui.label(
                        RichText::new(format!("{}   /   {}", tc(v.pos), tc(v.duration)))
                            .monospace()
                            .color(color)
                            .size(17.),
                    );
                });
            });
            ui.horizontal(|ui| {
                let v = &self.views[i];
                let mut t = v.pos;
                ui.spacing_mut().slider_width = (ui.available_width() - 66.).max(60.);
                let r = ui.add_enabled(
                    v.duration > 0.,
                    Slider::new(&mut t, 0.0..=v.duration.max(0.1)).show_value(false),
                );
                if r.changed() {
                    self.mixer.lock().unwrap().decks[i].seek(t)
                }
                ui.monospace(format!("-{}", tc(v.duration - v.pos)));
            });
        });
        self.deck_rects[i] = outer.response.rect;
        if let Some(fade) = &self.views[i].fading {
            let rect = outer.response.rect.shrink(10.);
            let a = rect.left_bottom();
            let b = rect.right_bottom();
            ui.painter()
                .line_segment([a, b], Stroke::new(3.0_f32, colors.line));
            ui.painter()
                .line_segment([a, a.lerp(b, fade.level)], Stroke::new(3.0_f32, color));
        }
        if self.dragging.is_some() && outer.response.contains_pointer() {
            ui.painter().rect_stroke(
                outer.response.rect,
                8.,
                Stroke::new(2.0_f32, color),
                StrokeKind::Inside,
            );
        }
    }
    fn meter(&mut self, ui: &mut Ui) {
        let colors = palette(ui.ctx());
        card(colors).show(ui, |ui| {
            ui.set_min_size(vec2(ui.available_width(), 178.));
            ui.horizontal(|ui| {
                ui.strong("Program");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    muted(ui, self.data.settings.output.to_uppercase())
                });
            });
            ui.add_space(4.);
            for i in 0..3 {
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 17.), Sense::hover());
                let p = ui.painter();
                let f = FontId::monospace(11.5);
                p.text(
                    r.left_center(),
                    Align2::LEFT_CENTER,
                    ["L", "R", "LIM"][i],
                    f.clone(),
                    colors.muted,
                );
                let db = if i == 2 {
                    -20. * (1. - self.peaks[i]).max(1e-4).log10()
                } else {
                    20. * self.peaks[i].max(0.001).log10()
                };
                let amount = if i == 2 { db / 18. } else { 1. + db / 60. };
                let width = (r.width() - 70.) / 30.;
                for j in 0..30 {
                    let x = j as f32 / 30.;
                    let color = if x >= amount {
                        colors.line
                    } else if i == 2 || x > 0.92 {
                        colors.amber
                    } else {
                        colors.green
                    };
                    p.rect_filled(
                        Rect::from_min_size(
                            r.min + vec2(27. + j as f32 * width, 3.),
                            vec2(width - 1., 11.),
                        ),
                        1.,
                        color,
                    );
                }
                p.text(
                    r.right_center(),
                    Align2::RIGHT_CENTER,
                    format!("{db:.1}"),
                    f,
                    colors.muted,
                );
            }
            ui.add_space(3.);
            ui.horizontal(|ui| {
                muted(ui, "Master");
                ui.spacing_mut().slider_width = (ui.available_width() - 68.).max(42.);
                slider(ui, &mut self.data.settings.gain, 0., 100., 1., "%");
            });
            ui.horizontal(|ui| {
                ui.colored_label(colors.green, "A");
                ui.spacing_mut().slider_width = ui.available_width() - 34.;
                if ui
                    .add(Slider::new(&mut self.balance, -1.0..=1.0).show_value(false))
                    .double_clicked()
                {
                    self.balance = 0.
                }
                ui.colored_label(colors.amber, "B");
            });
        });
    }
    fn console(&mut self, ui: &mut Ui) {
        let colors = palette(ui.ctx());
        if self.data.settings.show_waveforms {
            self.scope(ui, 0);
            self.scope(ui, 1);
        }
        let width = ui.available_width();
        let mid = (width * 0.227).clamp(223., 340.);
        let side = (width - mid - 12.) / 2.;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(side, 196.), Layout::top_down(Align::Min), |ui| {
                self.deck(ui, 0)
            });
            ui.allocate_ui_with_layout(vec2(mid, 196.), Layout::top_down(Align::Min), |ui| {
                self.meter(ui)
            });
            ui.allocate_ui_with_layout(vec2(side, 196.), Layout::top_down(Align::Min), |ui| {
                self.deck(ui, 1)
            });
        });
        card(colors).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                for i in 0..2 {
                    ui.push_id(i, |ui| {
                        if ui
                            .add_sized(
                                [78., 29.],
                                Button::new(
                                    RichText::new(format!(
                                        "{}  {}",
                                        letter(i),
                                        if self.views[i].playing {
                                            "Pause"
                                        } else {
                                            "Play"
                                        }
                                    ))
                                    .color(colors.on_accent)
                                    .strong(),
                                )
                                .fill(colors.accent(i)),
                            )
                            .clicked()
                        {
                            self.play(i)
                        }
                        if ui.button("Stop").clicked() {
                            self.stop(i)
                        }
                        if ui.button("Cue").on_hover_text("Return to start").clicked() {
                            self.stop(i);
                            if !self.views[1 - i].playing {
                                self.active = i;
                            }
                            self.record(i, "Re-cued");
                        }
                    });
                    ui.separator();
                }
                let program = self.program_index();
                if ui
                    .add_enabled(
                        !self
                            .views
                            .iter()
                            .any(|v| v.fading.is_some() || v.preparing()),
                        Button::new("Take next"),
                    )
                    .on_hover_text(format!(
                        "Take deck {} • Use the cue first, otherwise load from queue",
                        letter(if self.views[program].playing {
                            1 - program
                        } else {
                            program
                        })
                    ))
                    .clicked()
                {
                    self.next(program, true)
                }
                ui.checkbox(&mut self.data.settings.auto, "Auto advance");
                ui.checkbox(&mut self.data.settings.rotation, "Rotation");
            });
            ui.horizontal_wrapped(|ui| {
                for i in 0..2 {
                    ui.push_id(("pitch", i), |ui| {
                        ui.colored_label(colors.accent(i), letter(i));
                        let v = &mut self.views[i];
                        muted(ui, "Pitch");
                        let mut pct = if v.track.is_none() {
                            0.0
                        } else {
                            ((v.speed - 1.) * 100.) as f32
                        };
                        ui.spacing_mut().slider_width = ((width - 695.) / 4.).clamp(46., 160.);
                        slider(ui, &mut pct, -16., 16., 0.1, "%");
                        v.speed = 1. + pct as f64 / 100.;
                        muted(ui, "Trim");
                        slider(ui, &mut v.trim, -24., 12., 0.1, " dB");
                        if small(ui, "Reset") {
                            v.trim = 0.;
                            v.speed = 1.;
                            self.balance = 0.
                        }
                    });
                    ui.separator();
                }
                ui.checkbox(&mut self.data.settings.key_lock, "Key lock");
            });
        });
    }

    fn queue(&mut self, ui: &mut Ui, drag_pos: Pos2) {
        let colors = palette(ui.ctx());
        let outer = card(colors).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.horizontal(|ui| {
                ui.heading("Playout queue");
                muted(ui, format!("{} items", self.data.queue.len()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if small(ui, "+ Stop") {
                        self.data.queue.push(String::new());
                        self.dirty = true;
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                if small(ui, "Select all") {
                    self.selected_q = (0..self.data.queue.len()).collect();
                }
                if small(ui, "Deselect") {
                    self.selected_q.clear()
                }
                if small(ui, "Remove") {
                    for &n in self.selected_q.iter().rev() {
                        if n < self.data.queue.len() {
                            self.data.queue.remove(n);
                        }
                    }
                    self.selected_q.clear();
                    self.dirty = true;
                }
                if small(ui, "Clear queue") {
                    self.data.queue.clear();
                    self.selected_q.clear();
                    self.dirty = true;
                }
            });
            let program = self.program_index();
            let now_ms = Local::now().timestamp_millis();
            let idle = !self.views[program].playing;
            let [a, b] = &mut self.views;
            let (on_air, standby) = if program == 0 { (a, b) } else { (b, a) };
            let starts = queue_starts_with_cue(&self.data, on_air, Some(standby), now_ms);
            ui.horizontal(|ui| {
                muted(ui, "    TRACK");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    muted(ui, "LENGTH      EST. START         ")
                });
            });
            ui.separator();
            if starts.is_empty() {
                muted(ui, "Drop songs here to queue them.")
            }
            ScrollArea::vertical()
                .id_salt("queue")
                .auto_shrink([false, false])
                .show_rows(ui, 41., self.data.queue.len(), |ui, range| {
                    for n in range {
                        let Some(key) = self.data.queue.get(n).cloned() else {
                            break;
                        };
                        let stop = key.is_empty();
                        let selected = self.selected_q.contains(&n);
                        let t = self.data.tracks.get(&key);
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 41.), Sense::hover());
                        let r = ui.interact(rect, ui.id().with(("q", n)), Sense::click_and_drag());
                        let p = ui.painter_at(rect);
                        row_bg(colors, &p, rect, selected, r.hovered());
                        let time = starts[n]
                            .and_then(chrono::DateTime::from_timestamp_millis)
                            .map(|t| clock(t.with_timezone(&Local), &self.data.settings))
                            .unwrap_or_else(|| "—".into());
                        if stop {
                            p.text(
                                rect.left_center() + vec2(26., 0.),
                                Align2::LEFT_CENTER,
                                "STOP   /   RE-CUE NEXT",
                                FontId::monospace(13.),
                                colors.amber,
                            );
                        }
                        if let Some(t) = t {
                            if n == 0 && self.views[1 - program].reserved {
                                p.text(
                                    rect.left_center() + vec2(12., 0.),
                                    Align2::CENTER_CENTER,
                                    letter(1 - program),
                                    FontId::monospace(13.),
                                    if selected {
                                        colors.on_accent
                                    } else {
                                        colors.accent(1 - program)
                                    },
                                );
                            }
                            row_text(colors, &p, rect, t, 169.);
                            p.text(
                                rect.right_center() - vec2(124., 0.),
                                Align2::RIGHT_CENTER,
                                tc(t.duration),
                                FontId::monospace(12.),
                                colors.muted,
                            );
                        }
                        let anchor = rect.right_center() - vec2(26., 0.);
                        if let Some(start) = starts[n] {
                            let seconds = ((start - now_ms).max(0) + 999) / 1000;
                            let label = match (idle, seconds) {
                                (true, 0) => "On play".to_owned(),
                                (false, 0) => "Now".to_owned(),
                                (true, _) => format!("+{}", tc(seconds as f64)),
                                (false, _) => format!("in {}", tc(seconds as f64)),
                            };
                            p.text(
                                anchor + vec2(0., 9.),
                                Align2::RIGHT_CENTER,
                                label,
                                FontId::monospace(11.),
                                colors.muted,
                            );
                        }
                        p.text(
                            anchor - vec2(0., if starts[n].is_some() { 8. } else { 0. }),
                            Align2::RIGHT_CENTER,
                            time,
                            FontId::monospace(12.),
                            if n == 0 { colors.green } else { colors.muted },
                        );
                        if r.clicked() {
                            if ui.input(|i| i.modifiers.shift) {
                                let last = self.last_q.unwrap_or(n);
                                self.selected_q.extend(last.min(n)..=last.max(n));
                            } else if !self.selected_q.remove(&n) {
                                self.selected_q.insert(n);
                            }
                            self.last_q = Some(n)
                        }
                        if r.drag_started() {
                            let indices = if selected {
                                self.selected_q.iter().copied().collect::<Vec<_>>()
                            } else {
                                vec![n]
                            };
                            self.dragging = Some((
                                indices
                                    .iter()
                                    .filter_map(|n| self.data.queue.get(*n).cloned())
                                    .collect(),
                                indices,
                            ));
                        }
                        let hit = rect
                            .expand2(vec2(0., ui.spacing().item_spacing.y / 2.))
                            .intersect(ui.clip_rect());
                        if hit.contains(drag_pos) {
                            let below = drag_pos.y > rect.center().y;
                            let y = if below { rect.bottom() } else { rect.top() };
                            self.over = Some((
                                n + below as usize,
                                Rect::from_center_size(
                                    pos2(rect.center().x, y),
                                    vec2(rect.width(), 3.),
                                ),
                            ));
                        }
                        let mut remove = false;
                        r.context_menu(|ui| {
                            if !stop {
                                for i in 0..2 {
                                    if ui.button(format!("Cue on deck {}", letter(i))).clicked() {
                                        self.place(vec![key.clone()], vec![n], Target::Deck(i));
                                        ui.close_menu();
                                    }
                                }
                                if ui.button("Insert stop and re-cue before").clicked() {
                                    self.data.queue.insert(n, String::new());
                                    self.selected_q.clear();
                                    self.dirty = true;
                                    ui.close_menu();
                                }
                                if ui.button("Insert stop and re-cue after").clicked() {
                                    self.data.queue.insert(n + 1, String::new());
                                    self.selected_q.clear();
                                    self.dirty = true;
                                    ui.close_menu();
                                }
                            }
                            if ui.button("Remove from queue").clicked() {
                                remove = true;
                                ui.close_menu();
                            }
                        });
                        let x = Rect::from_center_size(
                            rect.right_center() - vec2(11., 0.),
                            vec2(21., 25.),
                        );
                        p.text(
                            x.center(),
                            Align2::CENTER_CENTER,
                            "×",
                            FontId::proportional(18.),
                            colors.muted,
                        );
                        if ui
                            .interact(x, ui.id().with(("del", n)), Sense::click())
                            .clicked()
                            || remove
                        {
                            self.data.queue.remove(n);
                            self.selected_q.clear();
                            self.dirty = true;
                            break;
                        }
                    }
                });
        });
        self.queue_rect = outer.response.rect;
    }
    fn matches(&mut self) {
        let filter = format!(
            "{}|{}|{}|{:?}",
            self.tab, self.query, self.category, self.folder
        );
        if self.invalid || filter != self.filter_key {
            let query = self.query.to_lowercase();
            let q = query.split_whitespace().collect::<Vec<_>>();
            self.listed = self
                .data
                .tracks
                .iter()
                .filter(|(_, t)| {
                    if self.tab == 1
                        && self
                            .folder
                            .as_ref()
                            .is_some_and(|root| !t.path.starts_with(root))
                    {
                        return false;
                    }
                    if self.tab == 2 && !self.category.is_empty() && self.category != t.category {
                        return false;
                    }
                    let s = format!("{} {} {}", t.title, t.artist, t.category).to_lowercase();
                    q.iter().all(|w| s.contains(w))
                })
                .map(|(k, _)| k.clone())
                .collect();
            self.listed
                .sort_by_cached_key(|id| self.data.tracks[id].title.to_lowercase());
            self.filter_key = filter;
            self.invalid = false;
        }
    }
    fn selection(&self, id: &str) -> Vec<String> {
        if !id.is_empty() && !self.selected.contains(id) {
            return vec![id.to_owned()];
        }
        self.listed
            .iter()
            .filter(|id| self.selected.contains(*id))
            .cloned()
            .collect()
    }
    fn assign(&mut self, ids: &[String], cat: &str) {
        for id in ids {
            if let Some(t) = self.data.tracks.get_mut(id) {
                t.category = cat.into()
            }
        }
        self.changed();
        self.selected.clear();
    }
    fn library(&mut self, ui: &mut Ui) {
        let colors = palette(ui.ctx());
        card(colors).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.horizontal_wrapped(|ui| {
                for (i, name) in ["Library", "Folders", "Categories", "Schedule", "History"]
                    .iter()
                    .enumerate()
                {
                    if ui.selectable_label(self.tab == i, *name).clicked() {
                        self.tab = i;
                        self.selected.clear();
                        self.query.clear();
                    }
                }
            });
            ui.separator();
            if self.tab == 4 {
                ui.horizontal(|ui| {
                    ui.label("Activity");
                    ui.add(
                        TextEdit::singleline(&mut self.history_filter).hint_text("Filter history"),
                    );
                });
                let q = self.history_filter.to_lowercase();
                ScrollArea::vertical().id_salt("history").show(ui, |ui| {
                    for row in self
                        .data
                        .history
                        .iter()
                        .filter(|r| q.is_empty() || r.to_lowercase().contains(&q))
                        .take(1000)
                    {
                        ui.label(row);
                        ui.separator();
                    }
                });
                return;
            }
            if self.tab == 3 {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.data.settings.scheduler, "Scheduler enabled");
                    if btn(ui, "+ Add event", colors.green) {
                        self.event = crate::model::Event {
                            date: Local::now().date_naive().to_string(),
                            time: "12:00".into(),
                            repeat: 1,
                            ..Default::default()
                        };
                        self.event_index = None;
                        self.song_query.clear();
                        self.panel = Panel::Schedule;
                    }
                });
                muted(
                    ui,
                    "Due tracks go to the front of the queue. Times use the local clock.",
                );
                ScrollArea::vertical().id_salt("events").show(ui, |ui| {
                    let mut remove = None;
                    for (i, e) in self.data.events.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.monospace(format!("{}  {}  {}", e.date, e.time, REPEATS[e.repeat]));
                            if small(ui, "Edit") {
                                self.event = e.clone();
                                self.event_index = Some(i);
                                self.song_query.clear();
                                self.panel = Panel::Schedule
                            }
                            if small(ui, "×") {
                                remove = Some(i)
                            }
                            if let Some(t) = self.data.tracks.get(&e.track) {
                                line(ui, &t.title, colors.text, 14.);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        self.data.events.remove(i);
                        self.dirty = true;
                    }
                });
                return;
            }
            if self.tab == 1 {
                ui.horizontal_wrapped(|ui| {
                    if small(ui, "All folders") {
                        self.folder = None;
                    }
                    if let Some(folder) = self.folder.clone() {
                        if small(ui, "Up") {
                            self.folder = if self.data.folders.contains_key(&folder) {
                                None
                            } else {
                                folder.parent().map(|p| p.to_owned())
                            };
                        }
                        if small(ui, "Rescan") {
                            self.link(vec![folder.clone()], Target::Library)
                        }
                        if small(ui, "Relink") {
                            if let Some(new) = rfd::FileDialog::new().pick_folder() {
                                self.relocate(folder.clone(), new);
                            }
                        }
                        line(ui, &folder.display().to_string(), colors.muted, 13.);
                    }
                });
                let dirs = if let Some(folder) = &self.folder {
                    self.data
                        .tracks
                        .values()
                        .filter_map(|t| {
                            let rel = t.path.strip_prefix(folder).ok()?;
                            if rel.components().count() < 2 {
                                return None;
                            }
                            Some(folder.join(rel.iter().next()?))
                        })
                        .collect::<std::collections::BTreeSet<_>>()
                } else {
                    self.data.folders.keys().cloned().collect()
                };
                ScrollArea::vertical()
                    .max_height(83.)
                    .id_salt("dirs")
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for folder in dirs {
                                if ui
                                    .button(format!(
                                        "+  {}",
                                        folder.file_name().unwrap_or_default().to_string_lossy()
                                    ))
                                    .on_hover_text(folder.display().to_string())
                                    .clicked()
                                {
                                    self.folder = Some(folder);
                                    self.selected.clear();
                                }
                            }
                        });
                    });
            }
            if self.tab == 2 {
                ui.horizontal_wrapped(|ui| {
                    if small(ui, "+ Category") {
                        self.new_cat.clear();
                        self.panel = Panel::Category;
                    }
                    ComboBox::from_id_salt("cat")
                        .selected_text(if self.category.is_empty() {
                            "All categories"
                        } else {
                            &self.category
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.category,
                                String::new(),
                                "All categories",
                            );
                            for c in &self.data.categories {
                                ui.selectable_value(&mut self.category, c.clone(), c);
                            }
                        });
                    if !self.category.is_empty() && small(ui, "Queue category") {
                        self.matches();
                        self.place(
                            self.listed.clone(),
                            vec![],
                            Target::Queue(self.data.queue.len()),
                        );
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text("Search title, artist or category")
                        .desired_width((ui.available_width() - 214.).max(85.)),
                );
                if btn(ui, "Link audio", colors.green) {
                    self.link(crate::pick(false), Target::Library)
                }
                if ui.button("Link folder").clicked() {
                    self.link(crate::pick(true), Target::Library)
                }
            });
            self.matches();
            ui.horizontal_wrapped(|ui| {
                if small(ui, "Select all") {
                    self.selected = self.listed.iter().cloned().collect();
                }
                if small(ui, "Clear") {
                    self.selected.clear()
                }
                if small(ui, "+ Queue") {
                    self.place(
                        self.selection(""),
                        vec![],
                        Target::Queue(self.data.queue.len()),
                    );
                }
                if small(ui, "Remove") && !self.selected.is_empty() {
                    self.pending_remove = self.selection("");
                    self.panel = Panel::Remove
                }
                muted(
                    ui,
                    format!(
                        "{} tracks  /  {} selected",
                        self.listed.len(),
                        self.selected.len()
                    ),
                );
            });
            ui.separator();
            if self.listed.is_empty() {
                ui.add_space(12.);
                ui.centered_and_justified(|ui| {
                    muted(
                        ui,
                        if self.scanning {
                            "Reading audio files…"
                        } else if self.data.tracks.is_empty() {
                            "Drop audio files or folders here to link them"
                        } else {
                            "No matching tracks"
                        },
                    )
                });
                return;
            }
            ScrollArea::vertical()
                .id_salt(("library", self.tab))
                .auto_shrink([false, false])
                .show_rows(ui, 41., self.listed.len(), |ui, range| {
                    for n in range {
                        let id = self.listed[n].clone();
                        let t = &self.data.tracks[&id];
                        let selected = self.selected.contains(&id);
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 41.), Sense::hover());
                        let r = ui
                            .interact(rect, ui.id().with(("t", &id)), Sense::click_and_drag())
                            .on_hover_text(t.path.display().to_string());
                        let p = ui.painter_at(rect);
                        row_bg(colors, &p, rect, selected, r.hovered());
                        row_text(colors, &p, rect, t, 171.);
                        p.text(
                            rect.right_center() - vec2(43., 0.),
                            Align2::RIGHT_CENTER,
                            tc(t.duration),
                            FontId::monospace(13.),
                            colors.muted,
                        );
                        p.with_clip_rect(Rect::from_min_max(
                            rect.right_center() - vec2(168., 17.),
                            rect.right_center() - vec2(93., -17.),
                        ))
                        .text(
                            rect.right_center() - vec2(166., 0.),
                            Align2::LEFT_CENTER,
                            &t.category,
                            FontId::proportional(12.),
                            colors.green,
                        );
                        let add = Rect::from_center_size(
                            rect.right_center() - vec2(17., 0.),
                            vec2(31., 27.),
                        );
                        p.rect_filled(add, 5., colors.button);
                        p.text(
                            add.center(),
                            Align2::CENTER_CENTER,
                            "+",
                            FontId::proportional(19.),
                            colors.text,
                        );
                        if r.double_clicked()
                            || ui
                                .interact(add, ui.id().with(("add", n)), Sense::click())
                                .clicked()
                        {
                            self.place(
                                vec![id.clone()],
                                vec![],
                                Target::Queue(self.data.queue.len()),
                            );
                        } else if r.clicked() {
                            if ui.input(|i| i.modifiers.shift) {
                                let a = self
                                    .listed
                                    .iter()
                                    .position(|key| Some(key) == self.last_click.as_ref())
                                    .unwrap_or(n);
                                self.selected
                                    .extend(self.listed[a.min(n)..=a.max(n)].iter().cloned());
                            } else if !self.selected.remove(&id) {
                                self.selected.insert(id.clone());
                            }
                            self.last_click = Some(id.clone());
                        }
                        if r.drag_started() {
                            self.dragging = Some((self.selection(&id), vec![]));
                        }
                        r.context_menu(|ui| {
                            let ids = self.selection(&id);
                            for (name, target) in [
                                ("Add to queue", Target::Queue(self.data.queue.len())),
                                ("Cue on deck A", Target::Deck(0)),
                                ("Cue on deck B", Target::Deck(1)),
                            ] {
                                if ui.button(name).clicked() {
                                    self.place(ids.clone(), vec![], target);
                                    ui.close_menu();
                                }
                            }
                            ui.menu_button("Set category", |ui| {
                                if ui.button("Uncategorized").clicked() {
                                    self.assign(&ids, "");
                                    ui.close_menu();
                                }
                                for cat in self.data.categories.clone() {
                                    if ui.button(&cat).clicked() {
                                        self.assign(&ids, &cat);
                                        ui.close_menu();
                                    }
                                }
                                if ui.button("+ New category").clicked() {
                                    self.selected = ids.iter().cloned().collect();
                                    self.new_cat.clear();
                                    self.panel = Panel::Category;
                                    ui.close_menu();
                                }
                            });
                            if ui.button("Edit / locate file").clicked() {
                                self.edit = self.data.tracks[&id].clone();
                                self.panel = Panel::Edit;
                                ui.close_menu();
                            }
                            if ui.button("Remove links").clicked() {
                                self.pending_remove = ids;
                                self.panel = Panel::Remove;
                                ui.close_menu();
                            }
                        });
                    }
                });
        });
    }
    fn relocate(&mut self, folder: std::path::PathBuf, new: std::path::PathBuf) {
        let new = new.canonicalize().unwrap_or(new);
        let mut moved = 0;
        for t in self.data.tracks.values_mut() {
            if let Ok(rel) = t.path.strip_prefix(&folder) {
                let file = new.join(rel);
                if file.is_file() {
                    t.path = file;
                    t.root = Some(new.clone());
                    moved += 1;
                }
            }
        }
        if moved > 0 {
            self.data.folders.entry(new.clone()).or_insert_with(id);
            if !self
                .data
                .tracks
                .values()
                .any(|t| t.root.as_ref() == Some(&folder))
            {
                self.data.folders.remove(&folder);
            }
            self.folder = Some(new);
            self.changed();
        }
        self.note(format!("{moved} tracks reconnected"));
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.strong("Display and local time");
        let s = &mut self.data.settings;
        ui.horizontal(|ui| {
            ui.label("Theme");
            ui.selectable_value(&mut s.theme, AppTheme::Dark, "Dark");
            ui.selectable_value(&mut s.theme, AppTheme::Light, "Light");
            ui.selectable_value(&mut s.theme, AppTheme::System, "System");
        });
        ui.horizontal_wrapped(|ui| {
            #[cfg(not(target_os = "macos"))]
            ui.checkbox(
                &mut s.hardware_acceleration,
                "Prefer hardware acceleration (restart)",
            ).on_hover_text("When unchecked, Station Pilot tries software rendering on restart. If it fails, the app restores automatic graphics. Both modes need OpenGL 2.0 or newer.");
            ui.checkbox(&mut s.show_waveforms, "Deck waveforms");
            ui.checkbox(&mut s.artwork, "Cover art");
            ui.checkbox(&mut s.rotate_artwork, "Rotate platters");
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut s.show_clock_date, "Show date");
            for (key, val, opts) in [
                ("Date", &mut s.date_format, &["iso", "dmy", "mdy"][..]),
                ("Clock", &mut s.time_format, &["12h", "24h"][..]),
            ] {
                ComboBox::from_label(key)
                    .width(70.)
                    .selected_text(val.to_uppercase())
                    .show_ui(ui, |ui| {
                        for option in opts {
                            ui.selectable_value(val, option.to_string(), option.to_uppercase());
                        }
                    });
            }
        });
        ui.separator();
        ui.strong("Playout queue");
        ui.horizontal(|ui| {
            ui.label("Hold to insert");
            slider(ui, &mut s.queue_hold, 1., 2., 0.1, " s");
        });
        muted(ui, "Drop to add at the end. Hold over the queue to choose a position. Reorder queued tracks immediately.");
        ui.separator();
        ui.strong("OBS browser dock");
        ui.checkbox(&mut self.enabled, "Enable local dock URL");
        ui.checkbox(&mut self.share, "Share settings and linked music");
        muted(
            ui,
            "OBS runs its own player, queue and history. Keep this window or the tray app open.",
        );
        let port = if self.port.trim().is_empty() {
            Some(0)
        } else {
            self.port.trim().parse::<u16>().ok().filter(|n| *n > 0)
        };
        ui.horizontal(|ui| {
            ui.label("Port");
            ui.add(
                TextEdit::singleline(&mut self.port)
                    .desired_width(78.)
                    .hint_text("Auto"),
            );
            if ui.button("Check port").clicked() {
                self.note(match port {
                    None => "Invalid port".into(),
                    Some(port) => self
                        .dock
                        .execute(Command::Check { port })
                        .map(|_| "Port available".to_string())
                        .unwrap_or_else(|e| e),
                })
            }
            if self.tray.is_some() {
                ComboBox::from_label("On close")
                    .width(85.)
                    .selected_text(&self.close_action)
                    .show_ui(ui, |ui| {
                        for item in ["ask", "tray", "quit"] {
                            ui.selectable_value(&mut self.close_action, item.into(), item);
                        }
                    });
            }
        });
        if ui
            .add_enabled(port.is_some(), Button::new("Apply dock and tray settings"))
            .clicked()
        {
            let preferences = json!({"enabled":self.enabled,"shared":self.share,"port":port,"closeAction":self.close_action});
            let snapshot = if self.enabled && self.share {
                self.data.clone()
            } else {
                Profile::default()
            };
            match self.dock.execute(Command::Apply {
                preferences,
                snapshot,
            }) {
                Ok(v) => {
                    if self.enabled {
                        self.port = v["port"].to_string()
                    }
                    self.dock_status = v;
                    self.note("Dock settings saved")
                }
                Err(e) => self.note(e),
            }
        }
        if let Some(url) = self.dock_status["url"].as_str() {
            let mut url = url.to_string();
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut url)
                        .interactive(false)
                        .desired_width(395.),
                );
                if ui.button("Copy URL").clicked() {
                    ui.ctx().copy_text(url);
                    self.note("Dock URL copied")
                }
            });
        }
        ui.separator();
        ui.strong("Profile backup");
        muted(ui,"Includes settings, links, queue, schedule and activity. Audio stays on its original drive.");
        ui.horizontal(|ui| {
            if ui.button("Export JSON").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("station-pilot.json")
                    .save_file()
                {
                    match fs::write(
                        &path,
                        serde_json::to_vec_pretty(&self.data.backup()).unwrap(),
                    ) {
                        Ok(()) => {
                            self.note("Profile saved");
                            if let Some(parent) = path.parent() {
                                let _ = std::process::Command::new(if cfg!(windows) {
                                    "explorer.exe"
                                } else if cfg!(target_os = "macos") {
                                    "open"
                                } else {
                                    "xdg-open"
                                })
                                .arg(parent)
                                .spawn();
                            }
                        }
                        Err(e) => self.note(e.to_string()),
                    }
                }
            }
            if ui.button("Import JSON").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Profile", &["json"])
                    .pick_file()
                {
                    let tx = self.tx.clone();
                    thread::spawn(move || {
                        let result = fs::read(path)
                            .map_err(|e| e.to_string())
                            .and_then(|bytes| {
                                serde_json::from_slice(&bytes).map_err(|e| e.to_string())
                            })
                            .and_then(|v| legacy(&v, &base()));
                        let _ = tx.send(match result {
                            Ok(p) => review(p),
                            Err(e) => Notice::Info(e),
                        });
                    });
                }
            }
        });
        #[cfg(windows)]
        {
            ui.separator();
            ui.strong("Updates");
            ui.horizontal(|ui| {
                ui.checkbox(
                    &mut self.data.settings.check_updates,
                    "Check for updates on startup",
                );
                if ui
                    .add_enabled(!self.fetching, Button::new("Check now"))
                    .clicked()
                {
                    self.check_update()
                }
            });
            if let Some(tag) = self.update.clone() {
                ui.label(format!(
                    "{tag} is available. Installation quits the app and disconnects OBS."
                ));
                if ui
                    .add_enabled(
                        !self.fetching && !self.views.iter().any(|v| v.playing || v.busy()),
                        Button::new("Download and install update"),
                    )
                    .clicked()
                {
                    self.fetching = true;
                    let tx = self.tx.clone();
                    self.note("Downloading update…");
                    thread::spawn(move || {
                        let path = base().join("Native").join(format!("update-{}.msi", id()));
                        let result = crate::updates::download(&tag, &path, |n, total| {
                            let _ = tx.send(Notice::Info(format!(
                                "Downloading update • {}%",
                                n * 100 / total
                            )));
                        })
                        .map(|_| path)
                        .map_err(|e| e.to_string());
                        let _ = tx.send(Notice::Installer(result));
                    });
                }
            }
        }
        ui.separator();
        ui.strong("About Station Pilot   •   0.5.0");
        ui.horizontal(|ui| {
            support(ui);
            if ui.button("View releases").clicked() {
                let _ = webbrowser::open("https://github.com/bitwraith21/station-pilot/releases");
            }
        });
    }
    fn processor(&mut self, ui: &mut Ui) {
        let s = &mut self.data.settings;
        let p = &mut s.processor;
        ui.horizontal(|ui| {
            ui.checkbox(&mut p.enabled, "Processing");
            ComboBox::from_id_salt("preset")
                .width(235.)
                .selected_text(
                    self.presets
                        .iter()
                        .find(|(_, v)| v == p)
                        .map(|(n, _)| n.as_str())
                        .unwrap_or("Custom"),
                )
                .show_ui(ui, |ui| {
                    for (name, v) in &self.presets {
                        ui.selectable_value(p, *v, name);
                    }
                });
            if ui.button("Reset").clicked() {
                *p = self.presets[0].1;
                s.limiter = audio::Mix::default().limit;
            }
        });
        ui.spacing_mut().slider_width = 230.;
        Grid::new("processor").min_col_width(132.).show(ui, |ui| {
            for (name, value, lo, hi, step, unit) in [
                ("High-pass", &mut p.highpass, 20., 200., 1., " Hz"),
                ("Low", &mut p.low, -12., 12., 0.5, " dB"),
                ("Mid", &mut p.mid, -12., 12., 0.5, " dB"),
                ("High", &mut p.high, -12., 12., 0.5, " dB"),
                ("Threshold", &mut p.threshold, -60., 0., 1., " dB"),
                ("Ratio", &mut p.ratio, 1., 20., 0.1, " : 1"),
                ("Attack", &mut p.attack, 1., 250., 1., " ms"),
                ("Release", &mut p.release, 20., 1000., 1., " ms"),
                ("Makeup", &mut p.makeup, -12., 12., 0.5, " dB"),
            ] {
                ui.label(name);
                slider(ui, value, lo, hi, step, unit);
                ui.end_row();
            }
        });
        ui.separator();
        ui.strong("Output peak limiter");
        Grid::new("limiter").min_col_width(132.).show(ui, |ui| {
            ui.label("Ceiling");
            slider(ui, &mut s.limiter.ceiling, -12., -0.5, 0.5, " dBFS");
            ui.end_row();
            ui.label("Release");
            slider(ui, &mut s.limiter.release, 20., 500., 5., " ms");
            ui.end_row();
        });
    }
    fn apply_output(&mut self, reconnect: bool) -> bool {
        if !reconnect && self.output.is_some() && self.data.settings.device == self.device {
            return true;
        }
        match audio::Output::open(self.mixer.clone(), &self.device) {
            Ok(output) => {
                let message = format!("Connected to {}", output.name);
                self.output = Some(output);
                self.data.settings.device = self.device.clone();
                self.changed();
                self.note(message);
                true
            }
            Err(e) => {
                self.note(format!("Could not switch output. {e}"));
                false
            }
        }
    }
    fn output_settings(&mut self, ui: &mut Ui) {
        let colors = palette(ui.ctx());
        ui.label("Audio output device");
        ComboBox::from_id_salt("device")
            .selected_text(if self.device.is_empty() {
                "System default"
            } else {
                &self.device
            })
            .width(465.)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.device, String::new(), "System default");
                for d in &self.devices {
                    ui.selectable_value(&mut self.device, d.clone(), d);
                }
            });
        ui.horizontal(|ui| {
            if ui.button("Refresh devices").clicked() {
                self.devices = audio::devices()
            }
            let idle = !self.views.iter().any(|v| v.playing || v.busy());
            if ui.button("Apply output").clicked() {
                self.apply_output(true);
            }
            if ui.add_enabled(idle, Button::new("Test output")).clicked()
                && self.apply_output(false)
            {
                if let Some(o) = &self.output {
                    self.mixer.lock().unwrap().tone = o.rate as usize / 2;
                }
            }
        });
        muted(
            ui,
            "Done applies your selection. Pause both decks to play a test tone.",
        );
        if let Some(o) = &self.output {
            ui.label(
                RichText::new(format!("Connected  •  {}  •  {} Hz", o.name, o.rate))
                    .color(colors.green),
            );
        } else {
            ui.colored_label(colors.amber, "No audio output connected");
        }
        ui.horizontal(|ui| {
            ui.label("Channels");
            for mode in ["stereo", "mono"] {
                ui.selectable_value(&mut self.data.settings.output, mode.into(), mode);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Transition overlap");
            slider(ui, &mut self.data.settings.fade, 0., 12., 0.5, " s");
        });
    }
    fn dialog_body(&mut self, ctx: &Context, ui: &mut Ui, panel: Panel) {
        let colors = palette(ui.ctx());
        match panel {
            Panel::Settings => self.settings(ui),
            Panel::Processor => self.processor(ui),
            Panel::Output => self.output_settings(ui),
            Panel::Category => {
                ui.add(
                    TextEdit::singleline(&mut self.new_cat)
                        .char_limit(80)
                        .hint_text("Category name"),
                );
                let cat = self.new_cat.trim().to_string();
                if !cat.is_empty() && btn(ui, "Create", colors.green) {
                    self.data.categories.insert(cat.clone());
                    self.assign(&self.selection(""), &cat);
                    self.category = cat;
                    self.panel = Panel::None;
                }
            }
            Panel::Edit => {
                ui.label("Track title");
                ui.text_edit_singleline(&mut self.edit.title);
                ui.label("Artist");
                ui.text_edit_singleline(&mut self.edit.artist);
                ComboBox::from_label("Category")
                    .selected_text(if self.edit.category.is_empty() {
                        "Uncategorized"
                    } else {
                        &self.edit.category
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.edit.category,
                            String::new(),
                            "Uncategorized",
                        );
                        for cat in &self.data.categories {
                            ui.selectable_value(&mut self.edit.category, cat.clone(), cat);
                        }
                    });
                ui.checkbox(&mut self.edit.rotation, "Include in rotation");
                ui.label(self.edit.path.display().to_string());
                if ui.button("Locate original audio").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Audio", media::EXT)
                        .pick_file()
                    {
                        if let Some(t) = media::inspect(path, None) {
                            self.edit.path = t.path;
                            self.edit.root = None;
                            self.edit.duration = t.duration;
                        }
                    }
                }
                if btn(ui, "Save track", colors.green) {
                    self.data
                        .tracks
                        .insert(self.edit.id.clone(), self.edit.clone());
                    self.changed();
                    self.panel = Panel::None
                }
            }
            Panel::Import => {
                let preview = self.preview.as_mut().unwrap();
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{} ready   •   {} duplicates   •   {} skipped",
                        preview.tracks.len(),
                        preview.duplicates,
                        preview.errors
                    ));
                    ui.checkbox(&mut preview.reverse, "Swap titles and artists");
                });
                ui.add(TextEdit::singleline(&mut preview.search).hint_text("Search preview"));
                let q = preview.search.to_lowercase();
                let rows = preview
                    .tracks
                    .iter()
                    .filter(|t| {
                        q.is_empty()
                            || format!("{} {} {}", t.path.display(), t.artist, t.title)
                                .to_lowercase()
                                .contains(&q)
                    })
                    .collect::<Vec<_>>();
                ui.columns(3, |cols| {
                    for (u, title) in cols.iter_mut().zip(["ORIGINAL FILE", "TITLE", "ARTIST"]) {
                        muted(u, title)
                    }
                });
                ScrollArea::vertical()
                    .max_height(300.)
                    .id_salt("review")
                    .show_rows(ui, 24., rows.len(), |ui, range| {
                        for i in range {
                            let t = rows[i];
                            ui.columns(3, |cols| {
                                let (title, artist) = if preview.reverse {
                                    (&t.artist, &t.title)
                                } else {
                                    (&t.title, &t.artist)
                                };
                                line(
                                    &mut cols[0],
                                    &t.path.file_name().unwrap_or_default().to_string_lossy(),
                                    colors.muted,
                                    13.,
                                );
                                line(&mut cols[1], title, colors.text, 14.);
                                line(&mut cols[2], artist, colors.text, 14.);
                            });
                        }
                    });
                if btn(ui, "Link all tracks", colors.green) {
                    let preview = self.preview.take().unwrap();
                    self.accept(preview);
                    self.panel = Panel::None;
                }
            }
            Panel::Eject(i, _) => {
                let track = self.views[i].track.as_ref().unwrap();
                ui.colored_label(colors.amber, format!("Deck {} is playing", letter(i)));
                ui.strong(&track.title);
                ui.label("Ejecting will cut this track off immediately and may cause dead air.");
                if btn(ui, "Stop and eject", colors.red) {
                    self.eject(i);
                    self.panel = Panel::None;
                }
            }
            Panel::Remove => {
                ui.label(format!("Remove {} links and their scheduled and queued entries? Original audio files stay on disk.",self.pending_remove.len()));
                if btn(ui, "Remove links", colors.red) {
                    let remove: HashSet<_> = self.pending_remove.drain(..).collect();
                    self.data.tracks.retain(|k, _| !remove.contains(k));
                    self.data.queue.retain(|k| !remove.contains(k));
                    self.data.events.retain(|e| !remove.contains(&e.track));
                    self.selected.clear();
                    self.selected_q.clear();
                    self.changed();
                    self.panel = Panel::None;
                }
            }
            Panel::Schedule => {
                ui.add(
                    TextEdit::singleline(&mut self.song_query)
                        .hint_text("Search title or artist")
                        .desired_width(460.),
                );
                let q = self.song_query.to_lowercase();
                let ids = self
                    .data
                    .tracks
                    .values()
                    .filter(|t| {
                        format!("{} {}", t.title, t.artist)
                            .to_lowercase()
                            .contains(&q)
                    })
                    .collect::<Vec<_>>();
                ScrollArea::vertical()
                    .id_salt("songs")
                    .max_height(175.)
                    .show_rows(ui, 26., ids.len(), |ui, range| {
                        for n in range {
                            let t = ids[n];
                            ui.add_sized(
                                [460., 26.],
                                SelectableLabel::new(
                                    self.event.track == t.id,
                                    format!("{}  •  {}", t.title, t.artist),
                                ),
                            )
                            .clicked()
                            .then(|| self.event.track = t.id.clone());
                        }
                    });
                if let Some(t) = self.data.tracks.get(&self.event.track) {
                    line(ui, &t.title, colors.green, 16.);
                }
                ComboBox::from_label("Repeat")
                    .selected_text(REPEATS[self.event.repeat])
                    .show_ui(ui, |ui| {
                        for (n, item) in REPEATS.iter().enumerate() {
                            ui.selectable_value(&mut self.event.repeat, n, *item);
                        }
                    });
                ui.horizontal(|ui| {
                    ui.label("Start date");
                    ui.add(TextEdit::singleline(&mut self.event.date).desired_width(116.));
                    ui.label("Local time");
                    ui.add(TextEdit::singleline(&mut self.event.time).desired_width(72.));
                });
                muted(ui,"YYYY-MM-DD and HH:MM (24-hour clock). The date sets the weekday or day of month.");
                let valid = self.data.tracks.contains_key(&self.event.track)
                    && chrono::NaiveDate::parse_from_str(&self.event.date, "%Y-%m-%d").is_ok()
                    && self.event.time.len() == 5
                    && chrono::NaiveTime::parse_from_str(&self.event.time, "%H:%M").is_ok();
                if ui.add_enabled(valid, Button::new("Save event")).clicked() {
                    if let Some(i) = self.event_index {
                        self.data.events[i] = self.event.clone()
                    } else {
                        self.data.events.push(self.event.clone())
                    }
                    self.data.settings.scheduler = true;
                    self.dirty = true;
                    self.panel = Panel::None;
                }
            }
            Panel::Restore => {
                let profile = self.restore.as_mut().unwrap();
                ui.label(format!(
                    "{} tracks, {} folders, {} queue entries, {} events.",
                    profile.tracks.len(),
                    profile.folders.len(),
                    profile.queue.len(),
                    profile.events.len()
                ));
                ui.label("This replaces the Station Pilot profile, including queue and history. Export a backup first. Only import a profile you trust.");
                let missing = &self.missing;
                ui.label(format!("{} missing files", missing.len()));
                if !missing.is_empty() && ui.button("Locate missing files in a folder").clicked() {
                    if let Some(path) = rfd::FileDialog::new().pick_folder() {
                        let mut profile = self.restore.take().unwrap();
                        let missing = self.missing.clone();
                        let tx = self.tx.clone();
                        self.panel = Panel::Settings;
                        self.status = "Locating missing audio…".into();
                        thread::spawn(move || {
                            let mut names = std::collections::HashMap::new();
                            for file in walkdir::WalkDir::new(&path)
                                .into_iter()
                                .flatten()
                                .filter(|f| f.file_type().is_file())
                            {
                                names
                                    .entry(file.file_name().to_os_string())
                                    .and_modify(|e| *e = None)
                                    .or_insert(Some(file.into_path()));
                            }
                            for k in missing {
                                let t = profile.tracks.get_mut(&k).unwrap();
                                if let Some(Some(p)) = t.path.file_name().and_then(|n| names.get(n))
                                {
                                    t.path = p.clone();
                                    t.root = Some(path.clone());
                                }
                            }
                            profile.folders.entry(path).or_insert_with(id);
                            let _ = tx.send(review(profile));
                        });
                        return;
                    }
                }
                ScrollArea::vertical()
                    .id_salt("restore-list")
                    .max_height(165.)
                    .show(ui, |ui| {
                        for t in profile.tracks.values().take(200) {
                            line(
                                ui,
                                &t.path.display().to_string(),
                                if missing.contains(&t.id) {
                                    colors.red
                                } else {
                                    colors.muted
                                },
                                13.,
                            );
                        }
                    });
                if ui
                    .add_enabled(
                        !self.views.iter().any(|v| v.playing),
                        Button::new("Replace Station Pilot profile"),
                    )
                    .clicked()
                {
                    self.data = self.restore.take().unwrap();
                    self.device = self.data.settings.device.clone();
                    self.data.settings.device = String::new();
                    self.output = audio::Output::open(self.mixer.clone(), "").ok();
                    for i in 0..2 {
                        self.mixer.lock().unwrap().decks[i].stop();
                        if let Some(old) = self.mixer.lock().unwrap().decks[i].source.take() {
                            old.cancel()
                        }
                        self.views[i] = View::empty();
                    }
                    self.selected.clear();
                    self.selected_q.clear();
                    self.folder = None;
                    self.category.clear();
                    self.changed();
                    self.panel = Panel::None;
                    self.note("Profile restored. Confirm output in Output settings.");
                }
            }
            Panel::Close => {
                ui.label("Quitting stops both decks and disconnects OBS.");
                ui.horizontal(|ui| {
                    if self.tray.is_some() && btn(ui, "Keep in tray", colors.green) {
                        self.hide(ctx)
                    }
                    if ui.button("Quit").clicked() {
                        self.quit(ctx)
                    }
                });
            }
            _ => (),
        }
    }
    fn dialog(&mut self, ctx: &Context) {
        let colors = palette(ctx);
        let panel = self.panel.clone();
        if panel == Panel::None {
            return;
        }
        // Auto advance can replace a deck while its warning is open.
        if let Panel::Eject(i, id) = &panel {
            let v = &self.views[*i];
            if !v.playing || !v.track.as_ref().is_some_and(|t| t.id == *id) {
                self.panel = Panel::None;
                return;
            }
        }
        let name = match panel {
            Panel::Settings => "Settings",
            Panel::Output => "Output settings",
            Panel::Processor => "Audio processor",
            Panel::Category => "Create category",
            Panel::Edit => "Edit track",
            Panel::Import => "Review audio import",
            Panel::Remove => "Remove tracks?",
            Panel::Eject(..) => "Eject playing track?",
            Panel::Schedule => "Scheduled insert",
            Panel::Restore => "Review profile import",
            Panel::Close => "Close Station Pilot?",
            Panel::None => return,
        };
        let result = Modal::new(Id::new(name))
            .frame(card(colors).inner_margin(18))
            .show(ctx, |ui| {
                ui.set_width(if panel == Panel::Import { 760. } else { 515. });
                ui.horizontal(|ui| {
                    if matches!(panel, Panel::Eject(..)) {
                        let (r, _) = ui.allocate_exact_size(vec2(24., 22.), Sense::hover());
                        ui.painter().add(Shape::convex_polygon(
                            vec![r.center_top(), r.right_bottom(), r.left_bottom()],
                            colors.amber,
                            Stroke::NONE,
                        ));
                        ui.painter().text(
                            r.center() + vec2(0., 3.),
                            Align2::CENTER_CENTER,
                            "!",
                            FontId::proportional(16.),
                            colors.on_accent,
                        );
                    }
                    ui.heading(name);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if small(ui, "×") {
                            self.panel = Panel::None;
                        }
                    });
                });
                ui.separator();
                ScrollArea::vertical()
                    .id_salt(name)
                    .max_height(ctx.screen_rect().height() - 155.)
                    .show(ui, |ui| {
                        self.dialog_body(ctx, ui, panel.clone());
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    let caption =
                        if matches!(panel, Panel::Processor | Panel::Output | Panel::Settings) {
                            "Done"
                        } else {
                            "Cancel"
                        };
                    if ui.button(caption).clicked()
                        && (panel != Panel::Output || self.apply_output(false))
                    {
                        self.panel = Panel::None
                    }
                    line(ui, &self.status, colors.muted, 13.);
                });
            });
        if result.should_close() {
            self.panel = Panel::None
        }
    }

    fn hide(&mut self, ctx: &Context) {
        self.panel = Panel::None;
        #[cfg(windows)]
        if !self
            .tray
            .as_mut()
            .is_some_and(crate::tray::Tray::start_timer)
        {
            self.note("Tray unavailable. Minimized to the taskbar instead.");
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            return;
        }
        #[cfg(target_os = "linux")]
        if crate::tray::wayland_only() {
            // Keep the UI live so a restore from the compositor's dock works.
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            return;
        }
        self.hidden = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }
    fn quit(&mut self, ctx: &Context) {
        self.quitting = true;
        self.save();
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    fn tray_events(&mut self, ctx: &Context) {
        use crate::tray::Action;
        if self.quitting {
            return;
        }
        let action = self.tray.as_ref().and_then(|tray| tray.take());
        if action == Some(Action::Quit) {
            self.quit(ctx);
            return;
        }
        let close = ctx.input(|i| i.viewport().close_requested());
        if self.activation.take() || action == Some(Action::Open) {
            if close {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            if self.panel == Panel::Close {
                self.panel = Panel::None;
            }
            self.hidden = false;
            #[cfg(windows)]
            if let Some(tray) = &mut self.tray {
                tray.stop_timer();
            }
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.request_repaint();
            return;
        }
        if close {
            match self.dock_status["closeAction"].as_str() {
                Some("tray") if self.tray.is_some() => {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    self.hide(ctx)
                }
                Some("quit") => self.quitting = true,
                _ => {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    self.panel = Panel::Close;
                }
            }
        }
    }
    fn drops(&mut self, ctx: &Context, pos: Pos2) {
        let colors = palette(ctx);
        let (now, external, files) = ctx.input(|i| {
            (
                i.time,
                !i.raw.hovered_files.is_empty() || !i.raw.dropped_files.is_empty(),
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>(),
            )
        });
        if self.dragging.is_none() && !external {
            self.queue_hover.reset();
            return;
        }
        let reorder = self
            .dragging
            .as_ref()
            .is_some_and(|(_, from)| !from.is_empty());
        let queue = self.queue_rect.contains(pos);
        let mut insert = None;
        if queue {
            if self
                .queue_hover
                .insertion_enabled(now, self.data.settings.queue_hold, reorder)
            {
                insert = self.over;
            } else {
                // A stationary drag must still reveal the target on time.
                ctx.request_repaint_after(Duration::from_millis(32));
            }
        } else {
            self.queue_hover.reset();
        }
        let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("drag")));
        let target = if let Some(i) = self.deck_rects.iter().position(|rect| rect.contains(pos)) {
            Target::Deck(i)
        } else if queue {
            if let Some((index, line)) = insert {
                p.rect_filled(line, 1., colors.green);
                p.circle_filled(line.left_center(), 4., colors.green);
                Target::Queue(index)
            } else {
                // Resolve the end when asynchronous file imports actually finish.
                Target::Queue(usize::MAX)
            }
        } else {
            Target::Library
        };
        if !files.is_empty() {
            self.queue_hover.reset();
            self.link(files, target);
            return;
        }
        if self.dragging.is_some() || queue {
            let label = match target {
                Target::Library => "Drag to a deck or queue".into(),
                Target::Deck(i) => format!("Cue deck {}", letter(i)),
                Target::Queue(index) if insert.is_some() => {
                    format!("Insert at position {}", index + 1)
                }
                Target::Queue(_) => "Add to end".into(),
            };
            let rect = Rect::from_min_size(pos + vec2(12., 16.), vec2(212., 30.));
            p.rect_filled(rect, 5., colors.green);
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                if let Some((ids, _)) = &self.dragging {
                    format!("{}   •   {label}", ids.len())
                } else {
                    label
                },
                FontId::proportional(14.),
                colors.on_accent,
            );
        }
        if self.dragging.is_some() {
            if ctx.input(|i| i.pointer.any_released()) {
                let (ids, from) = self.dragging.take().unwrap();
                self.queue_hover.reset();
                self.place(ids, from, target);
            } else if !ctx.input(|i| i.pointer.any_down()) {
                self.dragging = None;
                self.queue_hover.reset();
            }
        }
    }
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let colors = palette(ctx);
        self.dock.set_light_theme(ctx.theme() == Theme::Light);
        self.tray_events(ctx);
        self.tick(ctx);
        let busy = self.views.iter().any(|v| v.playing || v.angle.is_some());
        ctx.request_repaint_after(Duration::from_millis(if self.hidden {
            125
        } else if busy && self.data.settings.show_waveforms {
            16
        } else if busy {
            32
        } else {
            100
        }));
        if self.hidden {
            return;
        }
        let drag_pos = ctx.input(|i| {
            let last = i.pointer.latest_pos().unwrap_or(Pos2::ZERO);
            if !i.raw.hovered_files.is_empty() || !i.raw.dropped_files.is_empty() {
                if let (Some(screen), Some(inner)) = (drop_position(), i.viewport().inner_rect) {
                    let candidate = Pos2::ZERO
                        + (screen.to_vec2() / i.pixels_per_point() - inner.min.to_vec2());
                    if i.screen_rect().contains(candidate) {
                        return candidate;
                    }
                }
            }
            last
        });
        let prior = self.data.settings.clone();
        TopBottomPanel::bottom("status")
            .frame(Frame::new().inner_margin(8).fill(colors.base))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        muted(
                            ui,
                            if self.dock_status["enabled"] == true {
                                "OBS dock enabled"
                            } else {
                                "Local workstation"
                            },
                        );
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            line(
                                ui,
                                &self.status,
                                if self.output.is_none() {
                                    colors.red
                                } else {
                                    colors.muted
                                },
                                13.,
                            );
                        });
                    });
                });
            });
        CentralPanel::default()
            .frame(Frame::new().inner_margin(12).fill(colors.base))
            .show(ctx, |ui| {
                self.header(ui);
                ScrollArea::vertical()
                    .id_salt("studio")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.console(ui);
                        self.over = None;
                        let w = ui.available_width();
                        let h = ui.available_height().max(255.);
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(
                                vec2(w * 0.41 - 3., h),
                                Layout::top_down(Align::Min),
                                |ui| self.queue(ui, drag_pos),
                            );
                            ui.allocate_ui_with_layout(
                                vec2(w * 0.59 - 3., h),
                                Layout::top_down(Align::Min),
                                |ui| self.library(ui),
                            );
                        });
                    });
            });
        if self.panel == Panel::None {
            self.drops(ctx, drag_pos)
        } else {
            self.queue_hover.reset();
            self.dragging = None;
            self.dialog(ctx);
        }
        if self.toast_at.elapsed() < Duration::from_millis(3500)
            && self.panel == Panel::None
            && self.status != "Ready for playout"
        {
            Area::new(Id::new("feedback"))
                .anchor(Align2::RIGHT_BOTTOM, vec2(-18., -46.))
                .order(Order::Foreground)
                .show(ctx, |ui| {
                    card(colors).show(ui, |ui| {
                        ui.set_max_width(360.);
                        ui.horizontal_wrapped(|ui| {
                            if small(ui, "×") {
                                self.toast_at = std::time::Instant::now() - Duration::from_secs(5);
                            }
                            ui.label(&self.status);
                        });
                    });
                });
        }
        if self.donate {
            Area::new(Id::new("ko-fi"))
                .anchor(Align2::LEFT_BOTTOM, vec2(16., -40.))
                .show(ctx, |ui| {
                    card(colors).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            support(ui);
                            if small(ui, "×") {
                                self.donate = false
                            }
                        });
                    });
                });
        }
        if self.data.settings.theme != prior.theme {
            crate::theme::apply(ctx, self.data.settings.theme);
        }
        if self.data.settings != prior {
            self.dirty = true;
            self.sync = true;
        }
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save()
    }
}
fn review(p: Profile) -> Notice {
    let missing = p
        .tracks
        .values()
        .filter(|t| !t.path.is_file())
        .map(|t| t.id.clone())
        .collect();
    Notice::Restore(p, missing)
}
// An OS file drag may stop sending normal pointer moves while it owns the cursor.
fn drop_position() -> Option<Pos2> {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct Point {
            x: i32,
            y: i32,
        }
        #[link(name = "user32")]
        extern "system" {
            fn GetCursorPos(point: *mut Point) -> i32;
        }
        let mut p = Point { x: 0, y: 0 };
        // SAFETY: the pointer refers to a writable Win32 POINT for this call.
        if unsafe { GetCursorPos(&mut p) } != 0 {
            return Some(pos2(p.x as f32, p.y as f32));
        }
    }
    #[cfg(target_os = "linux")]
    return crate::tray::cursor();
    #[cfg(not(target_os = "linux"))]
    None
}
fn row_bg(colors: &Palette, p: &Painter, r: Rect, selected: bool, hover: bool) {
    p.rect_filled(
        r,
        4.,
        if selected {
            colors.selected
        } else if hover {
            colors.hover
        } else {
            colors.card
        },
    );
    p.line_segment(
        [r.left_bottom(), r.right_bottom()],
        Stroke::new(1.0_f32, colors.line),
    );
    p.rect_filled(
        Rect::from_center_size(r.left_center() + vec2(12., 0.), vec2(13., 13.)),
        3.,
        if selected {
            colors.green
        } else {
            colors.outline
        },
    );
}
fn row_text(colors: &Palette, p: &Painter, r: Rect, t: &Track, right: f32) {
    let p = p.with_clip_rect(Rect::from_min_max(r.min, r.max - vec2(right, 0.)));
    p.text(
        r.min + vec2(27., 3.),
        Align2::LEFT_TOP,
        &t.title,
        FontId::proportional(14.5),
        colors.text,
    );
    p.text(
        r.min + vec2(27., 22.),
        Align2::LEFT_TOP,
        &t.artist,
        FontId::proportional(12.5),
        colors.muted,
    );
}
