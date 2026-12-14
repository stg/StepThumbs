use super::{
    Grid, Preferences,
    hud::{BLUE, Canvas, MUTED, Rect, TEXT},
    load_layout_setting,
    objects::{Eye, Objects, Selection},
    save_layout_setting,
    scale::{Readout, UnitSystem},
};
use crate::common::config::{LightingPreset, MIN_AO_RADIUS, SurfaceFinish};
use glam::Vec2;
use std::{
    borrow::Cow,
    time::{Duration, Instant},
};

const ROW: f32 = 27.0;
const INSET: f32 = 14.0;
const TRACK_RADIUS: f32 = 12.5;
const MOTION: Duration = Duration::from_millis(190);
const LABEL_FADE_SECONDS: f32 = 0.15;
const SETTINGS_HEIGHT: f32 = 384.0;
const OBJECTS_CHROME: f32 = 74.0;
const FOOTER_DIVIDER: [f32; 4] = [0.22, 0.28, 0.36, 0.38];
const SETTINGS_OPEN_FILE: &str = "viewer-settings-open.json";
const OBJECTS_OPEN_FILE: &str = "viewer-objects-open.json";

#[derive(Clone, Copy)]
pub(super) enum Hit {
    Settings,
    Objects,
    Parameter(Control, Rect),
    Fold(usize),
    Eye(usize),
    Row(usize),
    Resize,
    Card,
}

#[derive(Clone, Copy)]
pub(super) enum Control {
    Grid,
    Units,
    Projection,
    Edges,
    Occlusion,
    Lighting,
    Surface,
}

#[derive(Clone, Copy, PartialEq)]
enum SliderLabel {
    Mode(&'static str),
    Pixels(f32),
}

impl SliderLabel {
    fn pixels(value: f32) -> Self {
        if value == 0.0 {
            Self::Mode("Off")
        } else {
            Self::Pixels(value)
        }
    }

    fn text(self) -> Cow<'static, str> {
        match self {
            Self::Mode(label) => Cow::Borrowed(label),
            Self::Pixels(value) => Cow::Owned(format!("{value} px")),
        }
    }
}

