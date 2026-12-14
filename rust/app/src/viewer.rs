#![allow(unsafe_op_in_unsafe_fn)]

mod compositor;
mod hud;
mod objects;
mod panels;
mod scale;

use crate::{Config, common, common::config::MIN_AO_RADIUS};
use anyhow::{Context, Result};
use compositor::{Compositor, GridView};
use glam::{Mat3, Mat4, Vec2, Vec3};
use hud::Hud;
use look::{
    camera::PreparedCamera,
    config::{CameraKind, MaterialMode, UpAxis},
    import_control::ImportControl,
    renderer::{ViewInstances, WgpuRenderer, wgpu},
    scene::{Bounds, CompiledScene, compile_scene_for_render_with_units},
    timing::Timings,
};
use objects::Objects;
use panels::{Hit, Panels};
use scale::{GridMotion, Scale, UnitSystem};
use serde::{Deserialize, Serialize};
use std::{
    num::NonZeroIsize,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{
        BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST,
        MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
            SetProcessDpiAwarenessContext,
        },
        Input::KeyboardAndMouse::{
            GetKeyState, IsWindowEnabled, ReleaseCapture, SetCapture, VK_CONTROL,
        },
        Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP},
        WindowsAndMessaging::*,
    },
};

const MODEL_READY: u32 = WM_APP + 1;
const OPEN_MODEL: u32 = WM_APP + 2;
const SHIFT: usize = 0x0004;
const CONTROL: usize = 0x0008;
const CAMERA_FOV: f32 = 34.0_f32.to_radians();
const MIN_WINDOW_SIZE: [f32; 2] = [340.0, 495.0];
const WINDOW_SIZE_FILE: &str = "viewer-window-size.json";

fn load_layout_setting<T: serde::de::DeserializeOwned>(file: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(common::data_dir().join(file)).ok()?).ok()
}

fn save_layout_setting(file: &str, value: impl Serialize) {
    if let Ok(bytes) = serde_json::to_vec(&value) {
        let _ = common::cache::atomic_write(&common::data_dir().join(file), &bytes);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Grid {
    Off,
    Xy,
    Xz,
    Yz,
}

impl Grid {
    const ALL: [Self; 4] = [Self::Off, Self::Xy, Self::Xz, Self::Yz];

    fn deserialize_preference<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum SavedGrid {
            Plane(Grid),
            Enabled(bool),
        }
        Ok(match SavedGrid::deserialize(deserializer)? {
            SavedGrid::Plane(plane) => plane,
            SavedGrid::Enabled(true) => Self::Xy,
            SavedGrid::Enabled(false) => Self::Off,
        })
    }

    fn plane_axis(self) -> f32 {
        // The renderer maps the model's Z-up coordinates to Y-up.
        match self {
            Self::Off => 0.0,
            Self::Xy => 2.0,
            Self::Xz => 3.0,
            Self::Yz => 1.0,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    #[serde(deserialize_with = "Grid::deserialize_preference")]
    grid: Grid,
    last_grid: Grid,
    units: UnitSystem,
    perspective: bool,
    edge_width: f32,
    ao_radius: f32,
    lighting: common::config::LightingPreset,
    surface: common::config::SurfaceFinish,
    objects_width: f32,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            grid: Grid::Xy,
            last_grid: Grid::Xy,
            units: UnitSystem::Metric,
            perspective: false,
            edge_width: 2.5,
            ao_radius: 25.0,
            lighting: common::config::LightingPreset::Softbox,
            surface: common::config::SurfaceFinish::Semi,
            objects_width: 304.0,
        }
    }
}

impl Preferences {
    fn path() -> PathBuf {
        common::data_dir().join("viewer.json")
    }

    fn load() -> Self {
        Self::load_from(&Self::path())
    }

    fn load_from(path: &Path) -> Self {
        let mut settings: Self = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if settings.grid != Grid::Off {
            settings.last_grid = settings.grid;
        } else if settings.last_grid == Grid::Off {
            settings.last_grid = Grid::Xy;
        }
        settings.edge_width = settings.edge_width.clamp(0.0, 16.0);
        settings.ao_radius = if settings.ao_radius > 0.0 {
            settings.ao_radius.clamp(MIN_AO_RADIUS, 100.0)
        } else {
            0.0
        };
        settings.objects_width = settings.objects_width.clamp(196.0, 640.0);
        settings
    }

    fn set_grid(&mut self, grid: Grid) {
        self.grid = grid;
        if grid != Grid::Off {
            self.last_grid = grid;
        }
    }

    fn save_grid(&self) {
        let _ = Self::update(|settings| {
            settings.grid = self.grid;
            settings.last_grid = self.last_grid;
        });
    }

    fn update(change: impl FnOnce(&mut Self)) -> Result<()> {
        Self::update_at(&Self::path(), change)
    }

    fn update_at(path: &Path, change: impl FnOnce(&mut Self)) -> Result<()> {
        std::fs::create_dir_all(path.parent().unwrap())?;
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut settings = Self::load_from(path);
        change(&mut settings);
        common::cache::atomic_write(path, &serde_json::to_vec_pretty(&settings)?)
    }

    fn apply(&self, config: &Config) -> Config {
        let mut config = config.clone();
        config.transparent = true;
        config.background = "#ffffff".into();
        config.edges = self.edge_width > 0.0;
        config.edge_width = self.edge_width;
        config.ambient_occlusion = self.ao_radius > 0.0;
        config.ao_radius = self.ao_radius.max(MIN_AO_RADIUS);
        config.lighting_preset = self.lighting;
        config.surface = self.surface;
        config
    }
}

struct Camera {
    angle: Vec2,
    zoom: f32,
    pivot_offset: Vec3,
    focus_radius: Option<f32>,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            angle: Vec2::new(
                std::f32::consts::FRAC_PI_4,
                (1.0_f32 / 3.0_f32.sqrt()).asin(),
            ),
            zoom: 1.0,
            pivot_offset: Vec3::ZERO,
            focus_radius: None,
        }
    }
}

