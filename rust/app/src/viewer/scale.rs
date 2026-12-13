use super::hud::Canvas;
use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::time::Instant;

const METRES_PER_INCH: f64 = 0.0254;
const INK: [f32; 4] = [0.055, 0.073, 0.10, 1.0];
const GRID_FADE_SECONDS: f32 = 0.25;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum UnitSystem {
    #[default]
    Metric,
    Imperial,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct GridSpacing {
    pub minor: f32,
    pub major: f32,
    system: Option<UnitSystem>,
}

#[derive(Clone, Copy)]
pub(super) struct GridBlend {
    pub from: GridSpacing,
    pub to: GridSpacing,
    pub amount: f32,
}

impl GridBlend {
    pub fn dominant(self) -> GridSpacing {
        if self.amount < 0.5 {
            self.from
        } else {
            self.to
        }
    }

    pub fn moving(self) -> bool {
        self.from != self.to && self.amount < 1.0
    }

    fn label_opacity(self) -> f32 {
        (1.0 - 2.0 * self.amount).abs()
    }
}

struct GridTransition {
    from: GridSpacing,
    to: GridSpacing,
    started: Instant,
}

impl GridTransition {
    fn blend(&self, now: Instant) -> GridBlend {
        let t = (now.duration_since(self.started).as_secs_f32() / GRID_FADE_SECONDS).min(1.0);
        GridBlend {
            from: self.from,
            to: self.to,
            amount: if self.from == self.to {
                1.0
            } else {
                t * t * (3.0 - 2.0 * t)
            },
        }
    }
}

#[derive(Default)]
pub(super) struct GridMotion(Option<GridTransition>);

impl GridMotion {
    pub fn update(&mut self, target: Option<GridSpacing>, now: Instant) -> GridBlend {
        let Some(to) = target else {
            self.0 = None;
            let unused = GridSpacing {
                minor: 1.0,
                major: 1.0,
                system: None,
            };
            return GridBlend {
                from: unused,
                to: unused,
                amount: 1.0,
            };
        };
        let transition = self.0.get_or_insert(GridTransition {
            from: to,
            to,
            started: now,
        });
        if transition.to != to && !transition.blend(now).moving() {
            *transition = GridTransition {
                from: transition.to,
                to,
                started: now,
            };
        }
        transition.blend(now)
    }
}

pub(super) struct Scale {
    system: Option<UnitSystem>,
    metres_per_world: f64,
    pixels_per_unit: f64,
}

impl Scale {
    pub fn new(system: UnitSystem, metres_per_world: Option<f64>, pixels_per_world: f32) -> Self {
        let system = metres_per_world.map(|_| system);
        let metres_per_world = metres_per_world.unwrap_or(1.0);
        Self {
            system,
            metres_per_world,
            pixels_per_unit: f64::from(pixels_per_world)
                / units_per_world(metres_per_world, system),
        }
    }

    pub fn grid_spacing(&self) -> GridSpacing {
        let target = 64.0 / self.pixels_per_unit;
        let (major, minor) = match self.system {
            Some(UnitSystem::Imperial) if target < 0.5_f64.sqrt() => {
                let major = target.log2().round().exp2();
                (major, major / 4.0)
            }
            Some(UnitSystem::Imperial) if target < 2.0_f64.sqrt() => (1.0, 0.125),
            Some(UnitSystem::Imperial) if target < 12.0_f64.sqrt() => (2.0, 0.25),
            Some(UnitSystem::Imperial) if target < 72.0_f64.sqrt() => (6.0, 1.0),
            Some(UnitSystem::Imperial) if target < 12.0 => (12.0, 1.0),
            Some(UnitSystem::Imperial) => {
                let (feet, subdivision) = decimal_grid(target / 12.0);
                (
                    feet * 12.0,
                    if feet == 1.0 { 1.0 } else { subdivision * 12.0 },
                )
            }
            _ => decimal_grid(target),
        };
        let units = units_per_world(self.metres_per_world, self.system);
        GridSpacing {
            minor: (minor / units) as f32,
            major: (major / units) as f32,
            system: self.system,
        }
    }

    pub fn readout(&self, grid: Option<GridBlend>, orthographic: bool) -> Readout {
        let mut readout = Readout::default();
        if orthographic {
            let length = self.bar_length(108.0 / self.pixels_per_unit);
            readout.bar = Some((self.label(length), (length * self.pixels_per_unit) as f32));
        }
        if let Some(blend) = grid {
            let GridSpacing {
                minor,
                major,
                system,
            } = blend.dominant();
            let units = units_per_world(self.metres_per_world, system);
            let minor = f64::from(minor) * units;
            let major = f64::from(major) * units;
            let (factor, unit) = display_unit(system, minor);
            readout.grid = Some((
                format!(
                    "Grid {} · {} {unit}",
                    amount(major * factor, unit),
                    amount(minor * factor, unit),
                ),
                blend.label_opacity(),
            ));
        }
        readout
    }

    fn bar_length(&self, target: f64) -> f64 {
        match self.system {
            Some(UnitSystem::Imperial) if target < 1.0 => target.log2().floor().exp2(),
            Some(UnitSystem::Imperial) if target < 2.0 => 1.0,
            Some(UnitSystem::Imperial) if target < 6.0 => 2.0,
            Some(UnitSystem::Imperial) if target < 12.0 => 6.0,
            Some(UnitSystem::Imperial) => decimal_step(target / 12.0) * 12.0,
            _ => decimal_step(target),
        }
    }

    fn label(&self, value: f64) -> String {
        if self.system.is_none() && value == 1.0 {
            return "1 model unit".into();
        }
        let (factor, unit) = display_unit(self.system, value);
        format!("{} {unit}", amount(value * factor, unit))
    }
}

fn units_per_world(metres_per_world: f64, system: Option<UnitSystem>) -> f64 {
    match system {
        Some(UnitSystem::Imperial) => metres_per_world / METRES_PER_INCH,
        _ => metres_per_world,
    }
}

fn display_unit(system: Option<UnitSystem>, value: f64) -> (f64, &'static str) {
    let boundary = value * (1.0 + 1e-6);
    let feet = value / 12.0;
    match system {
        Some(UnitSystem::Metric) if boundary >= 1e3 => (0.001, "km"),
        Some(UnitSystem::Metric) if boundary >= 1.0 => (1.0, "m"),
        Some(UnitSystem::Metric) if boundary >= 0.01 => (100.0, "cm"),
        Some(UnitSystem::Metric) if boundary >= 0.001 => (1000.0, "mm"),
        Some(UnitSystem::Metric) if boundary >= 1e-6 => (1e6, "µm"),
        Some(UnitSystem::Metric) => (1e9, "nm"),
        Some(UnitSystem::Imperial) if boundary >= 12.0 && (feet - feet.round()).abs() < 1e-6 => {
            (1.0 / 12.0, "ft")
        }
        Some(UnitSystem::Imperial) => (1.0, "in"),
        None => (1.0, "model units"),
    }
}

fn decimal_grid(target: f64) -> (f64, f64) {
    let decade = 10.0_f64.powf(target.log10().floor());
    let ratio = target / decade;
    if ratio < 2.0_f64.sqrt() {
        (decade, decade * 0.1)
    } else if ratio < 10.0_f64.sqrt() {
        (decade * 2.0, decade * 0.5)
    } else if ratio < 50.0_f64.sqrt() {
        (decade * 5.0, decade)
    } else {
        (decade * 10.0, decade)
    }
}

fn amount(value: f64, unit: &str) -> String {
    if unit == "in" && value < 1.0 {
        for denominator in [2, 4, 8, 16, 32, 64, 128, 256] {
            let scaled = value * f64::from(denominator);
            let numerator = scaled.round();
            if numerator >= 1.0
                && numerator < f64::from(denominator)
                && (scaled - numerator).abs() < 1e-5
            {
                return format!("{numerator:.0}/{denominator}");
            }
        }
    }
    if value > 0.0 && value < 0.001 {
        format!("{value:.1e}")
    } else {
        format!("{value:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    }
}

fn decimal_step(target: f64) -> f64 {
    let decade = 10.0_f64.powf(target.log10().floor());
    if target < 2.0 * decade {
        decade
    } else if target < 5.0 * decade {
        2.0 * decade
    } else {
        5.0 * decade
    }
}

#[derive(Default)]
pub(super) struct Readout {
    bar: Option<(String, f32)>,
    grid: Option<(String, f32)>,
}

impl Readout {
    pub fn height(&self) -> f32 {
        match (&self.bar, &self.grid) {
            (Some(_), Some(_)) => 49.0,
            (Some(_), None) => 29.0,
            (None, Some(_)) => 18.0,
            (None, None) => 0.0,
        }
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>, corner: Vec2) {
        let right = corner.x;
        if let Some((label, width)) = &self.bar {
            let left = right - width;
            let y = corner.y - if self.grid.is_some() { 23.0 } else { 3.0 };
            canvas.text(right - canvas.text_width(label), y - 25.0, label, INK);
            canvas.line(Vec2::new(left, y), Vec2::new(right, y), 1.6, INK);
            for x in [left, right] {
                canvas.line(Vec2::new(x, y - 5.0), Vec2::new(x, y), 1.6, INK);
            }
        }
        if let Some((grid, alpha)) = &self.grid {
            let mut ink = INK;
            ink[3] *= alpha;
            canvas.text(right - canvas.text_width(grid), corner.y - 18.0, grid, ink);
        }
    }
}