impl Control {
    const ALL: [Self; 7] = [
        Self::Grid,
        Self::Units,
        Self::Projection,
        Self::Edges,
        Self::Occlusion,
        Self::Lighting,
        Self::Surface,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Grid => "Grid",
            Self::Units => "Units",
            Self::Projection => "Projection",
            Self::Edges => "Edge width",
            Self::Occlusion => "Ambient occlusion radius",
            Self::Lighting => "Lighting",
            Self::Surface => "Surface",
        }
    }

    fn value(self, prefs: &Preferences) -> (f32, SliderLabel) {
        use SliderLabel::Mode;
        match self {
            Self::Grid => match prefs.grid {
                Grid::Off => (0.0, Mode("Off")),
                Grid::Xy => (1.0 / 3.0, Mode("XY")),
                Grid::Xz => (2.0 / 3.0, Mode("XZ")),
                Grid::Yz => (1.0, Mode("YZ")),
            },
            Self::Units => match prefs.units {
                UnitSystem::Metric => (0.0, Mode("Metric")),
                UnitSystem::Imperial => (1.0, Mode("Imperial")),
            },
            Self::Projection => (
                prefs.perspective as u8 as f32,
                Mode(if prefs.perspective {
                    "Perspective"
                } else {
                    "Orthographic"
                }),
            ),
            Self::Edges => (
                prefs.edge_width / 16.0,
                SliderLabel::pixels(prefs.edge_width),
            ),
            Self::Occlusion => (
                (prefs.ao_radius - MIN_AO_RADIUS + 1.0).max(0.0) / (101.0 - MIN_AO_RADIUS),
                SliderLabel::pixels(prefs.ao_radius.round()),
            ),
            Self::Lighting => match prefs.lighting {
                LightingPreset::Directional => (0.0, Mode("Directional")),
                LightingPreset::Softbox => (0.5, Mode("Softbox")),
                LightingPreset::Studio => (1.0, Mode("Studio")),
            },
            Self::Surface => match prefs.surface {
                SurfaceFinish::Gloss => (0.0, Mode("Gloss")),
                SurfaceFinish::Semi => (1.0 / 3.0, Mode("Semi")),
                SurfaceFinish::Satin => (2.0 / 3.0, Mode("Satin")),
                SurfaceFinish::Matte => (1.0, Mode("Matte")),
            },
        }
    }

    pub fn set(self, prefs: &mut Preferences, x: f32, track: Rect, click: bool) {
        let fraction =
            ((x - track.x - TRACK_RADIUS) / (track.w - 2.0 * TRACK_RADIUS)).clamp(0.0, 1.0);
        match self {
            Self::Grid => prefs.grid = Grid::ALL[(fraction * 3.0).round() as usize],
            Self::Units => {
                let imperial = if click {
                    prefs.units == UnitSystem::Metric
                } else {
                    fraction >= 0.5
                };
                prefs.units = if imperial {
                    UnitSystem::Imperial
                } else {
                    UnitSystem::Metric
                };
            }
            Self::Projection => {
                prefs.perspective = if click {
                    !prefs.perspective
                } else {
                    fraction >= 0.5
                }
            }
            Self::Edges => prefs.edge_width = (fraction * 64.0).round() / 4.0,
            Self::Occlusion => {
                let step = (fraction * (101.0 - MIN_AO_RADIUS)).round();
                prefs.ao_radius = if step == 0.0 {
                    0.0
                } else {
                    MIN_AO_RADIUS + step - 1.0
                };
            }
            Self::Lighting => {
                prefs.lighting = [
                    LightingPreset::Directional,
                    LightingPreset::Softbox,
                    LightingPreset::Studio,
                ][(fraction * 2.0).round() as usize]
            }
            Self::Surface => {
                prefs.surface = [
                    SurfaceFinish::Gloss,
                    SurfaceFinish::Semi,
                    SurfaceFinish::Satin,
                    SurfaceFinish::Matte,
                ][(fraction * 3.0).round() as usize]
            }
        }
    }

    pub fn save_change(self, initial: &Preferences, current: &mut Preferences) {
        if self.value(initial) == self.value(current) {
            return;
        }
        if let Self::Grid = self {
            current.set_grid(current.grid);
            current.save_grid();
            return;
        }
        let _ = Preferences::update(|saved| match self {
            Self::Grid => {}
            Self::Units => saved.units = current.units,
            Self::Projection => saved.perspective = current.perspective,
            Self::Edges => saved.edge_width = current.edge_width,
            Self::Occlusion => saved.ao_radius = current.ao_radius,
            Self::Lighting => saved.lighting = current.lighting,
            Self::Surface => saved.surface = current.surface,
        });
    }
}

struct Motion {
    open: bool,
    started: Instant,
    from: f32,
}

impl Motion {
    fn new(open: bool) -> Self {
        Self {
            open,
            started: Instant::now(),
            from: open as u8 as f32,
        }
    }

    fn amount(&self) -> f32 {
        let t = (self.started.elapsed().as_secs_f32() / MOTION.as_secs_f32()).min(1.0);
        let easing = 1.0 - (1.0 - t).powi(3);
        self.from + (self.open as u8 as f32 - self.from) * easing
    }

    fn set(&mut self, open: bool) {
        if self.open != open {
            self.from = self.amount();
            self.open = open;
            self.started = Instant::now();
        }
    }

    fn moving(&self) -> bool {
        self.started.elapsed() < MOTION && (self.from - self.open as u8 as f32).abs() > 0.001
    }
}

struct SliderMotion {
    thumb: f32,
    target: f32,
    label: SliderLabel,
    label_on_left: bool,
    fade: f32,
}

impl SliderMotion {
    fn new(fraction: f32, label: SliderLabel) -> Self {
        Self {
            thumb: fraction,
            target: fraction,
            label,
            label_on_left: fraction > 0.5,
            fade: 1.0,
        }
    }