impl Camera {
    fn axes(&self) -> (Vec3, Vec3, Vec3) {
        let (az_sin, az_cos) = self.angle.x.sin_cos();
        let (el_sin, el_cos) = self.angle.y.sin_cos();
        let right = Vec3::new(az_cos, 0.0, -az_sin);
        let up = Vec3::new(-el_sin * az_sin, el_cos, -el_sin * az_cos);
        let back = Vec3::new(az_sin * el_cos, el_sin, az_cos * el_cos);
        (right, up, back)
    }

    fn half_height(&self, radius: f32, size: [u32; 2]) -> f32 {
        let aspect = size[0] as f32 / size[1] as f32;
        let radius = self.focus_radius.unwrap_or(radius);
        radius * 1.14 / (self.zoom * aspect.min(1.0))
    }

    fn focus(&mut self, scene_center: Vec3, target: &Bounds) {
        if target.is_empty() {
            return;
        }
        self.pivot_offset = target.center() - scene_center;
        self.focus_radius = Some(target.size().length().max(0.00001) * 0.5);
        self.zoom = 1.0;
    }

    fn pan(&mut self, delta: Vec2, radius: f32, size: [u32; 2]) {
        let (right, up, _) = self.axes();
        let units_per_pixel = 2.0 * self.half_height(radius, size) / size[1] as f32;
        self.pivot_offset += (up * delta.y - right * delta.x) * units_per_pixel;
    }

    fn zoom_at(&mut self, cursor: Vec2, scroll: f32, radius: f32, size: [u32; 2]) {
        let previous = self.half_height(radius, size);
        self.zoom = (self.zoom * 1.16_f32.powf(scroll / 120.0)).clamp(0.04, 80.0);
        let shift = (previous - self.half_height(radius, size)) * 2.0 / size[1] as f32;
        let from_center = cursor - 0.5 * Vec2::new(size[0] as f32, size[1] as f32);
        let (right, up, _) = self.axes();
        self.pivot_offset += (right * from_center.x - up * from_center.y) * shift;
    }

    fn frame(
        &self,
        center: Vec3,
        radius: f32,
        size: [u32; 2],
        perspective: bool,
    ) -> PreparedCamera {
        let aspect = size[0] as f32 / size[1] as f32;
        let half_y = self.half_height(radius, size);
        let (_, up, direction) = self.axes();
        let pivot = center + self.pivot_offset;
        let center_offset = self.pivot_offset.dot(direction);
        let distance = if perspective {
            half_y / (CAMERA_FOV * 0.5).tan()
        } else {
            (radius * 1.5 - center_offset).max(radius * 3.5)
        };
        let position = pivot + direction * distance;
        let center_depth = distance + center_offset;
        let near_floor = if perspective {
            self.focus_radius.unwrap_or(radius).min(radius)
        } else {
            radius
        } * 0.0005;
        let near = (center_depth - radius * 1.25).max(near_floor);
        let far = (center_depth + radius * 2.0).max(near + radius * 2.0);
        let (kind, projection) = if perspective {
            (
                CameraKind::Perspective,
                Mat4::perspective_rh(CAMERA_FOV, aspect, near, far),
            )
        } else {
            let half_x = half_y * aspect;
            (
                CameraKind::Orthographic,
                Mat4::orthographic_rh(-half_x, half_x, -half_y, half_y, near, far),
            )
        };
        PreparedCamera {
            id: "viewer".into(),
            kind,
            view_projection: projection * Mat4::look_at_rh(position, pivot, up),
            position: position.to_array(),
            target: pivot.to_array(),
            up: up.to_array(),
            radius,
        }
    }
}

