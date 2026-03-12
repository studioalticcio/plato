//! Readeck article fetcher for Plato.
//!
//! Speaks Plato's hook protocol (JSON on stdout, responses on stdin)
//! to sync articles from a Readeck instance as EPUBs.
//!
//! Usage (called by Plato's hook system):
//!   readeck_fetcher <library_path> <save_path> <wifi> <online>
//!
//! Configuration: Settings.toml in the program's directory:
//!   base-url = "https://readeck.example.com"
//!   api-token = "your-api-token"

use std::io;
use std::env;
use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use plato_core::chrono::Local;
use plato_core::serde::{Serialize, Deserialize};
use plato_core::serde_json::{json, Value as JsonValue};
use reqwest::blocking::Client;
use plato_core::anyhow::{Error, Context, format_err};
use plato_core::helpers::{load_toml, load_json, save_json};

const SETTINGS_PATH: &str = "Settings.toml";
const SESSION_PATH: &str = ".session.json";

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "plato_core::serde")]
#[serde(default, rename_all = "kebab-case")]
struct Settings {
    /// Readeck instance URL (e.g. "https://readeck.example.com")
    base_url: String,
    /// API token (create in Readeck → Profile → API Tokens)
    api_token: String,
    /// Remove articles from device when archived on Readeck
    remove_archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "plato_core::serde")]
#[serde(default, rename_all = "camelCase")]
struct Session {
    /// ISO 8601 timestamp of last sync
    last_sync: String,
    downloads_count: usize,
    removals_count: usize,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            last_sync: String::new(),
            downloads_count: 0,
            removals_count: 0,
        }
    }
}

/// Send a notification to Plato via stdout.
fn notify(message: &str) {
    let event = json!({
        "type": "notify",
        "message": message,
    });
    println!("{}", event);
}

/// Tell Plato to add a document to the library.
fn add_document(info: &JsonValue) {
    let event = json!({
        "type": "addDocument",
        "info": info,
    });
    println!("{}", event);
}

/// Tell Plato to remove a document.
fn remove_document(path: &str) {
    let event = json!({
        "type": "removeDocument",
        "path": path,
    });
    println!("{}", event);
}

/// Fetch bookmarks from Readeck API.
fn fetch_bookmarks(
    client: &Client,
    settings: &Settings,
    since: &str,
) -> Result<Vec<JsonValue>, Error> {
    let mut all_bookmarks = Vec::new();
    let mut offset = 0;
    let limit = 50;

    loop {
        let mut url = format!("{}/api/bookmarks?limit={}&offset={}",
            settings.base_url, limit, offset);

        if !since.is_empty() {
            url.push_str(&format!("&updated_since={}", since));
        }

        let response = client.get(&url)
            .header("Authorization", format!("Bearer {}", settings.api_token))
            .send()
            .context("can't reach Readeck")?;

        let status = response.status();
        if !status.is_success() {
            return Err(format_err!("Readeck API error: {}", status));
        }

        let body: JsonValue = response.json()
            .context("can't parse Readeck response")?;

        let bookmarks = match body.as_array() {
            Some(arr) => arr.clone(),
            None => {
                // Some versions return { "items": [...] }
                body.get("items")
                    .or_else(|| body.get("bookmarks"))
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default()
            }
        };

        let count = bookmarks.len();
        all_bookmarks.extend(bookmarks);

        if count < limit {
            break;
        }
        offset += limit;
    }

    Ok(all_bookmarks)
}

/// Download an article as EPUB from Readeck.
fn download_epub(
    client: &Client,
    settings: &Settings,
    bookmark_id: &str,
    dest: &PathBuf,
) -> Result<u64, Error> {
    let url = format!("{}/api/bookmarks/{}/article.epub",
        settings.base_url, bookmark_id);

    let mut response = client.get(&url)
        .header("Authorization", format!("Bearer {}", settings.api_token))
        .send()
        .context("can't download EPUB")?;

    if !response.status().is_success() {
        return Err(format_err!("EPUB download failed: {}", response.status()));
    }

    let mut file = File::create(dest)
        .with_context(|| format!("can't create {}", dest.display()))?;
    let bytes = response.copy_to(&mut file)
        .context("can't write EPUB")?;

    Ok(bytes)
}

