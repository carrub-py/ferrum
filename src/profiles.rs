use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::storage::unix_now;

pub const DEFAULT_PROFILE_ID: &str = "default";
const PROFILES_FILE: &str = "profiles.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserProfile {
    pub id: String,
    pub name: String,
    pub accent: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProfileRegistryFile {
    profiles: Vec<BrowserProfile>,
}

/// Root directory `<AppData>/FerrumBrowser` shared by the profile registry and filter cache.
pub fn root_app_dir() -> PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("FerrumBrowser");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Shared filter list directory so all profiles reuse the compiled EasyList/EasyPrivacy/URLhaus cache.
pub fn shared_filters_dir() -> PathBuf {
    let dir = root_app_dir().join("filters");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Sanitizes an arbitrary profile ID or name into a safe filesystem slug (`[a-z0-9_-]{1,32}`).
pub fn sanitize_profile_id(raw: &str) -> String {
    let mut slug = String::with_capacity(32);
    for ch in raw.trim().chars() {
        let low = ch.to_ascii_lowercase();
        if low.is_ascii_alphanumeric() {
            slug.push(low);
        } else if (low == ' ' || low == '-' || low == '_')
            && !slug.ends_with('_')
            && !slug.is_empty()
        {
            slug.push('_');
        }
        if slug.len() >= 28 {
            break;
        }
    }
    let trimmed = slug.trim_matches('_').to_string();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        DEFAULT_PROFILE_ID.to_string()
    } else {
        trimmed
    }
}

/// Resolves the isolated data directory for a profile.
/// `"default"` maps directly to `<AppData>/FerrumBrowser` for 100% backward compatibility.
pub fn profile_data_dir_in(root: &Path, profile_id: &str) -> PathBuf {
    let id = sanitize_profile_id(profile_id);
    if id == DEFAULT_PROFILE_ID {
        root.to_path_buf()
    } else {
        root.join("profiles").join(id)
    }
}

pub fn profile_data_dir(profile_id: &str) -> PathBuf {
    let dir = profile_data_dir_in(&root_app_dir(), profile_id);
    let _ = fs::create_dir_all(&dir);
    dir
}

pub struct ProfileStore {
    root_dir: PathBuf,
    pub profiles: Vec<BrowserProfile>,
}

impl ProfileStore {
    pub fn load() -> Self {
        Self::load_from_root(root_app_dir())
    }