struct Gpu {
    surface: wgpu::Surface<'static>,
    configuration: wgpu::SurfaceConfiguration,
    renderer: WgpuRenderer,
    compositor: Compositor,
    hud: Hud,
}

impl Gpu {
    unsafe fn new(hwnd: HWND, size: [u32; 2]) -> Result<Self> {
        let window = wgpu::rwh::Win32WindowHandle::new(
            NonZeroIsize::new(hwnd as isize).context("invalid viewer window")?,
        );
        let (renderer, surface, configuration) = WgpuRenderer::for_window(
            wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(wgpu::rwh::RawDisplayHandle::Windows(
                    wgpu::rwh::WindowsDisplayHandle::new(),
                )),
                raw_window_handle: wgpu::rwh::RawWindowHandle::Win32(window),
            },
            size,
        )?;
        let compositor = Compositor::new(renderer.device(), renderer.queue(), configuration.format);
        let hud = Hud::new(
            renderer.device(),
            renderer.queue(),
            configuration.format,
            dpi(hwnd),
        )?;
        Ok(Self {
            surface,
            configuration,
            renderer,
            compositor,
            hud,
        })
    }

    fn resize(&mut self, size: [u32; 2]) {
        if [self.configuration.width, self.configuration.height] != size {
            self.configuration.width = size[0];
            self.configuration.height = size[1];
            self.surface
                .configure(self.renderer.device(), &self.configuration);
        }
    }
}

struct Drag {
    start: Vec2,
    last: Vec2,
    pan: bool,
    hit: Option<Hit>,
    moved: bool,
    initial_preferences: Preferences,
}

type ImportResult = Result<(PathBuf, CompiledScene, Option<f64>), String>;

struct ImportRequest {
    path: PathBuf,
    control: ImportControl,
    reply: mpsc::Sender<ImportResult>,
}

struct ModelLoader {
    requests: mpsc::Sender<ImportRequest>,
    incoming: mpsc::Receiver<ImportResult>,
    control: ImportControl,
    timeout: Duration,
}

impl ModelLoader {
    fn new(hwnd: HWND, config: &Config) -> Self {
        let (requests, jobs) = mpsc::channel::<ImportRequest>();
        let hwnd = hwnd as isize;
        let colours = if config.source_colours {
            MaterialMode::Source
        } else {
            MaterialMode::Technical
        };
        // A superseded kernel call can finish at its own checkpoint. Keep one importer active.
        std::thread::spawn(move || {
            while let Ok(job) = jobs.recv() {
                let job = jobs.try_iter().last().unwrap_or(job);
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<_> {
                        job.control.check()?;
                        let path = std::fs::canonicalize(&job.path)?;
                        let (scene, unit) = compile_scene_for_render_with_units(
                            &path,
                            UpAxis::Z,
                            colours,
                            [1.0, 1.0, 1.0, -1.0],
                            &mut Timings::default(),
                            &job.control,
                        )?;
                        Ok((path, scene, unit))
                    }))
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Model import panicked")))
                    .map_err(|error| common::brief_error(&error));
                if job.reply.send(result).is_ok() {
                    unsafe { PostMessageW(hwnd as HWND, MODEL_READY, 0, 0) };
                }
            }
        });
        Self {
            requests,
            incoming: mpsc::channel().1,
            control: ImportControl::default(),
            timeout: Duration::from_secs(config.import_timeout_seconds),
        }
    }

    fn request(&mut self, path: PathBuf) -> Result<()> {
        self.control.cancel();
        self.control = ImportControl::with_timeout(self.timeout);
        let (reply, incoming) = mpsc::channel();
        self.incoming = incoming;
        self.requests
            .send(ImportRequest {
                path,
                control: self.control.clone(),
                reply,
            })
            .map_err(|_| anyhow::anyhow!("Model importer exited"))
    }
}

impl Drop for ModelLoader {
    fn drop(&mut self) {
        self.control.cancel();
    }
}

struct Viewer {
    path: Option<PathBuf>,
    config: Config,
    preferences: Preferences,
    camera: Camera,
    gpu: Gpu,
    scene: Option<CompiledScene>,
    loader: ModelLoader,
    declared_unit: Option<f64>,
    loading: Option<String>,
    drag: Option<Drag>,
    panels: Panels,
    grid_motion: GridMotion,
    objects: Objects,
    pointer: Vec2,
    pick: Option<([u32; 2], usize)>,
    resize_start: Option<[f32; 2]>,
}

