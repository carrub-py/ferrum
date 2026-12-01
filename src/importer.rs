use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct DetectedBrowser {
    pub id: String,
    pub name: String,
    pub available: bool,
}

#[derive(Debug, Clone)]
pub struct ImportedBookmark {
    pub title: String,
    pub url: String,
    pub folder: Option<String>,
}

pub fn detect_browsers() -> Vec<DetectedBrowser> {
    let sources = [
        ("chrome", "Google Chrome"),
        ("edge", "Microsoft Edge"),
        ("brave", "Brave Browser"),
        ("vivaldi", "Vivaldi"),
        ("opera", "Opera"),
        ("opera_gx", "Opera GX"),
    ];
    sources
        .iter()
        .map(|&(id, name)| DetectedBrowser {
            id: id.to_string(),
            name: name.to_string(),
            available: !bookmarks_files_for(id).is_empty(),
        })
        .collect()
}

pub fn read_chromium_bookmarks(browser_id: &str) -> Result<Vec<ImportedBookmark>, String> {
    let paths = bookmarks_files_for(browser_id);
    if paths.is_empty() {
        return Err("No se encontraron archivos de marcadores para ese navegador.".to_string());
    }

    let mut out = Vec::new();
    for path in paths {
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(root) = serde_json::from_str::<Value>(&raw)
            && let Some(roots) = root.get("roots").and_then(|v| v.as_object())
        {
            for node in roots.values() {
                collect_nodes(node, None, true, &mut out);
            }
        }
    }
    Ok(out)
}

fn collect_nodes(
    node: &Value,
    current_folder: Option<&str>,
    is_root: bool,
    out: &mut Vec<ImportedBookmark>,
) {
    let kind = node.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if kind == "url"
        && let Some(url) = node.get("url").and_then(|v| v.as_str())
        && (url.starts_with("http://") || url.starts_with("https://"))
    {
        let title = node
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(url)
            .trim()
            .to_string();
        out.push(ImportedBookmark {
            title: if title.is_empty() {
                url.to_string()
            } else {
                title
            },
            url: url.to_string(),
            folder: current_folder.map(|f| f.to_string()),
        });
    }

    let next_folder = if kind == "folder" && !is_root {
        node.get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .or(current_folder)
    } else {
        current_folder
    };

    if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
        for child in children {
            collect_nodes(child, next_folder, false, out);
        }
    }
}

fn bookmarks_files_for(browser_id: &str) -> Vec<PathBuf> {
    let Some(local) = dirs::data_local_dir() else {
        return Vec::new();
    };
    let roaming = dirs::data_dir();
    let collect_user_data = |user_data: PathBuf| -> Vec<PathBuf> {
        let mut found = Vec::new();
        let def = user_data.join("Default").join("Bookmarks");
        if def.exists() {
            found.push(def);
        }
        for n in 1..=8 {
            let p = user_data.join(format!("Profile {n}")).join("Bookmarks");
            if p.exists() {
                found.push(p);
            }
        }
        found
    };
    match browser_id {
        "chrome" => collect_user_data(local.join("Google").join("Chrome").join("User Data")),
        "edge" => collect_user_data(local.join("Microsoft").join("Edge").join("User Data")),
        "brave" => collect_user_data(
            local
                .join("BraveSoftware")
                .join("Brave-Browser")
                .join("User Data"),
        ),
        "vivaldi" => collect_user_data(local.join("Vivaldi").join("User Data")),
        "opera" => roaming
            .map(|r| {
                r.join("Opera Software")
                    .join("Opera Stable")
                    .join("Bookmarks")
            })
            .filter(|p| p.exists())
            .into_iter()
            .collect(),
        "opera_gx" => roaming
            .map(|r| {
                r.join("Opera Software")
                    .join("Opera GX Stable")
                    .join("Bookmarks")
            })
            .filter(|p| p.exists())
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chromium_nested_bookmark_tree() {
        let sample = serde_json::json!({
            "roots": {
                "bookmark_bar": {
                    "type": "folder",
                    "name": "Bookmarks bar",
                    "children": [
                        { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org/" },
                        {
                            "type": "folder",
                            "name": "Dev",
                            "children": [
                                { "type": "url", "name": "Crates", "url": "https://crates.io/" }
                            ]
                        }
                    ]
                }
            }
        });
        let mut out = Vec::new();
        collect_nodes(&sample["roots"]["bookmark_bar"], None, true, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].title, "Rust");
        assert_eq!(out[0].folder, None);
        assert_eq!(out[1].url, "https://crates.io/");
        assert_eq!(out[1].folder.as_deref(), Some("Dev"));
    }
}