    pub fn load_from_root(root_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&root_dir);
        let path = root_dir.join(PROFILES_FILE);
        let mut profiles: Vec<BrowserProfile> = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<ProfileRegistryFile>(&s).ok())
            .map(|f| f.profiles)
            .unwrap_or_default();

        if !profiles.iter().any(|p| p.id == DEFAULT_PROFILE_ID) {
            profiles.insert(
                0,
                BrowserProfile {
                    id: DEFAULT_PROFILE_ID.to_string(),
                    name: "Personal".to_string(),
                    accent: "#e5e5ea".to_string(),
                    created_at: unix_now(),
                },
            );
        }

        let store = Self { root_dir, profiles };
        if !path.exists() {
            store.save();
        }
        store
    }

    pub fn reload(&mut self) {
        let fresh = Self::load_from_root(self.root_dir.clone());
        self.profiles = fresh.profiles;
    }

    fn save(&self) {
        let path = self.root_dir.join(PROFILES_FILE);
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        let payload = ProfileRegistryFile {
            profiles: self.profiles.clone(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&payload)
            && fs::write(&tmp, &json).is_ok()
        {
            let _ = fs::rename(&tmp, &path).or_else(|_| {
                let r = fs::write(&path, &json);
                let _ = fs::remove_file(&tmp);
                r
            });
        }
    }

    pub fn get(&self, id: &str) -> Option<&BrowserProfile> {
        let norm = sanitize_profile_id(id);
        self.profiles.iter().find(|p| p.id == norm)
    }

    pub fn ensure_registered(&mut self, id: &str) -> BrowserProfile {
        let norm = sanitize_profile_id(id);
        if let Some(existing) = self.profiles.iter().find(|p| p.id == norm) {
            return existing.clone();
        }
        let mut chars = norm.chars();
        let display = match chars.next() {
            Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
            None => "Perfil".to_string(),
        };
        let profile = BrowserProfile {
            id: norm,
            name: display,
            accent: "#64d2ff".to_string(),
            created_at: unix_now(),
        };
        self.profiles.push(profile.clone());
        self.save();
        profile
    }

    pub fn create(&mut self, name: &str, accent: &str) -> Result<BrowserProfile, String> {
        self.reload();
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err("Introduce un nombre para el perfil.".into());
        }
        let base_slug = sanitize_profile_id(clean_name);
        let mut id = if base_slug == DEFAULT_PROFILE_ID {
            "perfil_2".to_string()
        } else {
            base_slug
        };
        let mut suffix = 2u32;
        while self.profiles.iter().any(|p| p.id == id) {
            id = format!("{}_{suffix}", sanitize_profile_id(clean_name));
            suffix += 1;
        }
        let color = if accent.starts_with('#') && (accent.len() == 7 || accent.len() == 4) {
            accent.to_string()
        } else {
            "#64d2ff".to_string()
        };
        let profile = BrowserProfile {
            id: id.clone(),
            name: clean_name.chars().take(28).collect(),
            accent: color,
            created_at: unix_now(),
        };
        let dir = profile_data_dir_in(&self.root_dir, &id);
        let _ = fs::create_dir_all(&dir);
        self.profiles.push(profile.clone());
        self.save();
        Ok(profile)
    }

    pub fn delete(&mut self, id: &str, active_profile_id: &str) -> Result<String, String> {
        self.reload();
        let norm = sanitize_profile_id(id);
        if norm == DEFAULT_PROFILE_ID {
            return Err("No puedes eliminar el perfil Personal principal.".into());
        }
        if norm == sanitize_profile_id(active_profile_id) {
            return Err("Cierra este perfil y elimínalo desde otro perfil.".into());
        }
        let target_dir = profile_data_dir_in(&self.root_dir, &norm);
        if crate::single_instance::is_profile_locked(&target_dir) {
            return Err(
                "Ese perfil está abierto en otra ventana. Ciérralo antes de eliminarlo.".into(),
            );
        }
        let Some(pos) = self.profiles.iter().position(|p| p.id == norm) else {
            return Err("Perfil no encontrado.".into());
        };
        let removed = self.profiles.remove(pos);
        self.save();
        if target_dir != self.root_dir && target_dir.exists() {
            let _ = fs::remove_dir_all(&target_dir);
        }
        Ok(removed.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manages_isolated_profile_directories_safely() {
        let root = std::env::temp_dir().join(format!("ferrum_prof_test_{}", unix_now()));
        let _ = fs::remove_dir_all(&root);

        assert_eq!(sanitize_profile_id("../Trabajo!!"), "trabajo");
        assert_eq!(sanitize_profile_id("   "), DEFAULT_PROFILE_ID);

        let mut store = ProfileStore::load_from_root(root.clone());
        assert_eq!(store.profiles.len(), 1);
        assert_eq!(store.profiles[0].id, DEFAULT_PROFILE_ID);
        assert_eq!(profile_data_dir_in(&root, DEFAULT_PROFILE_ID), root);

        let work = store.create("Trabajo", "#64d2ff").unwrap();
        assert_eq!(work.id, "trabajo");
        assert_eq!(
            profile_data_dir_in(&root, &work.id),
            root.join("profiles").join("trabajo")
        );
        assert!(root.join("profiles").join("trabajo").exists());

        let gaming = store.create("Gaming", "#bf5af2").unwrap();
        assert_eq!(gaming.id, "gaming");
        assert_eq!(store.get(&gaming.id).unwrap().name, "Gaming");

        // Cannot delete default or active profile
        assert!(
            store
                .delete(DEFAULT_PROFILE_ID, DEFAULT_PROFILE_ID)
                .is_err()
        );
        assert!(store.delete(&work.id, &work.id).is_err());

        // Can delete inactive secondary profile and clean its directory
        assert!(store.delete(&work.id, DEFAULT_PROFILE_ID).is_ok());
        assert!(!root.join("profiles").join("trabajo").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