impl Viewer {
    fn load(&mut self, hwnd: HWND, path: PathBuf) {
        let name = title(Some(&path));
        let (caption, message) = match self.loader.request(path) {
            Ok(()) => (format!("{name} — Loading"), "Loading model…".into()),
            Err(error) => (title(self.path.as_deref()), common::brief_error(&error)),
        };
        self.loading = Some(message);
        unsafe {
            SetWindowTextW(hwnd, common::wide(caption).as_ptr());
            InvalidateRect(hwnd, null(), 0);
        }
    }

    fn draw(&mut self, size: [u32; 2]) -> Result<bool> {
        if size.contains(&0) {
            return Ok(false);
        }
        let gpu = &mut self.gpu;
        gpu.resize(size);
        let image = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(image)
            | wgpu::CurrentSurfaceTexture::Suboptimal(image) => image,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(false);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                gpu.surface
                    .configure(gpu.renderer.device(), &gpu.configuration);
                return Ok(true);
            }
            _ => anyhow::bail!("The viewer surface is unavailable"),
        };
        let view = image.texture.create_view(&Default::default());
        let scale = gpu.hud.scale();
        let viewport = Vec2::new(size[0] as f32, size[1] as f32) / scale;
        let (center, radius) = model_bounds(self.scene.as_ref());
        let frame = self
            .camera
            .frame(center, radius, size, self.preferences.perspective);
        let grid = if self.scene.is_some() {
            self.preferences.grid
        } else {
            Grid::Off
        };
        let half_height = self.camera.half_height(radius, size);
        let scene_scale = Scale::new(
            self.preferences.units,
            self.declared_unit,
            viewport.y / (2.0 * half_height),
        );
        let (right, up, back) = self.camera.axes();
        let span = if self.preferences.perspective {
            (CAMERA_FOV * 0.5).tan()
        } else {
            half_height
        };
        let grid_view = GridView {
            eye: Vec3::from_array(frame.position),
            forward: -back,
            horizontal: right * span * (size[0] as f32 / size[1] as f32),
            vertical: up * span,
            perspective: self.preferences.perspective,
        };
        let grid_enabled = grid != Grid::Off;
        let grid_blend = self.grid_motion.update(
            grid_enabled.then(|| scene_scale.grid_spacing()),
            Instant::now(),
        );
        let readout = scene_scale.readout(
            grid_enabled.then_some(grid_blend),
            self.scene.is_some() && !self.preferences.perspective,
        );
        let mut canvas = gpu.hud.canvas();
        self.panels.draw(
            &mut canvas,
            viewport,
            self.pointer / scale,
            &self.preferences,
            &self.objects,
            self.loading.as_deref().or_else(|| {
                self.scene
                    .is_none()
                    .then_some("Drop a file here, double-click, or press Ctrl+O")
            }),
            &readout,
        );
        let vertices = canvas.vertices;
        gpu.compositor.update(
            gpu.renderer.queue(),
            size,
            &grid_view,
            center,
            radius,
            grid,
            grid_blend,
        );
        let pick = self.pick.take();
        if let (Some(scene), Some(path)) = (&self.scene, &self.path) {
            let cfg = self.preferences.apply(&self.config);
            let (options, mut lighting) = crate::look_parameters(&cfg, path, size)?;
            if cfg.lighting_preset == common::config::LightingPreset::Directional {
                let initial =
                    Camera::default().frame(center, radius, size, self.preferences.perspective);
                lighting.direction = (camera_axes(&frame)
                    * camera_axes(&initial).transpose()
                    * Vec3::from_array(lighting.direction))
                .to_array();
            }
            let compositor = &gpu.compositor;
            let hud = &mut gpu.hud;
            let picked = gpu.renderer.render_to_window(
                scene,
                &frame,
                &options,
                &lighting,
                ViewInstances {
                    visible: &self.objects.visible,
                    selected: &self.objects.marked,
                    pick: pick.map(|(position, _)| position),
                },
                &mut |device, queue, encoder, model, selected| {
                    compositor.draw(device, encoder, &view, Some(model), selected);
                    hud.draw(device, queue, encoder, &view, size, &vertices);
                },
            )?;
            if let Some((_, keys)) = pick
                && let Some(row) = self
                    .objects
                    .pick(picked, keys & SHIFT != 0, keys & CONTROL == 0)
            {
                self.panels.reveal(row);
            }
        } else {
            let device = gpu.renderer.device();
            let mut encoder = device.create_command_encoder(&Default::default());
            gpu.compositor.draw(device, &mut encoder, &view, None, None);
            gpu.hud.draw(
                device,
                gpu.renderer.queue(),
                &mut encoder,
                &view,
                size,
                &vertices,
            );
            gpu.renderer.queue().submit([encoder.finish()]);
        }
        gpu.renderer.queue().present(image);
        Ok(pick.is_some() || self.panels.moving() || grid_blend.moving())
    }

    fn update_font(&mut self, scale: f32) -> Result<()> {
        self.gpu.hud.update_font(
            self.gpu.renderer.device(),
            self.gpu.renderer.queue(),
            scale,
            self.objects.nodes.iter().flat_map(|node| node.name.chars()),
        )
    }

    fn press(&mut self, position: Vec2, pan: bool) {
        self.pointer = position;
        self.drag = Some(Drag {
            start: position,
            last: position,
            pan,
            hit: (!pan)
                .then(|| self.panels.hit(position / self.gpu.hud.scale()))
                .flatten(),
            moved: false,
            initial_preferences: self.preferences.clone(),
        });
    }

    fn motion(&mut self, position: Vec2, size: [u32; 2]) -> bool {
        let scale = self.gpu.hud.scale();
        let hover = self.panels.hit(self.pointer / scale).is_some()
            || self.panels.hit(position / scale).is_some();
        self.pointer = position;
        let Some(drag) = &mut self.drag else {
            return hover;
        };
        if !drag.moved && drag.start.distance(position) < 3.0 * scale {
            return hover;
        }
        drag.moved = true;
        let delta = position - drag.last;
        drag.last = position;
        match drag.hit {
            Some(Hit::Parameter(control, track)) => {
                control.set(&mut self.preferences, position.x / scale, track, false)
            }
            Some(Hit::Resize) => {
                self.preferences.objects_width =
                    (size[0] as f32 / scale - position.x / scale - 14.0).clamp(196.0, 640.0);
            }
            Some(_) => {}
            None if drag.pan => {
                let (_, radius) = model_bounds(self.scene.as_ref());
                if !size.contains(&0) {
                    self.camera.pan(delta, radius, size);
                }
            }
            None => {
                self.camera.angle += delta * Vec2::new(-0.006, 0.006);
                self.camera.angle.y = self.camera.angle.y.clamp(-1.55, 1.55);
            }
        }
        true
    }

    fn release(&mut self, position: Vec2, width: f32, keys: usize) {
        let Some(drag) = self.drag.take() else { return };
        let scale = self.gpu.hud.scale();
        let shift = keys & SHIFT != 0;
        match drag.hit {
            Some(Hit::Parameter(control, track)) => {
                control.set(
                    &mut self.preferences,
                    position.x / scale,
                    track,
                    !drag.moved,
                );
                control.save_change(&drag.initial_preferences, &mut self.preferences);
            }
            Some(Hit::Resize)
                if drag.initial_preferences.objects_width != self.preferences.objects_width =>
            {
                let _ = Preferences::update(|saved| {
                    saved.objects_width = self.preferences.objects_width
                });
            }
            _ if drag.moved || drag.pan => {}
            Some(Hit::Settings) => {
                self.panels
                    .toggle(true, width / scale, self.preferences.objects_width)
            }
            Some(Hit::Objects) => {
                self.panels
                    .toggle(false, width / scale, self.preferences.objects_width)
            }
            Some(Hit::Fold(i)) => self.objects.nodes[i].folded = !self.objects.nodes[i].folded,
            Some(Hit::Eye(i)) if !shift && keys & CONTROL != 0 => {
                if let Some(scene) = &self.scene {
                    self.camera
                        .focus(scene.bounds.center(), &self.objects.bounds(scene, i));
                }
            }
            Some(Hit::Eye(i)) => self.objects.toggle_eye(i, shift),
            Some(Hit::Row(i)) => self.objects.select(Some(i), shift),
            Some(Hit::Card) => self.objects.select(None, false),
            Some(Hit::Resize) => {}
            None => {
                self.pick = Some((
                    [position.x.max(0.0) as u32, position.y.max(0.0) as u32],
                    keys,
                ))
            }
        }
    }
}

