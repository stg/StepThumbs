use super::*;
use common::config::{LightingPreset, SurfaceFinish};
use windows_sys::Win32::System::SystemServices::SS_ENDELLIPSIS;
use windows_sys::Win32::UI::Controls::*;

const LIGHTING_OPTIONS: [(LightingPreset, &str); 3] = [
    (LightingPreset::Directional, "Directional"),
    (LightingPreset::Softbox, "Softbox"),
    (LightingPreset::Studio, "Studio"),
];
const SURFACE_OPTIONS: [(SurfaceFinish, &str); 4] = [
    (SurfaceFinish::Gloss, "Gloss"),
    (SurfaceFinish::Semi, "Semi"),
    (SurfaceFinish::Satin, "Satin"),
    (SurfaceFinish::Matte, "Matte"),
];

pub(super) struct SettingsInputs {
    paths: [Vec<String>; 2],
    values: [String; 3],
    startup: bool,
}

impl SettingsInputs {
    pub(super) unsafe fn read(s: &Controls) -> Self {
        Self {
            paths: [list_values(s.roots), list_values(s.exclude)],
            values: [get(s.limit), get(s.workers), get(s.max_file)],
            startup: check(s.startup),
        }
    }

    pub(super) fn differs_from(&self, saved: &Self) -> bool {
        self.paths != saved.paths
            || self.startup != saved.startup
            || self
                .values
                .iter()
                .zip(&saved.values)
                .any(|(value, saved)| !same_number::<u64>(value, saved))
    }

    pub(super) unsafe fn restore(&self, s: &Controls) {
        for (i, (list, values)) in [s.roots, s.exclude]
            .into_iter()
            .zip(&self.paths)
            .enumerate()
        {
            if list_values(list) != *values {
                SendMessageW(list, LB_RESETCONTENT, 0, 0);
                for value in values {
                    SendMessageW(list, LB_ADDSTRING, 0, common::wide(value).as_ptr() as isize);
                }
                list_extent(list);
                EnableWindow(s.remove_paths[i], 0);
            }
        }
        for (field, value) in [s.limit, s.workers, s.max_file]
            .into_iter()
            .zip(&self.values)
        {
            if get(field) != *value {
                settext(field, value);
            }
        }
        checked(s.startup, self.startup);
    }
}

fn same_number<T: std::str::FromStr + PartialEq>(value: &str, saved: &str) -> bool {
    value == saved || matches!((value.parse::<T>(), saved.parse::<T>()), (Ok(a), Ok(b)) if a == b)
}

pub(super) struct RenderingInputs {
    fields: [String; 14],
    checks: [bool; 4],
}

impl RenderingInputs {
    pub(super) fn from_config(cfg: &Config) -> Self {
        let lighting = LIGHTING_OPTIONS
            .iter()
            .find(|(preset, _)| *preset == cfg.lighting_preset)
            .unwrap()
            .1;
        let surface = SURFACE_OPTIONS
            .iter()
            .find(|(finish, _)| *finish == cfg.surface)
            .unwrap()
            .1;
        Self {
            fields: [
                if cfg.renderer == "f3d" { "F3D" } else { "Look" }.into(),
                cfg.background.clone(),
                cfg.ao_strength.to_string(),
                cfg.ao_radius.to_string(),
                cfg.edge_strength.to_string(),
                cfg.edge_width.to_string(),
                cfg.ambient.to_string(),
                cfg.light_intensity.to_string(),
                cfg.light_direction.clone(),
                cfg.light_colour.clone(),
                lighting.into(),
                cfg.default_model_colour.clone(),
                cfg.model_view.clone(),
                surface.into(),
            ],
            checks: [
                cfg.transparent,
                cfg.source_colours,
                cfg.ambient_occlusion,
                cfg.edges,
            ],
        }
    }