    fn update(&mut self, fraction: f32, label: SliderLabel, elapsed: f32) -> bool {
        let settled = self.thumb == self.target && self.fade == 1.0;
        let elapsed = if settled {
            elapsed.min(1.0 / 60.0)
        } else {
            elapsed
        };
        self.target = fraction;
        let difference = fraction - self.thumb;
        if difference.abs() < 0.003 {
            self.thumb = fraction;
        } else {
            self.thumb += difference * (1.0 - (-elapsed * 14.0).exp());
        }
        let on_left = fraction > 0.5;
        if matches!(
            (self.label, label),
            (SliderLabel::Pixels(_), SliderLabel::Pixels(_))
        ) {
            self.label = label;
        }
        let mut step = elapsed / LABEL_FADE_SECONDS;
        if self.label != label || self.label_on_left != on_left {
            let remaining = self.fade - step;
            if remaining > 0.0 {
                self.fade = remaining;
                return true;
            }
            self.label = label;
            self.label_on_left = on_left;
            self.fade = 0.0;
            step = -remaining;
        }
        self.fade = (self.fade + step).min(1.0);
        self.thumb != fraction || self.fade < 1.0
    }

    fn draw_label(&self, canvas: &mut Canvas<'_>, track: Rect, thumb: f32) {
        let value = self.label.text();
        let width = canvas.text_width(&value);
        let (x, clearance) = if self.label_on_left {
            let x = thumb - 11.0 - width;
            (x, x - track.x - 6.0)
        } else {
            let x = thumb + 11.0;
            (x, track.x + track.w - 6.0 - x - width)
        };
        let fade = self.fade;
        let alpha = (fade * fade * (3.0 - 2.0 * fade)).min((clearance / 16.0).clamp(0.0, 1.0));
        if alpha > 0.0 {
            let mut color = TEXT;
            color[3] *= alpha;
            canvas.text(x, track.y + 3.0, &value, color);
        }
    }
}

pub(super) struct Panels {
    settings: Motion,
    objects: Motion,
    hits: Vec<(Rect, Hit)>,
    scroll: usize,
    page: usize,
    rows: usize,
    object_area: Option<Rect>,
    reveal: Option<usize>,
    sliders: Option<[SliderMotion; Control::ALL.len()]>,
    slider_frame: Instant,
    sliders_moving: bool,
}

impl Panels {
    pub fn new(width: f32, objects_width: f32) -> Self {
        let objects_open = load_layout_setting(OBJECTS_OPEN_FILE).unwrap_or(false);
        let settings_open = load_layout_setting(SETTINGS_OPEN_FILE).unwrap_or(false)
            && !(objects_open && width < objects_width + 300.0);
        Self {
            settings: Motion::new(settings_open),
            objects: Motion::new(objects_open),
            hits: Vec::new(),
            scroll: 0,
            page: 0,
            rows: 0,
            object_area: None,
            reveal: None,
            sliders: None,
            slider_frame: Instant::now(),
            sliders_moving: false,
        }
    }