fn model_bounds(scene: Option<&CompiledScene>) -> (Vec3, f32) {
    scene.map_or((Vec3::ZERO, 1.0), |scene| {
        let min = Vec3::from_array(scene.bounds.min);
        let max = Vec3::from_array(scene.bounds.max);
        ((min + max) * 0.5, (max - min).length().max(0.00001) * 0.5)
    })
}

fn point(value: LPARAM) -> Vec2 {
    Vec2::new(value as i16 as f32, (value >> 16) as i16 as f32)
}

fn camera_axes(camera: &PreparedCamera) -> Mat3 {
    let forward = (Vec3::from_array(camera.position) - Vec3::from_array(camera.target)).normalize();
    let right = Vec3::from_array(camera.up).cross(forward).normalize();
    Mat3::from_cols(right, forward.cross(right), forward)
}

unsafe fn dropped_model(drop: HDROP) -> Option<PathBuf> {
    let count = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
    let path = (0..count).find_map(|index| {
        let length = DragQueryFileW(drop, index, null_mut(), 0);
        if length == 0 {
            return None;
        }
        let mut name = vec![0; length as usize + 1];
        let copied = DragQueryFileW(drop, index, name.as_mut_ptr(), name.len() as u32);
        let path = PathBuf::from(std::ffi::OsString::from_wide(name.get(..copied as usize)?));
        let supported = path.extension().is_some_and(|extension| {
            common::hooks::EXTENSIONS
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(&supported[1..]))
        });
        supported.then_some(path)
    });
    DragFinish(drop);
    path
}