    pub(super) unsafe fn apply(&self, fields: [HWND; 14], checks: [HWND; 4]) {
        for (i, (field, value)) in fields.into_iter().zip(&self.fields).enumerate() {
            if get(field) == *value {
                continue;
            }
            if matches!(i, 0 | 10 | 13) {
                SendMessageW(
                    field,
                    CB_SELECTSTRING,
                    usize::MAX,
                    common::wide(value).as_ptr() as isize,
                );
            } else {
                settext(field, value);
            }
        }
        for (field, value) in checks.into_iter().zip(self.checks) {
            if check(field) != value {
                checked(field, value);
            }
        }
    }
}

pub(super) unsafe fn rendering_changed() -> bool {
    if STATE.is_null() {
        return false;
    }
    let s = &*STATE;
    s.render_fields
        .iter()
        .zip(&s.saved_rendering.fields)
        .enumerate()
        .any(|(i, (&field, saved))| {
            let value = get(field);
            if matches!(i, 2..=7) {
                !same_number::<f32>(&value, saved)
            } else {
                value != *saved
            }
        })
        || s.render_checks
            .iter()
            .zip(s.saved_rendering.checks)
            .any(|(&field, value)| check(field) != value)
}

const LEFT: i32 = 14;
const RIGHT: i32 = 334;
const COLUMN_WIDTH: i32 = 300;
const FOOTER: i32 = 328;

unsafe extern "system" fn page_dialog(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if matches!(message, WM_COMMAND | WM_DRAWITEM) {
        SendMessageW(GetParent(hwnd), message, wp, lp);
        return 1;
    }
    0
}

unsafe fn create_page(parent: HWND) -> HWND {
    #[repr(C, align(4))]
    struct Template {
        dialog: DLGTEMPLATE,
        menu: u16,
        class: u16,
        title: u16,
    }
    let template = Template {
        dialog: DLGTEMPLATE {
            style: WS_CHILD | WS_CLIPSIBLINGS | DS_CONTROL as u32,
            dwExtendedStyle: WS_EX_CONTROLPARENT,
            cdit: 0,
            x: 0,
            y: 0,
            cx: 0,
            cy: 0,
        },
        menu: 0,
        class: 0,
        title: 0,
    };
    let hwnd = CreateDialogIndirectParamW(
        GetModuleHandleW(null()),
        &template.dialog,
        parent,
        Some(page_dialog),
        0,
    );
    assert!(!hwnd.is_null(), "Could not create the Configuration page");
    const ETDT_ENABLETAB: u32 = 0x06;
    EnableThemeDialogTexture(hwnd, ETDT_ENABLETAB);
    hwnd
}

pub unsafe fn layout_pages(tabs: HWND, pages: [HWND; 4]) {
    let mut display: RECT = std::mem::zeroed();
    GetClientRect(tabs, &mut display);
    SendMessageW(tabs, TCM_ADJUSTRECT, 0, &mut display as *mut _ as LPARAM);
    // Keep the tab strip and pages as siblings so both remain keyboard-accessible.
    MapWindowPoints(tabs, GetParent(tabs), (&mut display as *mut RECT).cast(), 2);
    for page in pages {
        SetWindowPos(
            page,
            HWND_TOP,
            display.left,
            display.top,
            display.right - display.left,
            display.bottom - display.top,
            SWP_NOACTIVATE | SWP_NOREDRAW,
        );
    }
}

unsafe fn label(parent: HWND, text: &str, x: i32, y: i32, width: i32) -> HWND {
    control(parent, "STATIC", text, 0, x, y, width, 18, 0)
}

unsafe fn group(parent: HWND, title: &str, x: i32, y: i32, width: i32, height: i32) {
    control(
        parent,
        "BUTTON",
        title,
        BS_GROUPBOX as u32,
        x,
        y,
        width,
        height,
        0,
    );
}