    pub fn hit(&self, cursor: Vec2) -> Option<Hit> {
        self.hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(cursor))
            .map(|(_, hit)| *hit)
    }

    pub fn toggle(&mut self, from_settings: bool, width: f32, objects_width: f32) {
        let (panel, other, file) = if from_settings {
            (&mut self.settings, &mut self.objects, SETTINGS_OPEN_FILE)
        } else {
            (&mut self.objects, &mut self.settings, OBJECTS_OPEN_FILE)
        };
        panel.set(!panel.open);
        save_layout_setting(file, panel.open);
        if panel.open && other.open && width < objects_width + 300.0 {
            other.set(false);
        }
    }

    pub fn reveal(&mut self, row: usize) {
        self.reveal = Some(row);
    }

    pub fn reset_objects_scroll(&mut self) {
        self.scroll = 0;
        self.reveal = None;
    }

    pub fn scroll(&mut self, at: Vec2, amount: i32) -> bool {
        if self.object_area.is_none_or(|r| !r.contains(at)) {
            return false;
        }
        self.scroll = self
            .scroll
            .saturating_add_signed(amount as isize)
            .min(self.rows.saturating_sub(self.page));
        self.reveal = None;
        true
    }

    pub fn moving(&self) -> bool {
        self.settings.moving() || self.objects.moving() || self.sliders_moving
    }

    pub fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        size: Vec2,
        cursor: Vec2,
        preferences: &Preferences,
        objects: &Objects,
        loading: Option<&str>,
        readout: &Readout,
    ) {
        if self.settings.open && self.objects.open && size.x < preferences.objects_width + 300.0 {
            self.settings.set(false);
        }
        self.hits.clear();
        self.object_area = None;
        self.sliders_moving = false;
        readout.draw(canvas, size - Vec2::splat(INSET));
        let settings_icon = Rect::new(INSET, INSET, 40.0, 40.0);
        let objects_icon = Rect::new(size.x - INSET - 40.0, INSET, 40.0, 40.0);
        icon(canvas, settings_icon, cursor, self.settings.open, true);
        icon(canvas, objects_icon, cursor, objects.has_selection, false);
        self.hits.push((settings_icon, Hit::Settings));
        self.hits.push((objects_icon, Hit::Objects));
        if let Some(message) = loading {
            let width = canvas
                .text_width(message)
                .min(size.x - 2.0 * INSET - 32.0)
                .max(0.0);
            let label = canvas.ellipsis(message, width.max(5.0));
            let card = Rect::new(
                (size.x - width) * 0.5 - 16.0,
                size.y * 0.48,
                width + 32.0,
                40.0,
            );
            canvas.card(card);
            canvas.text(card.x + 16.0, card.y + 11.0, &label, TEXT);
        }
        let left = self.settings.amount();
        if left > 0.001 {
            let card = Rect::new(INSET, 67.0 + (left - 1.0) * 9.0, 254.0, SETTINGS_HEIGHT);
            canvas.opacity = left;
            self.rendering(canvas, card, cursor, preferences);
        }
        let right = self.objects.amount();
        if right > 0.001 {
            let width = preferences
                .objects_width
                .min((size.x - 2.0 * INSET).max(140.0));
            let rows: Vec<_> = objects.rows().collect();
            let bottom = if readout.height() > 0.0 {
                readout.height() + 8.0
            } else {
                0.0
            };
            let height = (OBJECTS_CHROME + ROW * rows.len() as f32)
                .min((size.y - 67.0 - INSET - bottom).max(OBJECTS_CHROME));
            let card = Rect::new(
                size.x - INSET - width,
                67.0 + (right - 1.0) * 9.0,
                width,
                height,
            );
            canvas.opacity = right;
            self.instances(canvas, card, cursor, objects, &rows);
        }
        canvas.opacity = 1.0;
    }

    fn rendering(
        &mut self,
        canvas: &mut Canvas<'_>,
        card: Rect,
        cursor: Vec2,
        prefs: &Preferences,
    ) {
        canvas.card(card);
        canvas.text(card.x + 17.0, card.y + 13.0, "Rendering", TEXT);
        self.hits.push((card, Hit::Card));
        let elapsed = self.slider_frame.elapsed().as_secs_f32();
        self.slider_frame = Instant::now();
        let sliders = self.sliders.get_or_insert_with(|| {
            Control::ALL.map(|control| {
                let (fraction, value) = control.value(prefs);
                SliderMotion::new(fraction, value)
            })
        });
        for (i, (control, slider)) in Control::ALL.into_iter().zip(sliders).enumerate() {
            let y = card.y + 42.0 + i.saturating_sub(1) as f32 * 45.0;
            let split = matches!(control, Control::Grid | Control::Units);
            let width = if split {
                (card.w - 40.0) * 0.5
            } else {
                card.w - 32.0
            };
            let x = card.x
                + 16.0
                + if matches!(control, Control::Units) {
                    width + 8.0
                } else {
                    0.0
                };
            let track = Rect::new(x, y + 19.0, width, 2.0 * TRACK_RADIUS);
            canvas.text(x + 1.0, y, control.label(), MUTED);
            canvas.rect(
                track,
                TRACK_RADIUS,
                if track.contains(cursor) {
                    [0.087, 0.116, 0.153, 1.0]
                } else {
                    [0.052, 0.067, 0.09, 1.0]
                },
            );
            let (fraction, value) = control.value(prefs);
            self.sliders_moving |= slider.update(fraction, value, elapsed);
            let x = track.x + TRACK_RADIUS + slider.thumb * (track.w - 2.0 * TRACK_RADIUS);
            canvas.circle(Vec2::new(x, track.center().y), 7.0, BLUE);
            slider.draw_label(canvas, track, x);
            self.hits.push((track, Hit::Parameter(control, track)));
        }
        canvas.rect(
            Rect::new(card.x + 17.0, card.y + 317.0, card.w - 34.0, 1.0),
            0.0,
            FOOTER_DIVIDER,
        );
        for (i, hint) in [
            "F Reset · G Grid · P Projection",
            "H Hide · S Show/Solo · Esc Clear",
            "Select: Ctrl Branch · Shift Toggle",
        ]
        .into_iter()
        .enumerate()
        {
            canvas.text(card.x + 17.0, card.y + 323.0 + i as f32 * 17.0, hint, MUTED);
        }
    }

    fn instances(
        &mut self,
        canvas: &mut Canvas<'_>,
        card: Rect,
        cursor: Vec2,
        objects: &Objects,
        rows: &[usize],
    ) {
        let visible_height = (card.h - OBJECTS_CHROME).max(0.0);
        self.page = (visible_height / ROW).floor() as usize;
        self.rows = rows.len();
        self.object_area = Some(card);
        if let Some(index) = self.reveal.take().and_then(|row| objects.display_row(row)) {
            if index < self.scroll {
                self.scroll = index;
            } else if index >= self.scroll + self.page && self.page > 0 {
                self.scroll = index + 1 - self.page;
            }
        }
        self.scroll = self.scroll.min(rows.len().saturating_sub(self.page));
        canvas.card(card);
        self.hits.push((card, Hit::Card));
        canvas.text(card.x + 17.0, card.y + 13.0, "Objects", TEXT);
        let edge = Rect::new(card.x - 5.0, card.y + 12.0, 10.0, card.h - 24.0);
        if edge.contains(cursor) {
            canvas.rect(
                Rect::new(card.x - 1.0, card.y + 13.0, 2.0, card.h - 26.0),
                1.0,
                BLUE,
            );
        }
        self.hits.push((edge, Hit::Resize));
        for (line, &row) in rows.iter().skip(self.scroll).take(self.page).enumerate() {
            let node = &objects.nodes[row];
            let cell = Rect::new(
                card.x + 8.0,
                card.y + 41.0 + line as f32 * ROW,
                card.w - 16.0,
                ROW - 1.0,
            );
            let selection = node.selection();
            if selection != Selection::None || cell.contains(cursor) {
                canvas.rect(
                    cell,
                    6.0,
                    match selection {
                        Selection::Full => [0.0, 0.095, 0.31, 0.86],
                        Selection::Partial => [0.0, 0.064, 0.16, 0.60],
                        Selection::None => [0.13, 0.19, 0.27, 0.44],
                    },
                );
            }
            if selection != Selection::None {
                let marker = Rect::new(cell.x + 1.0, cell.y + 5.0, 2.2, cell.h - 10.0);
                let mut color = BLUE;
                if selection == Selection::Partial {
                    color[3] = 0.6;
                }
                canvas.rect(marker, 1.0, color);
            }
            let indent = (node.depth as f32 * 9.0).min(card.w * 0.18);
            let fold = Rect::new(cell.x + 4.0 + indent, cell.y, 22.0, cell.h);
            let eye = Rect::new(cell.x + cell.w - 28.0, cell.y, 26.0, cell.h);
            let label_x = fold.x + 22.0;
            let id = node.number.to_string();
            let id_width = canvas.text_width(&id);
            let room = eye.x - 6.0 - label_x - id_width;
            if room > 8.0 {
                let name = canvas.ellipsis(&node.name, room - 4.0);
                let y = cell.y + 4.0;
                canvas.text(label_x, y, &name, TEXT);
                let x = if name == node.name {
                    label_x + canvas.text_width(&name) + 4.0
                } else {
                    eye.x - 6.0 - id_width
                };
                canvas.text(x, y, &id, MUTED);
            }
            self.hits.push((cell, Hit::Row(row)));
            if node.branch(row) {
                let c = fold.center();
                let accent = if selection != Selection::None {
                    BLUE
                } else {
                    MUTED
                };
                let (a, b, d) = if node.folded {
                    (
                        Vec2::new(-2.0, -4.0),
                        Vec2::new(2.0, 0.0),
                        Vec2::new(-2.0, 4.0),
                    )
                } else {
                    (
                        Vec2::new(-4.0, -1.0),
                        Vec2::new(0.0, 3.0),
                        Vec2::new(4.0, -1.0),
                    )
                };
                canvas.line(c + a, c + b, 1.4, accent);
                canvas.line(c + b, c + d, 1.4, accent);
                self.hits.push((fold, Hit::Fold(row)));
            }
            eye_icon(canvas, eye.center(), node.eye());
            self.hits.push((eye, Hit::Eye(row)));
        }
        if rows.len() > self.page && self.page > 0 {
            let height = visible_height * self.page as f32 / rows.len() as f32;
            let y = card.y + 41.0 + visible_height * self.scroll as f32 / rows.len() as f32;
            canvas.rect(Rect::new(card.x + card.w - 4.0, y, 2.0, height), 1.0, MUTED);
        }
        canvas.rect(
            Rect::new(card.x + 17.0, card.y + card.h - 27.0, card.w - 34.0, 1.0),
            0.0,
            FOOTER_DIVIDER,
        );
        canvas.text(
            card.x + 17.0,
            card.y + card.h - 24.0,
            "Shift+Eye Solo  Ctrl+Eye Find",
            MUTED,
        );
    }
}

