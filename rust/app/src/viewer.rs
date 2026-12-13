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
    scene::{CompiledScene, compile_scene_for_render_with_units},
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
    Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
            SetProcessDpiAwarenessContext,
        },
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
        Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP},
        WindowsAndMessaging::*,
    },
};

const MODEL_READY: u32 = WM_APP + 1;
const SHIFT: usize = 0x0004;
const CONTROL: usize = 0x0008;
const CAMERA_FOV: f32 = 34.0_f32.to_radians();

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
        let mut settings: Self = std::fs::read(Self::path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        settings.edge_width = settings.edge_width.clamp(0.0, 16.0);
        settings.ao_radius = if settings.ao_radius > 0.0 {
            settings.ao_radius.clamp(MIN_AO_RADIUS, 100.0)
        } else {
            0.0
        };
        settings.objects_width = settings.objects_width.clamp(196.0, 640.0);
        settings
    }

    fn save(&self) -> Result<()> {
        common::cache::atomic_write(&Self::path(), &serde_json::to_vec_pretty(self)?)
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
        radius * 1.14 / (self.zoom * aspect.min(1.0))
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
        let near = (center_depth - radius * 1.25).max(radius * 0.0005);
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
    path: PathBuf,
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
}

impl Viewer {
    fn load(&mut self, hwnd: HWND, path: PathBuf) {
        let name = title(&path);
        let (caption, message) = match self.loader.request(path) {
            Ok(()) => (format!("{name} — Loading"), "Loading model…".into()),
            Err(error) => (title(&self.path), common::brief_error(&error)),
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
            self.loading.as_deref(),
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
        if let Some(scene) = &self.scene {
            let cfg = self.preferences.apply(&self.config);
            let (options, mut lighting) = crate::look_parameters(&cfg, &self.path, size)?;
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
                let _ = self.preferences.save();
            }
            Some(Hit::Resize) if drag.moved => {
                let _ = self.preferences.save();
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

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
                    viewer.path = path;
                    viewer.objects = Objects::from_scene(&scene, mesh);
                    viewer.scene = Some(scene);
                    viewer.declared_unit = declared_unit;
                    viewer.loading = None;
                    viewer.camera = Camera::default();
                    viewer.grid_motion = GridMotion::default();
                    viewer.pick = None;
                    viewer.panels.reset_objects_scroll();
                    let _ = viewer.update_font(dpi(hwnd));
                    SetWindowTextW(hwnd, common::wide(title(&viewer.path)).as_ptr());
                }
                Ok(Err(error)) => {
                    let caption = if viewer.scene.is_some() {
                        title(&viewer.path)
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
            size.ptMinTrackSize.x = (340.0 * scale) as i32;
            size.ptMinTrackSize.y = (495.0 * scale) as i32;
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
            if matches!(
                viewer.panels.hit(point(lp) / viewer.gpu.hud.scale()),
                Some(Hit::Resize)
            ) {
                viewer.preferences.objects_width = 304.0;
                let _ = viewer.preferences.save();
                InvalidateRect(hwnd, null(), 0);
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
                b'F' => viewer.camera = Camera::default(),
                b'G' => {
                    viewer.preferences.grid = if viewer.preferences.grid == Grid::Off {
                        Grid::Xy
                    } else {
                        Grid::Off
                    };
                    let _ = viewer.preferences.save();
                }
                b'P' => {
                    viewer.preferences.perspective = !viewer.preferences.perspective;
                    let _ = viewer.preferences.save();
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

fn title(path: &Path) -> String {
    format!(
        "{} — StepThumbs Viewer",
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
    )
}

pub fn run(path: PathBuf) -> Result<()> {
    let path = std::fs::canonicalize(path)?;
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
            common::wide(format!("{} — Loading", title(&path))).as_ptr(),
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
        let gpu = match Gpu::new(hwnd, client_size(hwnd)) {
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
        let mut viewer = Box::new(Viewer {
            path: path.clone(),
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
            loading: None,
            panels: Panels::default(),
            grid_motion: GridMotion::default(),
            objects: Objects::default(),
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *viewer as *mut Viewer) as isize);
        DragAcceptFiles(hwnd, 1);
        viewer.load(hwnd, path);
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