pub unsafe fn build(hwnd: HWND, cfg: &Config) -> Controls {
    let init = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_TAB_CLASSES | ICC_WIN95_CLASSES,
    };
    InitCommonControlsEx(&init);
    let tabs = control(
        hwnd,
        "SysTabControl32",
        "",
        WS_CLIPSIBLINGS,
        12,
        12,
        layout::WIDTH - 24,
        layout::height() - 24,
        9,
    );
    for (i, name) in ["Activity", "Settings", "File types", "Thumbnails"]
        .into_iter()
        .enumerate()
    {
        let mut name = common::wide(name);
        let item = TCITEMW {
            mask: TCIF_TEXT,
            pszText: name.as_mut_ptr(),
            ..std::mem::zeroed()
        };
        SendMessageW(tabs, TCM_INSERTITEMW, i, &item as *const _ as LPARAM);
    }
    let version = control(
        hwnd,
        "STATIC",
        concat!("v", env!("CARGO_PKG_VERSION")),
        windows_sys::Win32::System::SystemServices::SS_RIGHT
            | windows_sys::Win32::System::SystemServices::SS_CENTERIMAGE,
        layout::WIDTH - 108,
        12,
        96,
        20,
        8,
    );
    SetWindowPos(
        version,
        HWND_TOP,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );

    let pages = std::array::from_fn(|_| create_page(hwnd));
    let [activity, settings, file_types, thumbnails] = pages;
    layout_pages(tabs, pages);

    let labels = control(activity, "STATIC", "", 0, LEFT, 14, 620, 112, 0);
    group(activity, "Recent activity", LEFT, 138, 620, 176);
    let recent = control(
        activity,
        "EDIT",
        "",
        WS_BORDER
            | ES_MULTILINE as u32
            | ES_READONLY as u32
            | ES_AUTOHSCROLL as u32
            | WS_HSCROLL
            | WS_VSCROLL,
        LEFT + 10,
        156,
        600,
        148,
        0,
    );
    button(activity, "Open cache folder", LEFT, FOOTER, 126, 105);
    button(activity, "Rescan folders", LEFT + 134, FOOTER, 108, 106);
    button(activity, "Retry failed", LEFT + 250, FOOTER, 96, 107);
    button(activity, "Clear cache…", LEFT + 354, FOOTER, 100, 108);

    let paths: [(HWND, HWND); 2] = std::array::from_fn(|i| {
        let (heading, values) = [
            ("Monitored folders", &cfg.roots),
            ("Excluded folders", &cfg.exclude),
        ][i];
        let x = [LEFT, RIGHT][i];
        group(settings, heading, x, 12, COLUMN_WIDTH, 149);
        let list = control(
            settings,
            "LISTBOX",
            "",
            WS_BORDER | WS_VSCROLL | WS_HSCROLL | LBS_NOTIFY as u32 | LBS_NOINTEGRALHEIGHT as u32,
            x + 10,
            30,
            COLUMN_WIDTH - 20,
            92,
            50 + i,
        );
        for value in values {
            list_add(list, value);
        }
        button(settings, "Add…", x + 10, 128, 70, 52 + i * 2);
        let remove = button(settings, "Remove", x + 88, 128, 70, 53 + i * 2);
        EnableWindow(remove, 0);
        (list, remove)
    });
    label(
        settings,
        "Exclusions affect preflight only. Explorer can still request these thumbnails.",
        LEFT,
        169,
        620,
    );
    group(settings, "Resource limits", LEFT, 195, 620, 91);
    let [workers, limit, max_file] = [
        (
            "Background workers",
            cfg.background_workers.to_string(),
            LEFT + 10,
            214,
            62,
        ),
        (
            "Cache limit (MiB)",
            cfg.max_cache_mb.to_string(),
            RIGHT + 10,
            214,
            61,
        ),
        (
            "Max model size (MiB)",
            cfg.max_file_mb.to_string(),
            LEFT + 10,
            243,
            63,
        ),
    ]
    .map(|(name, value, x, y, id)| {
        label(settings, name, x, y + 3, 134);
        control(
            settings,
            "EDIT",
            &value,
            WS_BORDER | ES_NUMBER as u32,
            x + 138,
            y,
            80,
            22,
            id,
        )
    });
    label(
        settings,
        "0 = unlimited for both size limits.",
        RIGHT + 10,
        246,
        275,
    );
    label(
        settings,
        "More workers use more RAM while preparing models.",
        LEFT + 10,
        265,
        300,
    );
    let startup = control(
        settings,
        "BUTTON",
        "Start with Windows",
        BS_AUTOCHECKBOX as u32,
        LEFT,
        296,
        180,
        22,
        64,
    );
    checked(
        startup,
        if configuration_preview() {
            cfg.start_with_windows
        } else {
            common::hooks::startup_enabled()
        },
    );
    let save_settings = button(settings, "Save settings", LEFT, FOOTER, 108, 40);
    let settings_status = label(settings, "", LEFT + 120, FOOTER + 4, 500);

    let rows_height = 25 * FILE_TYPE_COUNT as i32;
    group(
        file_types,
        "Thumbnail providers",
        LEFT,
        12,
        COLUMN_WIDTH,
        50 + rows_height,
    );
    group(
        file_types,
        "Viewer associations",
        RIGHT,
        12,
        COLUMN_WIDTH,
        50 + rows_height,
    );
    for (title, x, width) in [
        ("Current provider", LEFT + 78, 210),
        ("In Open with", RIGHT + 74, 80),
        ("Windows default", RIGHT + 158, 132),
    ] {
        label(file_types, title, x, 34, width);
    }
    let mut hooks = [null_mut(); FILE_TYPE_COUNT];
    let mut viewer_hooks = [null_mut(); FILE_TYPE_COUNT];
    let mut hook_status = [null_mut(); FILE_TYPE_COUNT];
    let mut viewer_status = [null_mut(); FILE_TYPE_COUNT];
    let mut default_apps = [null_mut(); FILE_TYPE_COUNT];
    let fresh = !configuration_preview()
        && !common::data_dir()
            .join("previous-associations.json")
            .exists();
    for (i, ext) in common::hooks::EXTENSIONS.iter().enumerate() {
        let y = 52 + i as i32 * 25;
        hooks[i] = control(
            file_types,
            "BUTTON",
            ext,
            BS_AUTOCHECKBOX as u32,
            LEFT + 10,
            y,
            64,
            22,
            THUMBNAIL_TYPE_ID + i,
        );
        checked(
            hooks[i],
            common::hooks::status(ext).ours || (fresh && i < 2),
        );
        viewer_hooks[i] = control(
            file_types,
            "BUTTON",
            ext,
            BS_AUTOCHECKBOX as u32,
            RIGHT + 10,
            y,
            64,
            22,
            VIEWER_TYPE_ID + i,
        );
        checked(viewer_hooks[i], common::viewer_hooks::registered(ext));
        hook_status[i] = control(
            file_types,
            "STATIC",
            "",
            SS_ENDELLIPSIS,
            LEFT + 78,
            y + 3,
            210,
            18,
            0,
        );
        viewer_status[i] = label(file_types, "", RIGHT + 74, y + 3, 80);
        default_apps[i] = control(
            file_types,
            "STATIC",
            "",
            SS_ENDELLIPSIS,
            RIGHT + 158,
            y + 3,
            132,
            18,
            0,
        );
    }
    let file_footer = if COMPACT.load(Ordering::Relaxed) {
        100 + rows_height
    } else {
        FOOTER
    };
    label(
        file_types,
        "Choose the default viewer in Windows.",
        RIGHT,
        72 + rows_height,
        COLUMN_WIDTH,
    );
    let file_types_status = label(file_types, "", LEFT, 72 + rows_height, COLUMN_WIDTH);
    let apply_hooks = button(
        file_types,
        "Install selected preview hooks",
        LEFT,
        file_footer,
        218,
        41,
    );
    let apply_viewer_hooks = button(
        file_types,
        "Register selected types",
        RIGHT,
        file_footer,
        174,
        43,
    );
    button(
        file_types,
        "Default apps",
        RIGHT + 182,
        file_footer,
        118,
        44,
    );

    let saved_rendering = RenderingInputs::from_config(cfg);
    let mut fields = [null_mut(); 14];
    let mut field_labels = [null_mut(); 14];
    group(thumbnails, "Appearance", LEFT, 12, 340, 130);
    group(thumbnails, "Effects", LEFT, 150, 340, 70);
    group(thumbnails, "Lighting and view", LEFT, 228, 340, 92);
    let field_x = 114;
    let label_width = field_x - 24 - 4;
    let colour_width = 78;
    let second_column_x = 222;
    let positions = [
        (0, "Renderer", 24, label_width, field_x, 30, 96),
        (10, "Lighting", 24, label_width, field_x, 56, 96),
        (13, "Surface", second_column_x, 48, 274, 56, 70),
        (1, "Background", 24, label_width, field_x, 82, colour_width),
        (
            11,
            "Default colour",
            24,
            label_width,
            field_x,
            108,
            colour_width,
        ),
        (2, "Strength", 148, 48, 198, 166, 45),
        (3, "Radius", 251, 43, 296, 166, 48),
        (4, "Darkness", 148, 48, 198, 192, 45),
        (5, "Width", 251, 43, 296, 192, 48),
        (6, "Ambient light", 24, label_width, field_x, 244, 50),
        (7, "Intensity", second_column_x, 68, 294, 244, 50),
        (8, "Light direction", 24, label_width, field_x, 268, 90),
        (9, "Light colour", second_column_x, 68, 294, 268, 50),
        (12, "Model view", 24, label_width, field_x, 292, 90),
    ];
    for (i, name, label_x, label_width, x, y, w) in positions {
        let is_combo = matches!(i, 0 | 10 | 13);
        field_labels[i] = label(thumbnails, name, label_x, y + 3, label_width);
        fields[i] = control(
            thumbnails,
            if is_combo { "COMBOBOX" } else { "EDIT" },
            "",
            if is_combo {
                CBS_DROPDOWNLIST as u32 | WS_VSCROLL
            } else {
                WS_BORDER | ES_AUTOHSCROLL as u32
            },
            x,
            y,
            w,
            if is_combo { 180 } else { 22 },
            200 + i,
        );
    }
    combo(fields[0], &["Look", "F3D"]);
    combo(fields[10], &LIGHTING_OPTIONS.map(|(_, label)| label));
    combo(fields[13], &SURFACE_OPTIONS.map(|(_, label)| label));
    let tooltip = CreateWindowExW(
        WS_EX_TOPMOST,
        TOOLTIPS_CLASSW,
        null(),
        WS_POPUP | TTS_NOPREFIX as u32,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        hwnd,
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    );
    if !tooltip.is_null() {
        for (index, text) in [
            (
                12,
                windows_sys::w!("Azimuth, elevation in degrees. Isometric: 45, 35.3."),
            ),
            (
                13,
                windows_sys::w!("Finish for CAD and mesh previews that use the default colour."),
            ),
        ] {
            let tool = TTTOOLINFOW {
                cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_IDISHWND | TTF_SUBCLASS,
                hwnd: thumbnails,
                uId: fields[index] as usize,
                lpszText: text.cast_mut(),
                ..std::mem::zeroed()
            };
            SendMessageW(tooltip, TTM_ADDTOOLW, 0, &tool as *const _ as LPARAM);
        }
    }
    let checks = std::array::from_fn(|i| {
        let (text, x, y, w) = [
            ("Transparent", second_column_x, 82, 122),
            ("Use model colours", second_column_x, 108, 122),
            ("Ambient occlusion", 24, 166, 122),
            ("Edges", 24, 192, 122),
        ][i];
        control(
            thumbnails,
            "BUTTON",
            text,
            BS_AUTOCHECKBOX as u32,
            x,
            y,
            w,
            22,
            230 + i,
        )
    });
    saved_rendering.apply(fields, checks);
    let save_rendering = button(thumbnails, "Save thumbnail settings", LEFT, FOOTER, 166, 42);
    let rendering_status = control(
        thumbnails,
        "STATIC",
        "",
        SS_ENDELLIPSIS,
        LEFT + 174,
        FOOTER + 4,
        166,
        18,
        0,
    );
    let preview_box = control(
        thumbnails,
        "STATIC",
        "",
        SS_OWNERDRAW,
        364,
        12,
        270,
        270,
        80,
    );
    let preview_status = control(
        thumbnails,
        "STATIC",
        "",
        SS_PATHELLIPSIS,
        364,
        292,
        270,
        18,
        83,
    );
    button(thumbnails, "Load preview file", 364, FOOTER, 138, 81);
    button(thumbnails, "Use default", 510, FOOTER, 124, 82);

    Controls {
        pages,
        tabs,
        labels,
        recent,
        roots: paths[0].0,
        exclude: paths[1].0,
        remove_paths: [paths[0].1, paths[1].1],
        limit,
        workers,
        max_file,
        startup,
        save_settings,
        settings_status,
        hooks,
        viewer_hooks,
        hook_status,
        viewer_status,
        default_apps,
        apply_hooks,
        apply_viewer_hooks,
        installed_hooks: [false; FILE_TYPE_COUNT],
        registered_viewer: [false; FILE_TYPE_COUNT],
        file_types_status,
        saved_settings: SettingsInputs {
            paths: [list_values(paths[0].0), list_values(paths[1].0)],
            values: [get(limit), get(workers), get(max_file)],
            startup: check(startup),
        },
        saved_hooks: hooks.map(|h| check(h)),
        saved_viewer_hooks: viewer_hooks.map(|h| check(h)),
        render_fields: fields,
        render_labels: field_labels,
        render_checks: checks,
        saved_rendering,
        save_rendering,
        rendering_status,
        preview_box,
        preview_status,
        preview: crate::preview::Preview::new(BROKER.get().unwrap().clone()),
        preview_path: None,
        preview_revision: 0,
        preview_pending: false,
        preview_pixels: None,
        active_page: None,
    }
}