unsafe fn client_size(hwnd: HWND) -> [u32; 2] {
    let mut rect: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rect);
    [rect.right.max(0) as u32, rect.bottom.max(0) as u32]
}

unsafe fn dpi(hwnd: HWND) -> f32 {
    GetDpiForWindow(hwnd).max(1) as f32 / 96.0
}

unsafe fn normal_window_size(hwnd: HWND) -> Option<[f32; 2]> {
    let mut rect: RECT = std::mem::zeroed();
    if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 || GetWindowRect(hwnd, &mut rect) == 0 {
        return None;
    }
    let scale = dpi(hwnd);
    Some([
        (rect.right - rect.left) as f32 / scale,
        (rect.bottom - rect.top) as f32 / scale,
    ])
}

unsafe fn restore_window_size(hwnd: HWND) {
    let Some(size) = load_layout_setting::<[f32; 2]>(WINDOW_SIZE_FILE)
        .filter(|size| size.iter().all(|value| value.is_finite() && *value > 0.0))
    else {
        return;
    };
    let mut monitor: MONITORINFO = std::mem::zeroed();
    monitor.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let mut rect: RECT = std::mem::zeroed();
    if GetMonitorInfoW(
        MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
        &mut monitor,
    ) == 0
        || GetWindowRect(hwnd, &mut rect) == 0
    {
        return;
    }
    let area = monitor.rcWork;
    let available = [area.right - area.left, area.bottom - area.top];
    let scale = dpi(hwnd);
    let [width, height] = std::array::from_fn(|axis| {
        let minimum = (MIN_WINDOW_SIZE[axis] * scale).round() as i32;
        ((size[axis] * scale).round() as i32).clamp(minimum.min(available[axis]), available[axis])
    });
    SetWindowPos(
        hwnd,
        null_mut(),
        rect.left.clamp(area.left, area.right - width),
        rect.top.clamp(area.top, area.bottom - height),
        width,
        height,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == OPEN_MODEL {
        if IsWindowEnabled(hwnd) != 0 {
            match crate::ui::pick(hwnd, false, "Open 3D model") {
                Ok(Some(path)) => {
                    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Viewer;
                    if let Some(viewer) = ptr.as_mut() {
                        viewer.load(hwnd, path);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    MessageBoxW(
                        hwnd,
                        common::wide(common::brief_error(&error)).as_ptr(),
                        common::wide("Open 3D model").as_ptr(),
                        MB_ICONERROR,
                    );
                }
            }
        }
        return 0;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Viewer;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let viewer = &mut *ptr;
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut paint: PAINTSTRUCT = std::mem::zeroed();
            BeginPaint(hwnd, &mut paint);
            let result = viewer.draw(client_size(hwnd));
            EndPaint(hwnd, &paint);
            if let Ok(true) = result {
                InvalidateRect(hwnd, null(), 0);
            } else if let Err(error) = result {
                let message = common::wide(common::brief_error(&error));
                MessageBoxW(
                    hwnd,
                    message.as_ptr(),
                    common::wide("StepThumbs Viewer").as_ptr(),
                    MB_ICONERROR,
                );
                PostQuitMessage(1);
            }
            0
        }
        WM_DROPFILES => {
            if let Some(path) = dropped_model(wp as HDROP) {
                viewer.load(hwnd, path);
            }
            0
        }
        MODEL_READY => {
            match viewer.loader.incoming.try_recv() {
                Ok(Ok((path, scene, declared_unit))) => {
                    let mesh = path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("stl"));
                    viewer.path = Some(path);
                    viewer.objects = Objects::from_scene(&scene, mesh);
                    viewer.scene = Some(scene);
                    viewer.declared_unit = declared_unit;
                    viewer.loading = None;
                    viewer.camera = Camera::default();
                    viewer.grid_motion = GridMotion::default();
                    viewer.pick = None;
                    viewer.panels.reset_objects_scroll();
                    let _ = viewer.update_font(dpi(hwnd));
                    SetWindowTextW(hwnd, common::wide(title(viewer.path.as_deref())).as_ptr());
                }
                Ok(Err(error)) => {
                    let caption = if viewer.scene.is_some() {
                        title(viewer.path.as_deref())
                    } else {
                        format!("StepThumbs Viewer — {error}")
                    };
                    viewer.loading = Some(error);
                    SetWindowTextW(hwnd, common::wide(caption).as_ptr());
                }
                Err(_) => {}
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_SIZE => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_SIZING => {
            if viewer.resize_start.is_none() {
                viewer.resize_start = normal_window_size(hwnd);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_EXITSIZEMOVE => {
            if let Some(start) = viewer.resize_start.take()
                && let Some(size) = normal_window_size(hwnd)
                && size != start
            {
                save_layout_setting(WINDOW_SIZE_FILE, size);
            }
            0
        }
        WM_DPICHANGED => {
            let _ = viewer.update_font((wp as u32 & 0xffff).max(1) as f32 / 96.0);
            let rect = &*(lp as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_GETMINMAXINFO => {
            let size = &mut *(lp as *mut MINMAXINFO);
            let scale = dpi(hwnd);
            size.ptMinTrackSize.x = (MIN_WINDOW_SIZE[0] * scale).round() as i32;
            size.ptMinTrackSize.y = (MIN_WINDOW_SIZE[1] * scale).round() as i32;
            0
        }
        WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN => {
            viewer.press(point(lp), msg != WM_LBUTTONDOWN);
            SetCapture(hwnd);
            0
        }
        WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
            viewer.release(point(lp), client_size(hwnd)[0] as f32, wp);
            InvalidateRect(hwnd, null(), 0);
            ReleaseCapture();
            0
        }
        WM_CAPTURECHANGED => {
            viewer.drag = None;
            0
        }
        WM_LBUTTONDBLCLK => {
            let hit = viewer.panels.hit(point(lp) / viewer.gpu.hud.scale());
            if matches!(hit, Some(Hit::Resize)) {
                if viewer.preferences.objects_width != 304.0 {
                    viewer.preferences.objects_width = 304.0;
                    let _ = Preferences::update(|saved| saved.objects_width = 304.0);
                }
                InvalidateRect(hwnd, null(), 0);
            } else if viewer.scene.is_none() && hit.is_none() {
                PostMessageW(hwnd, OPEN_MODEL, 0, 0);
            } else {
                viewer.press(point(lp), false);
                SetCapture(hwnd);
            }
            0
        }
        WM_MOUSEMOVE => {
            if viewer.motion(point(lp), client_size(hwnd)) {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let scroll = (wp >> 16) as i16 as f32;
            let screen = point(lp);
            let mut cursor = POINT {
                x: screen.x as i32,
                y: screen.y as i32,
            };
            windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut cursor);
            let pixel = Vec2::new(cursor.x as f32, cursor.y as f32);
            let cursor = pixel / viewer.gpu.hud.scale();
            let size = client_size(hwnd);
            if !viewer
                .panels
                .scroll(cursor, (-scroll / 40.0).round() as i32)
                && viewer.panels.hit(cursor).is_none()
                && !size.contains(&0)
            {
                let (_, radius) = model_bounds(viewer.scene.as_ref());
                viewer.camera.zoom_at(pixel, scroll, radius, size);
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_KEYDOWN => {
            match wp as u8 {
                b'O' if GetKeyState(VK_CONTROL as i32) < 0 => {
                    if lp & (1 << 30) == 0 {
                        PostMessageW(hwnd, OPEN_MODEL, 0, 0);
                    }
                }
                b'F' => viewer.camera = Camera::default(),
                b'G' if lp & (1 << 30) == 0 => {
                    let grid = if viewer.preferences.grid == Grid::Off {
                        viewer.preferences.last_grid
                    } else {
                        Grid::Off
                    };
                    viewer.preferences.set_grid(grid);
                    viewer.preferences.save_grid();
                }
                b'P' => {
                    viewer.preferences.perspective = !viewer.preferences.perspective;
                    let _ = Preferences::update(|saved| {
                        saved.perspective = viewer.preferences.perspective
                    });
                }
                b'H' => viewer.objects.hide_selection(),
                b'S' => viewer.objects.show_all_or_solo(),
                27 => viewer.objects.select(None, false),
                _ => return DefWindowProcW(hwnd, msg, wp, lp),
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_CLOSE => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_frames_a_small_part_without_changing_view_direction() {
        let mut camera = Camera {
            angle: Vec2::new(0.7, 0.3),
            zoom: 0.5,
            ..Camera::default()
        };
        let angle = camera.angle;
        let target = Bounds::from_positions(&[[2.0, -3.0, 4.0], [2.01, -2.99, 4.01]]);
        let model_center = Vec3::new(12.0, 13.0, 14.0);
        camera.focus(model_center, &target);
        assert_eq!(camera.angle, angle);
        assert_eq!(camera.zoom, 1.0);
        for perspective in [false, true] {
            let frame = camera.frame(model_center, 1000.0, [900, 600], perspective);
            assert!(Vec3::from_array(frame.target).abs_diff_eq(target.center(), 0.00001));
            let clip = frame.view_projection * target.center().extend(1.0);
            let ndc = clip.truncate() / clip.w;
            assert!(ndc.x.abs() < 0.01 && ndc.y.abs() < 0.01);
            assert!((0.0..=1.0).contains(&ndc.z));
        }
    }

    #[test]
    fn viewer_preferences_update_only_the_edited_field() -> Result<()> {
        let directory =
            std::env::temp_dir().join(format!("StepThumbs-preferences-{}", std::process::id()));
        std::fs::create_dir(&directory)?;
        let file = directory.join("viewer.json");
        let result = (|| -> Result<()> {
            std::fs::write(&file, br#"{"grid":"yz"}"#)?;
            let first_window = Preferences::load_from(&file);
            let second_window = Preferences::load_from(&file);
            anyhow::ensure!(first_window.last_grid == Grid::Yz);
            Preferences::update_at(&file, |saved| saved.set_grid(Grid::Off))?;
            Preferences::update_at(&file, |saved| {
                saved.perspective = !second_window.perspective
            })?;
            let saved = Preferences::load_from(&file);
            anyhow::ensure!(
                saved.perspective && saved.grid == Grid::Off && saved.last_grid == Grid::Yz
            );
            Ok(())
        })();
        for path in [&file, &file.with_extension("lock")] {
            if path.exists() {
                std::fs::remove_file(path)?;
            }
        }
        std::fs::remove_dir(directory)?;
        result
    }
}

fn title(path: Option<&Path>) -> String {
    path.map_or_else(
        || "StepThumbs Viewer".into(),
        |path| {
            format!(
                "{} — StepThumbs Viewer",
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
            )
        },
    )
}

pub fn run(path: Option<PathBuf>) -> Result<()> {
    let config = Config::load()?;
    let preferences = Preferences::load();
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        let class = common::wide("StepThumbsViewer");
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(window),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(instance, 1usize as *const u16),
            ..std::mem::zeroed()
        };
        anyhow::ensure!(RegisterClassW(&wc) != 0, "could not register viewer window");
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            common::wide(title(path.as_deref())).as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1100,
            740,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        anyhow::ensure!(!hwnd.is_null(), "could not create viewer window");
        restore_window_size(hwnd);
        let size = client_size(hwnd);
        let gpu = match Gpu::new(hwnd, size) {
            Ok(gpu) => gpu,
            Err(error) => {
                MessageBoxW(
                    hwnd,
                    common::wide(common::brief_error(&error)).as_ptr(),
                    common::wide("StepThumbs Viewer").as_ptr(),
                    MB_ICONERROR,
                );
                DestroyWindow(hwnd);
                return Err(error);
            }
        };
        let loader = ModelLoader::new(hwnd, &config);
        let panels = Panels::new(size[0] as f32 / dpi(hwnd), preferences.objects_width);
        let mut viewer = Box::new(Viewer {
            path: None,
            config,
            preferences,
            gpu,
            loader,
            camera: Camera::default(),
            scene: None,
            declared_unit: None,
            drag: None,
            pointer: Vec2::splat(-1.0),
            pick: None,
            resize_start: None,
            loading: None,
            panels,
            grid_motion: GridMotion::default(),
            objects: Objects::default(),
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *viewer as *mut Viewer) as isize);
        DragAcceptFiles(hwnd, 1);
        if let Some(path) = path {
            viewer.load(hwnd, path);
        }
        ShowWindow(hwnd, SW_SHOWNORMAL);
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        drop(viewer);
        DestroyWindow(hwnd);
    }
    Ok(())
}
