use crate::model::AppTheme;
use eframe::egui::{self, *};

pub struct Palette {
    pub base: Color32,
    pub card: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub green: Color32,
    pub amber: Color32,
    pub red: Color32,
    pub blue: Color32,
    pub on_accent: Color32,
    pub button: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub outline: Color32,
}

pub const DARK: Palette = Palette {
    base: Color32::from_rgb(14, 19, 23),
    card: Color32::from_rgb(23, 31, 36),
    line: Color32::from_rgb(54, 70, 78),
    text: Color32::from_rgb(235, 243, 245),
    muted: Color32::from_rgb(177, 197, 204),
    green: Color32::from_rgb(192, 237, 134),
    amber: Color32::from_rgb(255, 187, 119),
    red: Color32::from_rgb(255, 157, 143),
    blue: Color32::from_rgb(142, 192, 255),
    on_accent: Color32::from_rgb(14, 24, 24),
    button: Color32::from_rgb(35, 48, 55),
    hover: Color32::from_rgb(46, 62, 70),
    selected: Color32::from_rgb(36, 67, 60),
    outline: Color32::from_rgb(109, 134, 145),
};
const LIGHT: Palette = Palette {
    base: Color32::from_rgb(235, 241, 243),
    card: Color32::WHITE,
    line: Color32::from_rgb(199, 213, 218),
    text: Color32::from_rgb(17, 34, 41),
    muted: Color32::from_rgb(61, 83, 94),
    green: Color32::from_rgb(10, 98, 64),
    amber: Color32::from_rgb(144, 64, 7),
    red: Color32::from_rgb(162, 32, 41),
    blue: Color32::from_rgb(31, 81, 156),
    on_accent: Color32::WHITE,
    button: Color32::from_rgb(229, 237, 241),
    hover: Color32::from_rgb(215, 228, 234),
    selected: Color32::from_rgb(207, 235, 220),
    outline: Color32::from_rgb(94, 118, 129),
};

impl Palette {
    pub fn accent(&self, deck: usize) -> Color32 {
        [self.green, self.amber][deck]
    }
    fn visuals(&self, mode: Theme) -> Visuals {
        let mut v = match mode {
            Theme::Dark => Visuals::dark(),
            Theme::Light => Visuals::light(),
        };
        v.panel_fill = self.base;
        v.window_fill = self.card;
        v.window_stroke = Stroke::new(1.0_f32, self.line);
        v.override_text_color = Some(self.text);
        v.selection.bg_fill = self.selected;
        v.selection.stroke = Stroke::new(1.5_f32, self.green);
        v.extreme_bg_color = self.base;
        v.faint_bg_color = self.button;
        v.code_bg_color = self.button;
        v.warn_fg_color = self.amber;
        v.error_fg_color = self.red;
        v.hyperlink_color = self.blue;
        v.text_cursor.stroke.color = self.green;
        v.slider_trailing_fill = true;
        let w = &mut v.widgets;
        for (widget, fill, border) in [
            (&mut w.noninteractive, self.card, self.line),
            (&mut w.inactive, self.button, self.outline),
            (&mut w.hovered, self.hover, self.outline),
            (&mut w.active, self.selected, self.green),
            (&mut w.open, self.selected, self.green),
        ] {
            widget.fg_stroke.color = self.text;
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::new(1.0_f32, border);
        }
        v
    }
}

pub fn palette(ctx: &Context) -> &'static Palette {
    match ctx.theme() {
        Theme::Dark => &DARK,
        Theme::Light => &LIGHT,
    }
}

pub fn install(ctx: &Context, choice: AppTheme) {
    for (mode, colors) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(mode, |s| {
            s.visuals = colors.visuals(mode);
            s.spacing.interact_size = vec2(30., 29.);
            s.spacing.button_padding = vec2(9., 5.);
            s.spacing.item_spacing = vec2(6., 6.);
            s.spacing.slider_width = 140.;
            s.text_styles
                .insert(TextStyle::Body, FontId::proportional(14.));
            s.text_styles
                .insert(TextStyle::Button, FontId::proportional(14.));
        });
    }
    apply(ctx, choice);
}

pub fn apply(ctx: &Context, choice: AppTheme) {
    // set_visuals alone leaves egui free to switch styles on a system theme event.
    let (mode, frame) = match choice {
        AppTheme::Dark => (ThemePreference::Dark, egui::SystemTheme::Dark),
        AppTheme::Light => (ThemePreference::Light, egui::SystemTheme::Light),
        AppTheme::System => (ThemePreference::System, egui::SystemTheme::SystemDefault),
    };
    ctx.set_theme(mode);
    ctx.send_viewport_cmd(ViewportCommand::SetTheme(frame));
    ctx.request_repaint();
}

