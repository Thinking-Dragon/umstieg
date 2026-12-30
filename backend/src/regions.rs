use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionPreset {
    pub label: String,
    pub origin: String,
    pub destination: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionAerialConfig {
    pub url: String,
    pub attribution: String,
    #[serde(default = "default_aerial_min_zoom")]
    pub min_zoom: u8,
    #[serde(default = "default_aerial_max_zoom")]
    pub max_zoom: u8,
    #[serde(default = "default_tile_size")]
    pub tile_size: u16,
}

fn default_aerial_min_zoom() -> u8 {
    12
}

fn default_aerial_max_zoom() -> u8 {
    19
}

fn default_tile_size() -> u16 {
    256
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionTiles3dConfig {
    pub url: String,
    pub attribution: String,
    #[serde(default = "default_tiles3d_min_zoom")]
    pub min_zoom: u8,
}

fn default_tiles3d_min_zoom() -> u8 {
    15
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionConfig {
    pub id: String,
    pub name: String,
    pub country_code: String,
    pub timezone: String,
    pub currency: String,
    pub bbox: [f64; 4],
    pub center: [f64; 2],
    pub default_zoom: u8,
    #[serde(default)]
    pub presets: Vec<RegionPreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aerial_imagery: Option<RegionAerialConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiles_3d: Option<RegionTiles3dConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionRegistry {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub regions: Vec<RegionConfig>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicAppConfig {
    pub regions: Vec<RegionConfig>,
    pub default_center: [f64; 2],
    pub default_zoom: u8,
}

impl RegionConfig {
    pub fn contains(&self, lat: f64, lon: f64) -> bool {
        let [min_lat, max_lat, min_lon, max_lon] = self.bbox;
        if lat < min_lat || lat > max_lat {
            return false;
        }
        if min_lon <= max_lon {
            lon >= min_lon && lon <= max_lon
        } else {
            lon >= min_lon || lon <= max_lon
        }
    }
}

impl RegionRegistry {
    pub fn load_from_dirs(clean_dir: &Path, snapshot_dir: &Path) -> Self {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(env_path) = std::env::var("UMSTIEG_REGIONS_FILE") {
            let trimmed = env_path.trim();
            if !trimmed.is_empty() {
                candidates.push(PathBuf::from(trimmed));
            }
        }
        if !clean_dir.as_os_str().is_empty() {
            candidates.push(clean_dir.join("regions.json"));
        }
        if !snapshot_dir.as_os_str().is_empty() {
            candidates.push(snapshot_dir.join("regions.json"));
        }
        candidates.push(PathBuf::from("regions/regions.json"));
        candidates.push(PathBuf::from("../regions/regions.json"));
        candidates.push(PathBuf::from("/app/regions/regions.json"));

        for path in candidates {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(reg) = serde_json::from_str::<RegionRegistry>(&text) {
                    return reg;
                }
            }
        }
        Self::default()
    }

    pub fn region_for_coords(&self, lat: f64, lon: f64) -> Option<&RegionConfig> {
        self.regions.iter().find(|r| r.contains(lat, lon))
    }

    pub fn timezone_for_coords(&self, lat: f64, lon: f64) -> Option<&str> {
        self.region_for_coords(lat, lon).map(|r| r.timezone.as_str())
    }

    pub fn region_id_for_coords(&self, lat: f64, lon: f64) -> Option<&str> {
        self.region_for_coords(lat, lon).map(|r| r.id.as_str())
    }

    pub fn public_config(&self) -> PublicAppConfig {
        if let Some(first) = self.regions.first() {
            let (center, zoom) = if self.regions.len() == 1 {
                (first.center, first.default_zoom)
            } else {
                ([20.0, 0.0], 2)
            };
            PublicAppConfig {
                regions: self.regions.clone(),
                default_center: center,
                default_zoom: zoom,
            }
        } else {
            PublicAppConfig {
                regions: Vec::new(),
                default_center: [20.0, 0.0],
                default_zoom: 2,
            }
        }
    }
}
