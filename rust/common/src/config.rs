use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const DEFAULT_MODEL_COLOUR: &str = "#ffffff";
pub const ISOMETRIC_VIEW: [f32; 2] = [45.0, 35.3];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LightingPreset {
    #[serde(alias = "technical")]
    Directional,
    #[default]
    Softbox,
    #[serde(alias = "f3d-match")]
    Studio,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SurfaceFinish {
    Gloss,
    Semi,
    #[default]
    Satin,
    Matte,
}

impl SurfaceFinish {
    pub fn roughness(self) -> f32 {
        match self {
            Self::Gloss => 0.10,
            Self::Semi => 0.28,
            Self::Satin => 0.48,
            Self::Matte => 0.90,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Config {
    pub roots: Vec<String>,
    pub exclude: Vec<String>,
    pub extensions: Vec<String>,
    #[serde(rename = "MaxCacheMB")]
    pub max_cache_mb: u64,
    pub background_workers: usize,
    #[serde(rename = "MaxFileMB")]
    pub max_file_mb: u64,
    pub import_timeout_seconds: u64,
    pub renderer: String,
    pub transparent: bool,
    pub background: String,
    pub source_colours: bool,
    pub default_model_colour: String,
    pub model_view: String,
    pub ambient_occlusion: bool,
    #[serde(rename = "AOStrength")]
    pub ao_strength: f32,
    #[serde(rename = "AORadius")]
    pub ao_radius: f32,
    pub edges: bool,
    pub edge_strength: f32,
    pub edge_width: f32,
    pub ambient: f32,
    pub light_intensity: f32,
    pub light_direction: String,
    pub light_colour: String,
    pub lighting_preset: LightingPreset,
    pub surface: SurfaceFinish,
    pub start_with_windows: bool,
}
impl Default for Config {
    fn default() -> Self {
        let roots=(b'C'..=b'D').map(|c|format!("{}:\\",c as char)).filter(|p| unsafe{windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(crate::wide(p).as_ptr())}==3).collect();
        let mut exclude = Vec::new();
        for env in ["WINDIR", "ProgramFiles", "ProgramFiles(x86)"] {
            if let Ok(p) = std::env::var(env) {
                exclude.push(p)
            }
        }
        exclude.push(crate::data_dir().to_string_lossy().into());
        Self {
            roots,
            exclude,
            extensions: vec![".step".into(), ".stp".into()],
            max_cache_mb: 2048,
            background_workers: 1,
            max_file_mb: 0,
            import_timeout_seconds: 30,
            renderer: "look".into(),
            transparent: true,
            background: "#ffffff".into(),
            source_colours: true,
            default_model_colour: DEFAULT_MODEL_COLOUR.into(),
            model_view: "45, 35.3".into(),
            ambient_occlusion: true,
            ao_strength: 2.0,
            ao_radius: 20.0,
            edges: true,
            edge_strength: 0.75,
            edge_width: 4.0,
            ambient: 0.18,
            light_intensity: 1.2,
            light_direction: "0.798622,-2.153458,-1.676252".into(),
            light_colour: "#ffffff".into(),
            lighting_preset: LightingPreset::default(),
            surface: SurfaceFinish::default(),
            start_with_windows: true,
        }
    }
}
pub const MIN_AO_RADIUS: f32 = 5.0;

impl Config {
    pub fn load() -> Result<Self> {
        let path = crate::data_dir().join("settings.json");
        if path.exists() {
            let bytes = fs::read(path)?;
            let mut value: Self =
                serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
            if (1.0..MIN_AO_RADIUS).contains(&value.ao_radius) {
                value.ao_radius = MIN_AO_RADIUS;
            }
            value.validate()?;
            Ok(value)
        } else {
            let value = Self::default();
            value.save()?;
            Ok(value)
        }
    }
    pub fn save(&self) -> Result<()> {
        self.validate()?;
        fs::create_dir_all(crate::data_dir())?;
        crate::cache::atomic_write(
            &crate::data_dir().join("settings.json"),
            &serde_json::to_vec_pretty(self)?,
        )
    }
    pub fn validate(&self) -> Result<()> {
        if self.roots.is_empty() {
            bail!("Add at least one monitored folder or drive.")
        }
        if !matches!(self.renderer.as_str(), "look" | "f3d") {
            bail!("Choose Look or F3D.")
        }
        if self.max_cache_mb > 1_048_576 {
            bail!("Cache limit is too large.");
        }
        if !(1..=32).contains(&self.background_workers) {
            bail!("Background workers must be between 1 and 32.");
        }
        if self.max_file_mb > 1_048_576 {
            bail!("Maximum model size is too large.");
        }
        if !(1..=300).contains(&self.import_timeout_seconds) {
            bail!("Import timeout must be between 1 and 300 seconds.");
        }
        if self
            .extensions
            .iter()
            .any(|v| !crate::hooks::EXTENSIONS.contains(&v.as_str()))
        {
            bail!("Unsupported file extension.")
        }
        for colour in [
            &self.background,
            &self.light_colour,
            &self.default_model_colour,
        ] {
            if colour.len() != 7
                || !colour.starts_with('#')
                || u32::from_str_radix(&colour[1..], 16).is_err()
            {
                bail!("Colours must use #RRGGBB format.")
            }
        }
        if self.renderer == "look" && self.lighting_preset == LightingPreset::Directional {
            let direction = self.light_vector()?;
            if direction == [0.0; 3] {
                bail!("Light direction must be non-zero.");
            }
        }
        self.view_angles()?;
        if !(0.25..=16.0).contains(&self.edge_width) {
            bail!("Edge width must be between 0.25 and 16 px.");
        }
        if !(MIN_AO_RADIUS..=100.0).contains(&self.ao_radius) {
            bail!("Ambient occlusion radius must be between 5 and 100 px.");
        }
        if !self.ao_strength.is_finite()
            || !(0.0..=3.0).contains(&self.ao_strength)
            || !(0.0..=1.0).contains(&self.edge_strength)
            || !(0.0..=2.0).contains(&self.ambient)
            || !(0.0..=10.0).contains(&self.light_intensity)
        {
            bail!("Check lighting, edge and AO values.")
        }
        Ok(())
    }
    pub fn light_vector(&self) -> Result<[f32; 3]> {
        let values = self
            .light_direction
            .split(',')
            .map(|v| v.trim().parse::<f32>())
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if values.len() != 3 || values.iter().any(|v| !v.is_finite()) {
            bail!("Light direction must contain three numbers, for example -1,-2,-3.")
        }
        Ok([values[0], values[1], values[2]])
    }
    pub fn view_angles(&self) -> Result<[f32; 2]> {
        let invalid = "Enter azimuth and elevation in degrees, for example 45, 35.3.";
        let (azimuth, elevation) = self.model_view.split_once(',').context(invalid)?;
        let azimuth: f32 = azimuth.trim().parse().context(invalid)?;
        let elevation: f32 = elevation.trim().parse().context(invalid)?;
        if !azimuth.is_finite() || !(-90.0..=90.0).contains(&elevation) {
            bail!("Azimuth must be finite and elevation must be between −90 and 90 degrees.");
        }
        // Remove whole turns and signed zero so equivalent views share a key.
        let azimuth = azimuth.rem_euclid(360.0);
        Ok([
            if azimuth == 360.0 { 0.0 } else { azimuth + 0.0 },
            elevation + 0.0,
        ])
    }
    pub fn supports(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| {
            self.extensions
                .iter()
                .any(|v| v[1..].eq_ignore_ascii_case(&e.to_string_lossy()))
        })
    }
    pub fn worker_count(&self) -> usize {
        self.background_workers
            .min(
                std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(1),
            )
            .max(1)
    }
    pub fn included(&self, path: &Path) -> bool {
        self.roots.iter().any(|p| crate::below(path, Path::new(p)))
            && !self
                .exclude
                .iter()
                .any(|p| crate::below(path, Path::new(p)))
            && !crate::below(path, &crate::data_dir())
    }
    pub fn profile(&self) -> String {
        let look = self.renderer == "look";
        let direction = (!look || self.lighting_preset == LightingPreset::Directional)
            .then_some(&self.light_direction);
        let preset = match self.lighting_preset {
            LightingPreset::Directional => "technical",
            LightingPreset::Softbox => "softbox",
            LightingPreset::Studio => "f3d-match",
        };
        let value = serde_json::json!([
            if look {
                "rust-look-step-mesh-v5"
            } else {
                "rust-look-effects-v1"
            },
            self.renderer,
            self.transparent,
            self.background,
            self.source_colours,
            self.ambient_occlusion,
            self.ao_strength,
            self.ao_radius,
            self.edges,
            self.edge_strength,
            self.edge_width,
            true, // Preserve the cache key for existing antialiased thumbnails.
            self.ambient,
            self.light_intensity,
            direction,
            self.light_colour,
            preset
        ]);
        let value = if look {
            let value = serde_json::json!([
                value,
                self.default_model_colour.to_ascii_lowercase(),
                self.surface
            ]);
            match self.view_angles() {
                Ok(angles) if angles != ISOMETRIC_VIEW => serde_json::json!([value, angles]),
                _ => value,
            }
        } else {
            value
        };
        blake3::hash(value.to_string().as_bytes())
            .to_hex()
            .to_string()
    }
    pub fn roots_available(&self) -> Vec<PathBuf> {
        self.roots
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendering_defaults_preserve_saved_edge_width_and_ambient_occlusion() {
        let defaults: Config = serde_json::from_str("{}").unwrap();
        let saved: Config =
            serde_json::from_str(r#"{"EdgeWidth":1.0,"AOStrength":1.0,"AORadius":14.0}"#).unwrap();
        assert_eq!(defaults.edge_width, 4.0);
        assert_eq!(defaults.ao_strength, 2.0);
        assert_eq!(defaults.ao_radius, 20.0);
        assert_eq!(saved.edge_width, 1.0);
        assert_eq!(saved.ao_strength, 1.0);
        assert_eq!(saved.ao_radius, 14.0);
    }

    #[test]
    fn legacy_antialias_setting_uses_the_antialiased_cache_profile() {
        let enabled: Config = serde_json::from_str(r#"{"Antialias":true}"#).unwrap();
        let disabled: Config = serde_json::from_str(r#"{"Antialias":false}"#).unwrap();
        assert_eq!(enabled.profile(), disabled.profile());
        assert!(
            serde_json::to_value(disabled)
                .unwrap()
                .get("Antialias")
                .is_none()
        );
    }

    #[test]
    fn edge_width_accepts_sixteen_pixels() {
        let mut config = Config {
            roots: vec![r"C:\".into()],
            edge_width: 16.0,
            ..Config::default()
        };
        assert!(config.validate().is_ok());
        config.edge_width = 16.1;
        assert!(config.validate().is_err());
    }

    #[test]
    fn lighting_and_surface_defaults_keep_saved_legacy_presets() {
        let defaults: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(defaults.lighting_preset, LightingPreset::Softbox);
        assert_eq!(defaults.surface, SurfaceFinish::Satin);
        for (old, preset) in [
            ("technical", LightingPreset::Directional),
            ("f3d-match", LightingPreset::Studio),
        ] {
            let config: Config = serde_json::from_value(serde_json::json!({
                "LightingPreset": old, "LightColour": "#90abff", "LightDirection": "0,0,-1",
            }))
            .unwrap();
            assert_eq!(config.lighting_preset, preset);
            assert_eq!(config.light_colour, "#90abff");
            assert_eq!(config.light_direction, "0,0,-1");
            assert_eq!(config.surface, SurfaceFinish::Satin);
        }
    }

    #[test]
    fn surface_and_active_lighting_enter_look_cache_identity() {
        let mut config = Config::default();
        let default_profile = config.profile();
        config.light_direction = "0,0,-1".into();
        assert_eq!(config.profile(), default_profile);
        config.surface = SurfaceFinish::Gloss;
        assert_ne!(config.profile(), default_profile);
        config.lighting_preset = LightingPreset::Studio;
        let studio = config.profile();
        config.light_colour = "#ffb580".into();
        assert_ne!(config.profile(), studio);
    }

    #[test]
    fn model_view_keeps_the_existing_cache_at_the_isometric_default() {
        let mut config: Config = serde_json::from_str("{}").unwrap();
        let default_profile = config.profile();
        assert_eq!(config.view_angles().unwrap(), ISOMETRIC_VIEW);

        config.model_view = "405, 35.30".into();
        assert_eq!(config.profile(), default_profile);

        config.model_view = "0, 0".into();
        assert_ne!(config.profile(), default_profile);

        config.renderer = "f3d".into();
        let f3d_profile = config.profile();
        config.model_view = "90, 0".into();
        assert_eq!(config.profile(), f3d_profile);
    }

    #[test]
    fn model_view_rejects_malformed_and_out_of_range_angles() {
        let mut config = Config::default();
        for value in ["45", "45, 0, 0", "NaN, 0", "45, 90.01", "45, -91"] {
            config.model_view = value.into();
            assert!(config.view_angles().is_err(), "{value}");
        }
    }
}