unsafe fn combo(h: HWND, values: &[&str]) {
    for value in values {
        SendMessageW(h, CB_ADDSTRING, 0, common::wide(value).as_ptr() as isize);
    }
}
pub unsafe fn list_add(h: HWND, value: &str) {
    if list_values(h).iter().any(|v| v.eq_ignore_ascii_case(value)) {
        return;
    }
    SendMessageW(h, LB_ADDSTRING, 0, common::wide(value).as_ptr() as isize);
    list_extent(h);
}
pub unsafe fn list_extent(h: HWND) {
    let dc = GetDC(h);
    let old = SelectObject(dc, FONT);
    let mut longest = 0;
    for value in list_values(h) {
        let value = common::wide(value);
        let mut size: SIZE = std::mem::zeroed();
        GetTextExtentPoint32W(
            dc,
            value.as_ptr(),
            value.len().saturating_sub(1) as i32,
            &mut size,
        );
        longest = longest.max(size.cx);
    }
    SelectObject(dc, old);
    ReleaseDC(h, dc);
    SendMessageW(
        h,
        LB_SETHORIZONTALEXTENT,
        (longest + layout::scale(12, layout::dpi())) as usize,
        0,
    );
}
pub unsafe fn list_values(h: HWND) -> Vec<String> {
    (0..SendMessageW(h, LB_GETCOUNT, 0, 0).max(0) as usize)
        .map(|i| {
            let n = SendMessageW(h, LB_GETTEXTLEN, i, 0).max(0) as usize;
            let mut b = vec![0u16; n + 1];
            SendMessageW(h, LB_GETTEXT, i, b.as_mut_ptr() as isize);
            String::from_utf16_lossy(&b[..n])
        })
        .collect()
}
pub unsafe fn enable_rendering() {
    let s = &*STATE;
    let f = &s.render_fields;
    let c = &s.render_checks;
    let look = SendMessageW(f[0], CB_GETCURSEL, 0, 0) == 0;
    let directional = SendMessageW(f[10], CB_GETCURSEL, 0, 0) == 0;
    for i in 0..f.len() {
        let enabled = match i {
            0 => true,
            1 => !check(c[0]),
            2 | 3 => look && check(c[2]),
            4 | 5 => look && check(c[3]),
            8 => look && directional,
            6 | 7 | 9 | 10 | 11 | 12 | 13 => look,
            _ => false,
        };
        EnableWindow(f[i], enabled as i32);
        EnableWindow(s.render_labels[i], enabled as i32);
    }
    for &field in &c[2..] {
        EnableWindow(field, look as i32);
    }
}
#[derive(Debug)]
pub(super) struct InvalidField {
    pub field: usize,
    pub edit: bool,
    message: String,
}