fn eye_icon(canvas: &mut Canvas<'_>, c: Vec2, eye: Eye) {
    let color = if eye == Eye::Hidden { MUTED } else { TEXT };
    for (a, b) in [
        (Vec2::new(-6.0, 0.0), Vec2::new(-2.4, -3.2)),
        (Vec2::new(-2.4, -3.2), Vec2::new(2.4, -3.2)),
        (Vec2::new(2.4, -3.2), Vec2::new(6.0, 0.0)),
        (Vec2::new(6.0, 0.0), Vec2::new(2.4, 3.2)),
        (Vec2::new(2.4, 3.2), Vec2::new(-2.4, 3.2)),
        (Vec2::new(-2.4, 3.2), Vec2::new(-6.0, 0.0)),
    ] {
        canvas.line(c + a, c + b, 1.1, color);
    }
    match eye {
        Eye::Visible => canvas.circle(c, 1.8, color),
        Eye::Hidden => canvas.line(
            c + Vec2::new(-5.0, 5.0),
            c + Vec2::new(5.0, -5.0),
            1.3,
            color,
        ),
        Eye::Mixed => canvas.line(c - Vec2::X * 2.0, c + Vec2::X * 2.0, 1.2, color),
    }
}

fn icon(canvas: &mut Canvas<'_>, rect: Rect, cursor: Vec2, active: bool, gear: bool) {
    canvas.rect(
        rect,
        12.0,
        if active {
            BLUE
        } else if rect.contains(cursor) {
            [0.05, 0.071, 0.106, 0.94]
        } else {
            [0.02, 0.029, 0.047, 0.86]
        },
    );
    let c = rect.center();
    if gear {
        for i in 0..8 {
            let a = i as f32 * std::f32::consts::FRAC_PI_4;
            let d = Vec2::new(a.cos(), a.sin());
            canvas.line(c + d * 6.0, c + d * 8.7, 2.5, TEXT);
        }
        canvas.circle(c, 7.1, TEXT);
        canvas.circle(
            c,
            3.2,
            if active {
                BLUE
            } else {
                [0.03, 0.039, 0.056, 1.0]
            },
        );
    } else {
        for y in [-5.0, 0.0, 5.0] {
            canvas.circle(c + Vec2::new(-6.0, y), 1.2, TEXT);
            canvas.line(c + Vec2::new(-2.0, y), c + Vec2::new(7.0, y), 1.6, TEXT);
        }
    }
}