// winit does not supply system_theme on Linux. The GTK event loop owns the
// settings and updates egui's fallback even when a fixed theme is selected.
#[cfg(target_os = "linux")]
pub fn watch_linux(ctx: Context) {
    use gtk::gio;
    use gtk::prelude::*;
    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    let desktop = gio::SettingsSchemaSource::default()
        .and_then(|s| s.lookup("org.gnome.desktop.interface", true))
        .filter(|s| s.has_key("color-scheme"))
        .map(|s| gio::Settings::new_full(&s, None::<&gio::SettingsBackend>, None));
    let refresh = move |settings: &gtk::Settings, scheme: Option<&gio::Settings>| {
        let preference = scheme.map(|s| s.string("color-scheme"));
        let dark = match preference.as_deref() {
            Some("prefer-dark") => true,
            Some("prefer-light") => false,
            _ => {
                settings.is_gtk_application_prefer_dark_theme()
                    || settings.gtk_theme_name().is_some_and(|name| {
                        let name = name.to_ascii_lowercase();
                        name.contains("dark") || name.contains("inverse")
                    })
            }
        };
        ctx.options_mut(|o| o.fallback_theme = if dark { Theme::Dark } else { Theme::Light });
        ctx.request_repaint();
    };
    refresh(&settings, desktop.as_ref());
    let gtk_changed = {
        let scheme = desktop.clone();
        let refresh = refresh.clone();
        move |settings: &gtk::Settings| refresh(settings, scheme.as_ref())
    };
    settings.connect_gtk_theme_name_notify(gtk_changed.clone());
    settings.connect_gtk_application_prefer_dark_theme_notify(gtk_changed);
    if let Some(desktop) = desktop {
        let weak = settings.downgrade();
        desktop.connect_changed(Some("color-scheme"), move |scheme, _| {
            if let Some(settings) = weak.upgrade() {
                refresh(&settings, Some(scheme));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_switches_the_whole_palette_and_can_be_reselected() {
        let ctx = Context::default();
        install(&ctx, AppTheme::System);
        for os in [
            None,
            Some(Theme::Light),
            Some(Theme::Dark),
            Some(Theme::Light),
        ] {
            let _ = ctx.run(
                RawInput {
                    system_theme: os,
                    ..Default::default()
                },
                |ctx| {
                    let expected = os.unwrap_or(Theme::Dark);
                    let p = if expected == Theme::Light {
                        &LIGHT
                    } else {
                        &DARK
                    };
                    assert_eq!(ctx.theme(), expected);
                    assert_eq!(palette(ctx).base, p.base);
                    assert_eq!(ctx.style().visuals.text_color(), p.text);
                    assert_eq!(ctx.style().visuals.window_fill, p.card);
                },
            );
        }
        apply(&ctx, AppTheme::Dark);
        assert_eq!(ctx.theme(), Theme::Dark);
        apply(&ctx, AppTheme::System);
        assert_eq!(ctx.theme(), Theme::Light);
    }

    #[test]
    fn desktop_theme_changes_do_not_override_the_player() {
        let ctx = Context::default();
        install(&ctx, AppTheme::Dark);
        for (choice, expected) in [
            (AppTheme::Dark, Theme::Dark),
            (AppTheme::Light, Theme::Light),
            (AppTheme::Dark, Theme::Dark),
        ] {
            apply(&ctx, choice);
            for os in [Some(Theme::Light), None, Some(Theme::Dark)] {
                let input = RawInput {
                    system_theme: os,
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    assert_eq!(ctx.theme(), expected);
                    let v = &ctx.style().visuals;
                    assert_eq!(v.dark_mode, expected == Theme::Dark);
                    assert_eq!(v.text_color(), palette(ctx).text);
                    assert_eq!(v.window_fill, palette(ctx).card);
                });
            }
        }
    }

    fn luminance(color: Color32) -> f32 {
        let channel = |n: u8| {
            let s = n as f32 / 255.;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn readable(text: Color32, background: Color32) {
        let (a, b) = (luminance(text), luminance(background));
        let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
        assert!(
            ratio >= 4.5,
            "{text:?} over {background:?} has contrast {ratio}"
        );
    }

    #[test]
    fn content_selection_buttons_and_widget_states_have_contrast() {
        for (theme, p) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
            for bg in [p.base, p.card, p.hover, p.selected, p.button] {
                for ink in [p.text, p.muted, p.green, p.amber, p.red, p.blue] {
                    readable(ink, bg);
                }
            }
            for fill in [p.green, p.amber, p.red, p.blue] {
                readable(p.on_accent, fill);
            }
            let v = p.visuals(theme);
            let w = &v.widgets;
            for state in [
                &w.noninteractive,
                &w.inactive,
                &w.active,
                &w.hovered,
                &w.open,
            ] {
                readable(state.fg_stroke.color, state.bg_fill);
                readable(v.text_color(), state.weak_bg_fill);
            }
        }
    }
}