impl std::fmt::Display for InvalidField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for InvalidField {}

fn invalid(field: HWND, edit: bool, message: impl Into<String>) -> anyhow::Error {
    InvalidField {
        field: field as usize,
        edit,
        message: message.into(),
    }
    .into()
}

unsafe fn number<T>(
    field: HWND,
    range: std::ops::RangeInclusive<T>,
    label: &str,
) -> anyhow::Result<T>
where
    T: std::str::FromStr + std::fmt::Display + PartialOrd,
{
    get(field)
        .trim()
        .parse::<T>()
        .ok()
        .filter(|value| range.contains(value))
        .ok_or_else(|| {
            invalid(
                field,
                true,
                format!(
                    "{label} must be between {} and {}.",
                    range.start(),
                    range.end()
                ),
            )
        })
}

unsafe fn colour(field: HWND) -> anyhow::Result<String> {
    let value = get(field);
    if value.len() == 7 && value.starts_with('#') && u32::from_str_radix(&value[1..], 16).is_ok() {
        Ok(value)
    } else {
        Err(invalid(field, true, "Enter a colour in #RRGGBB format."))
    }
}

pub(super) unsafe fn save_settings(s: &Controls) -> anyhow::Result<bool> {
    let previous = Config::load()?;
    let mut cfg = previous.clone();
    cfg.roots = list_values(s.roots);
    if cfg.roots.is_empty() {
        return Err(invalid(
            s.roots,
            false,
            "Add at least one monitored folder or drive.",
        ));
    }
    cfg.exclude = list_values(s.exclude);
    cfg.max_cache_mb = number(s.limit, 0..=1_048_576, "Cache limit")?;
    cfg.background_workers = number(s.workers, 1..=32, "Background workers")?;
    cfg.max_file_mb = number(s.max_file, 0..=1_048_576, "Maximum model size")?;
    cfg.start_with_windows = check(s.startup);
    cfg.validate()?;
    let startup_changed =
        !configuration_preview() && cfg.start_with_windows != s.saved_settings.startup;
    let launcher = std::env::current_exe()?.with_file_name("StepThumbs.exe");
    if startup_changed {
        common::hooks::startup(cfg.start_with_windows, &launcher)?;
    }
    if let Err(error) = cfg.save() {
        if startup_changed {
            let _ = common::hooks::startup(s.saved_settings.startup, &launcher);
        }
        return Err(error);
    }
    Ok(cfg.roots != previous.roots
        || cfg.exclude != previous.exclude
        || cfg.max_cache_mb != previous.max_cache_mb
        || cfg.background_workers != previous.background_workers
        || cfg.max_file_mb != previous.max_file_mb)
}