fn main() -> Result<(), Error> {
    rustls::crypto::ring::default_provider()
        .install_default()
        .expect("Failed to install rustls crypto provider");

    let mut args = env::args().skip(1);
    let library_path = PathBuf::from(
        args.next().ok_or_else(|| format_err!("missing argument: library path"))?
    );
    let save_path = PathBuf::from(
        args.next().ok_or_else(|| format_err!("missing argument: save path"))?
    );
    let wifi = args.next()
        .ok_or_else(|| format_err!("missing argument: wifi status"))
        .and_then(|v| v.parse::<bool>().map_err(Into::into))?;
    let online = args.next()
        .ok_or_else(|| format_err!("missing argument: online status"))
        .and_then(|v| v.parse::<bool>().map_err(Into::into))?;

    // Look for Settings.toml in save_path first, then CWD
    let settings_in_save = save_path.join(SETTINGS_PATH);
    let settings_file = if settings_in_save.exists() {
        settings_in_save.clone()
    } else {
        PathBuf::from(SETTINGS_PATH)
    };
    let settings = load_toml::<Settings, _>(&settings_file)
        .with_context(|| format!("can't load settings from {}", settings_file.display()))?;

    if settings.base_url.is_empty() || settings.api_token.is_empty() {
        notify(&format!("Readeck: Configure base-url and api-token in {}", settings_in_save.display()));
        return Ok(());
    }

    let session_path = save_path.join(SESSION_PATH);
    let mut session = load_json::<Session, _>(&session_path).unwrap_or_default();

    // Ensure network connectivity
    if !online {
        if !wifi {
            notify("Establishing a network connection.");
            let event = json!({ "type": "setWifi", "enable": true });
            println!("{}", event);
        } else {
            notify("Waiting for the network to come up.");
        }
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
    }

    if !save_path.exists() {
        fs::create_dir_all(&save_path)?;
    }

    // Build TLS config with bundled Mozilla CA roots.
    // This avoids rustls-platform-verifier which panics on Android
    // (no JVM in standalone NDK binaries).
    let mut root_store = rustls::RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls_config = rustls::ClientConfig::builder()
        .with_root_certificates(root_store)
        .with_no_client_auth();

    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .connect_timeout(std::time::Duration::from_secs(10))
        .user_agent("Plato/1.0")
        .use_preconfigured_tls(tls_config)
        .build()?;

    let sigterm = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&sigterm))?;

    // Fetch bookmarks updated since last sync
    notify("Syncing with Readeck...");
    let bookmarks = fetch_bookmarks(&client, &settings, &session.last_sync)?;

    if bookmarks.is_empty() {
        notify("No new articles.");
    } else {
        notify(&format!("Found {} article{}.",
            bookmarks.len(),
            if bookmarks.len() != 1 { "s" } else { "" }
        ));
    }

    let last_downloads_count = session.downloads_count;
    let mut new_sync_time = session.last_sync.clone();

    for bookmark in &bookmarks {
        if sigterm.load(Ordering::Relaxed) {
            break;
        }

        let id = bookmark.get("id")
            .and_then(|v| v.as_str())
            .or_else(|| bookmark.get("id").and_then(|v| v.as_u64()).map(|_| ""))
            .unwrap_or("");

        // Handle numeric IDs
        let id_str = if id.is_empty() {
            bookmark.get("id")
                .and_then(|v| v.as_u64())
                .map(|n| n.to_string())
                .unwrap_or_default()
        } else {
            id.to_string()
        };

        if id_str.is_empty() {
            continue;
        }

        let title = bookmark.get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Untitled")
            .to_string();

        let site_name = bookmark.get("site_name")
            .or_else(|| bookmark.get("site"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let url = bookmark.get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let author = if !site_name.is_empty() {
            site_name.clone()
        } else {
            // Extract domain from URL as fallback author
            url.split("//").nth(1)
                .and_then(|s| s.split('/').next())
                .unwrap_or("")
                .to_string()
        };

        let created = bookmark.get("created")
            .or_else(|| bookmark.get("created_at"))
            .and_then(|v| v.as_str())
            .unwrap_or("");

        let updated = bookmark.get("updated")
            .or_else(|| bookmark.get("updated_at"))
            .and_then(|v| v.as_str())
            .unwrap_or("");

        // Track the most recent update time for next sync
        if !updated.is_empty() && updated > new_sync_time.as_str() {
            new_sync_time = updated.to_string();
        }

        // Check if article is archived (for removal sync)
        let is_archived = bookmark.get("is_archived")
            .or_else(|| bookmark.get("archived"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if is_archived && settings.remove_archived {
            // Check if we have this file locally and remove it
            let epub_path = save_path.join(format!("{}.epub", id_str));
            if epub_path.exists() {
                if let Ok(rel_path) = epub_path.strip_prefix(&library_path) {
                    remove_document(&rel_path.to_string_lossy());
                    session.removals_count = session.removals_count.wrapping_add(1);
                }
            }
            continue;
        }

        // Skip bookmarks without an article (PDFs, failed extractions, etc.)
        let has_article = bookmark.get("has_article")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !has_article {
            continue;
        }

        // Skip if already downloaded
        let epub_path = save_path.join(format!("{}.epub", id_str));
        if epub_path.exists() {
            continue;
        }

        // Download as EPUB
        match download_epub(&client, &settings, &id_str, &epub_path) {
            Ok(size) => {
                session.downloads_count = session.downloads_count.wrapping_add(1);

                if let Ok(rel_path) = epub_path.strip_prefix(&library_path) {
                    let file_info = json!({
                        "path": rel_path,
                        "kind": "epub",
                        "size": size,
                    });

                    let year = created.get(..4).unwrap_or("");
                    let added = if !updated.is_empty() {
                        // Convert ISO 8601 to Plato's format
                        updated.replace('T', " ").get(..19)
                            .unwrap_or(updated).to_string()
                    } else {
                        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
                    };

                    let info = json!({
                        "title": title,
                        "author": author,
                        "year": year,
                        "identifier": id_str,
                        "added": added,
                        "file": file_info,
                    });

                    add_document(&info);
                }
            }
            Err(e) => {
                eprintln!("Can't download {}: {:#}", id_str, e);
                fs::remove_file(&epub_path).ok();
            }
        }
    }

    // Update sync timestamp
    if !new_sync_time.is_empty() {
        session.last_sync = new_sync_time;
    }

    let downloads_count = session.downloads_count.saturating_sub(last_downloads_count);
    if downloads_count > 0 {
        notify(&format!("Downloaded {} article{}.",
            downloads_count,
            if downloads_count != 1 { "s" } else { "" }
        ));
    }

    // Restore WiFi state
    if !wifi {
        let event = json!({ "type": "setWifi", "enable": false });
        println!("{}", event);
    }

    save_json(&session, &session_path).context("can't save session")?;
    Ok(())
}