pub unsafe fn render_config() -> anyhow::Result<Config> {
    let s = &*STATE;
    let f = &s.render_fields;
    let c = &s.render_checks;
    let mut cfg = Config::load()?;
    cfg.renderer = if SendMessageW(f[0], CB_GETCURSEL, 0, 0) == 0 {
        "look"
    } else {
        "f3d"
    }
    .into();
    cfg.transparent = check(c[0]);
    cfg.source_colours = check(c[1]);
    if !cfg.transparent {
        cfg.background = colour(f[1])?;
    }
    if cfg.renderer == "look" {
        cfg.default_model_colour = colour(f[11])?;
        cfg.model_view = get(f[12]);
        cfg.view_angles()
            .map_err(|error| invalid(f[12], true, error.to_string()))?;
        cfg.lighting_preset = LIGHTING_OPTIONS
            .get(SendMessageW(f[10], CB_GETCURSEL, 0, 0) as usize)
            .map(|&(preset, _)| preset)
            .unwrap_or_default();
        cfg.surface = SURFACE_OPTIONS
            .get(SendMessageW(f[13], CB_GETCURSEL, 0, 0) as usize)
            .map(|&(finish, _)| finish)
            .unwrap_or_default();
        cfg.ambient_occlusion = check(c[2]);
        cfg.edges = check(c[3]);
        if cfg.ambient_occlusion {
            cfg.ao_strength = number(f[2], 0.0..=3.0, "AO strength")?;
            cfg.ao_radius = number(
                f[3],
                common::config::MIN_AO_RADIUS..=100.0,
                "AO radius in pixels",
            )?;
        }
        if cfg.edges {
            cfg.edge_strength = number(f[4], 0.0..=1.0, "Edge darkness")?;
            cfg.edge_width = number(f[5], 0.25..=16.0, "Edge width in pixels")?;
        }
        cfg.ambient = number(f[6], 0.0..=2.0, "Ambient light")?;
        cfg.light_intensity = number(f[7], 0.0..=10.0, "Light intensity")?;
        cfg.light_colour = colour(f[9])?;
        if cfg.lighting_preset == LightingPreset::Directional {
            cfg.light_direction = get(f[8]);
            if !cfg
                .light_vector()
                .is_ok_and(|direction| direction != [0.0; 3])
            {
                return Err(invalid(
                    f[8],
                    true,
                    "Enter three comma-separated numbers for a non-zero direction.",
                ));
            }
        }
    }
    cfg.validate()?;
    Ok(cfg)
}
pub unsafe fn pick(
    hwnd: HWND,
    folder: bool,
    title: &str,
) -> anyhow::Result<Option<std::path::PathBuf>> {
    use windows::{
        Win32::{
            Foundation::HWND as Owner,
            System::Com::*,
            UI::Shell::{
                Common::COMDLG_FILTERSPEC, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
                FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
            },
        },
        core::*,
    };
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    let _com = Com;
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
    dialog.SetOptions(
        dialog.GetOptions()?
            | FOS_FORCEFILESYSTEM
            | if folder {
                FOS_PICKFOLDERS
            } else {
                FOS_FILEMUSTEXIST
            },
    )?;
    dialog.SetTitle(PCWSTR(common::wide(title).as_ptr()))?;
    if !folder {
        let extensions = common::hooks::EXTENSIONS.map(|extension| format!("*{extension}"));
        let filter = common::wide(extensions.join(";"));
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
            pszName: w!("3D models"),
            pszSpec: PCWSTR(filter.as_ptr()),
        }])?;
    }
    if let Err(e) = dialog.Show(Some(Owner(hwnd))) {
        if e.code().0 as u32 == 0x800704c7 {
            return Ok(None);
        }
        return Err(e.into());
    }
    let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    use std::os::windows::ffi::OsStringExt;
    let text = std::ffi::OsString::from_wide(path.as_wide());
    CoTaskMemFree(Some(path.0 as _));
    Ok(Some(text.into()))
}
