//! OPDS catalog browser for Plato.
//!
//! Two modes:
//!   Catalog sync (default):
//!     opds_fetcher <library_path> <save_path> <wifi> <online>
//!     Fetches OPDS feed metadata and creates browsable stub entries.
//!
//!   Single download:
//!     opds_fetcher --download <library_path> <save_path> <url> <ext> <stub_rel_path>
//!     Downloads a specific book and replaces its stub.
//!
//! Configuration: Settings.toml in the save_path directory:
//!   [[catalogs]]
//!   name = "Calibre Server"
//!   url = "http://192.168.1.100:8080/opds"
//!   username = "user"
//!   password = "pass"

use std::io;
use std::env;
use std::fs::{self, File};
use std::path::PathBuf;
use plato_core::serde::{Serialize, Deserialize};
use plato_core::serde_json::{json, Value as JsonValue};
use reqwest::blocking::Client;
use plato_core::anyhow::{Error, Context, format_err};
use plato_core::helpers::load_toml;
use quick_xml::events::Event as XmlEvent;
use quick_xml::reader::Reader as XmlReader;

const SETTINGS_PATH: &str = "Settings.toml";

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "plato_core::serde")]
#[serde(default, rename_all = "kebab-case")]
struct Settings {
    catalogs: Vec<CatalogConfig>,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "plato_core::serde")]
#[serde(default, rename_all = "kebab-case")]
struct CatalogConfig {
    name: String,
    url: String,
    username: String,
    password: String,
}

/// An entry parsed from an OPDS feed.
#[derive(Debug, Clone)]
struct OpdsEntry {
    title: String,
    author: String,
    id: String,
    summary: String,
    cover_link: Option<String>,
    nav_links: Vec<OpdsLink>,
    download_links: Vec<OpdsLink>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct OpdsLink {
    href: String,
    rel: String,
    link_type: String,
    title: String,
}

/// Parsed OPDS feed.
#[derive(Debug)]
struct OpdsFeed {
    title: String,
    entries: Vec<OpdsEntry>,
    next_link: Option<String>,
    #[allow(dead_code)]
    search_link: Option<String>,
}

fn notify(message: &str) {
    let event = json!({
        "type": "notify",
        "message": message,
    });
    println!("{}", event);
}

fn resolve_url(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    if let Some(scheme_end) = base.find("://") {
        let after_scheme = &base[scheme_end + 3..];
        if href.starts_with('/') {
            if let Some(host_end) = after_scheme.find('/') {
                return format!("{}{}", &base[..scheme_end + 3 + host_end], href);
            } else {
                return format!("{}{}", base, href);
            }
        } else {
            if let Some(last_slash) = base.rfind('/') {
                return format!("{}/{}", &base[..last_slash], href);
            }
        }
    }
    format!("{}/{}", base, href)
}

fn parse_opds_feed(xml: &str) -> Result<OpdsFeed, Error> {
    let mut reader = XmlReader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut feed = OpdsFeed {
        title: String::new(),
        entries: Vec::new(),
        next_link: None,
        search_link: None,
    };

    let mut buf = Vec::new();
    let mut in_entry = false;
    let mut in_author = false;
    let mut current_tag = String::new();
    let mut entry = new_entry();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(XmlEvent::Start(ref e)) | Ok(XmlEvent::Empty(ref e)) => {
                let local_name = String::from_utf8_lossy(e.local_name().as_ref()).to_string();

                match local_name.as_str() {
                    "entry" => {
                        in_entry = true;
                        entry = new_entry();
                    }
                    "author" => {
                        in_author = true;
                    }
                    "link" => {
                        let mut href = String::new();
                        let mut rel = String::new();
                        let mut link_type = String::new();
                        let mut title = String::new();

                        for attr in e.attributes().flatten() {
                            let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                            let val = String::from_utf8_lossy(&attr.value).to_string();
                            match key.as_str() {
                                "href" => href = val,
                                "rel" => rel = val,
                                "type" => link_type = val,
                                "title" => title = val,
                                _ => {}
                            }
                        }

                        if in_entry {
                            if rel.contains("opds-spec.org/image") {
                                // Prefer thumbnail over full image
                                if rel.contains("thumbnail") || entry.cover_link.is_none() {
                                    entry.cover_link = Some(href.clone());
                                }
                            }

                            let link = OpdsLink { href, rel: rel.clone(), link_type: link_type.clone(), title };

                            if is_acquisition_link(&rel, &link_type) {
                                entry.download_links.push(link);
                            } else if is_navigation_link(&rel, &link_type) {
                                entry.nav_links.push(link);
                            }
                        } else {
                            if rel == "next" {
                                feed.next_link = Some(href);
                            } else if rel == "search" {
                                feed.search_link = Some(href);
                            }
                        }
                    }
                    _ => {
                        current_tag = local_name;
                    }
                }
            }
            Ok(XmlEvent::Text(ref e)) => {
                let text = e.unescape().unwrap_or_default().to_string();

                if in_entry {
                    match current_tag.as_str() {
                        "title" => entry.title = text,
                        "name" if in_author => entry.author = text,
                        "id" => entry.id = text,
                        "summary" | "content" if entry.summary.is_empty() => {
                            entry.summary = text;
                        }
                        _ => {}
                    }
                } else {
                    match current_tag.as_str() {
                        "title" => feed.title = text,
                        _ => {}
                    }
                }
            }
            Ok(XmlEvent::End(ref e)) => {
                let local_name = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                match local_name.as_str() {
                    "entry" => {
                        in_entry = false;
                        feed.entries.push(entry.clone());
                        entry = new_entry();
                    }
                    "author" => {
                        in_author = false;
                    }
                    _ => {}
                }
                current_tag.clear();
            }
            Ok(XmlEvent::Eof) => break,
            Err(e) => return Err(format_err!("XML parse error: {}", e)),
            _ => {}
        }
        buf.clear();
    }

    Ok(feed)
}

fn new_entry() -> OpdsEntry {
    OpdsEntry {
        title: String::new(),
        author: String::new(),
        id: String::new(),
        summary: String::new(),
        cover_link: None,
        nav_links: Vec::new(),
        download_links: Vec::new(),
    }
}

fn is_acquisition_link(rel: &str, link_type: &str) -> bool {
    rel.contains("acquisition")
        || link_type.contains("epub")
        || link_type.contains("pdf")
        || link_type.contains("application/x-mobipocket")
        || link_type.contains("application/fb2")
}

fn is_navigation_link(rel: &str, link_type: &str) -> bool {
    rel == "subsection"
        || rel == "http://opds-spec.org/sort/popular"
        || rel == "http://opds-spec.org/sort/new"
        || rel == "http://opds-spec.org/sort/featured"
        || rel == "alternate"
        || rel == "self"
        || link_type.contains("atom+xml")
        || link_type.contains("opds")
}

fn format_extension(link_type: &str) -> &str {
    if link_type.contains("epub") {
        "epub"
    } else if link_type.contains("pdf") {
        "pdf"
    } else if link_type.contains("mobipocket") {
        "mobi"
    } else if link_type.contains("fb2") {
        "fb2"
    } else if link_type.contains("cbz") {
        "cbz"
    } else {
        "epub"
    }
}

fn build_client() -> Result<Client, Error> {
    let mut root_store = rustls::RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls_config = rustls::ClientConfig::builder()
        .with_root_certificates(root_store)
        .with_no_client_auth();

    Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .connect_timeout(std::time::Duration::from_secs(10))
        .user_agent("Plato/1.0")
        .use_preconfigured_tls(tls_config)
        .build()
        .map_err(Into::into)
}

fn fetch_feed(client: &Client, url: &str, catalog: &CatalogConfig) -> Result<OpdsFeed, Error> {
    let mut req = client.get(url);
    if !catalog.username.is_empty() {
        req = req.basic_auth(&catalog.username, Some(&catalog.password));
    }

    let response = req.send()
        .with_context(|| format!("can't fetch {}", url))?;

    if !response.status().is_success() {
        return Err(format_err!("HTTP {}: {}", response.status(), url));
    }

    let body = response.text()
        .context("can't read feed body")?;

    parse_opds_feed(&body)
}

fn download_file(
    client: &Client,
    url: &str,
    dest: &PathBuf,
    catalog: &CatalogConfig,
) -> Result<u64, Error> {
    let mut req = client.get(url);
    if !catalog.username.is_empty() {
        req = req.basic_auth(&catalog.username, Some(&catalog.password));
    }

    let mut response = req.send()
        .with_context(|| format!("can't download {}", url))?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().unwrap_or_default();
        eprintln!("Download error for {}: {}", url, &body[..body.len().min(500)]);
        return Err(format_err!("download failed: HTTP {} for {}", status, url));
    }

    let mut file = File::create(dest)?;
    let bytes = response.copy_to(&mut file)?;
    Ok(bytes)
}

fn safe_filename(title: &str) -> String {
    let safe: String = title.chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' })
        .collect();
    safe.trim().to_string()
}

/// Catalog sync mode: create browsable stub entries without downloading books.
fn sync_catalog(
    client: &Client,
    catalog: &CatalogConfig,
    library_path: &PathBuf,
    save_path: &PathBuf,
) -> Result<usize, Error> {
    let current_url = catalog.url.clone();
    let feed = fetch_feed(client, &current_url, catalog)?;

    if feed.entries.is_empty() {
        return Ok(0);
    }

    let header = if feed.title.is_empty() {
        format!("{} entries", feed.entries.len())
    } else {
        format!("{} — {} entries", feed.title, feed.entries.len())
    };
    notify(&header);

    let mut stubs_created = 0;

    for entry in &feed.entries {
        if entry.download_links.is_empty() {
            continue;
        }

        let preferred = entry.download_links.iter()
            .find(|l| l.link_type.contains("epub"))
            .or_else(|| entry.download_links.iter()
                .find(|l| l.link_type.contains("pdf")))
            .or_else(|| entry.download_links.first());

        let link = match preferred {
            Some(l) => l,
            None => continue,
        };

        let ext = format_extension(&link.link_type);
        let safe_title = safe_filename(&entry.title);

        // Skip if the real book already exists (in OPDS folder or library root)
        let real_in_opds = save_path.join(format!("{}.{}", safe_title, ext));
        let real_in_root = library_path.join(format!("{}.{}", safe_title, ext));
        if real_in_opds.exists() || real_in_root.exists() {
            continue;
        }

        // Skip if stub already exists
        let stub_path = save_path.join(format!("{}.txt", safe_title));
        if stub_path.exists() {
            continue;
        }

        let download_url = resolve_url(&current_url, &link.href);

        // Write stub content with embedded download URL (survives db reimport)
        let mut content = entry.title.clone();
        content.push('\n');
        if !entry.author.is_empty() {
            content.push_str(&format!("by {}\n", entry.author));
        }
        content.push('\n');
        if !entry.summary.is_empty() {
            let plain: String = strip_html(&entry.summary);
            content.push_str(&plain);
            content.push('\n');
        }
        content.push_str(&format!("\nAvailable as {} from OPDS catalog.\n", ext.to_uppercase()));
        content.push_str("Long-press → Download to get this book.\n");
        // Machine-readable download info (parsed by Plato for Download action)
        content.push_str(&format!("\nOPDS_DOWNLOAD:{}|{}\n", ext, download_url));

        if let Err(e) = fs::write(&stub_path, &content) {
            eprintln!("Can't write stub {}: {}", stub_path.display(), e);
            continue;
        }
        stubs_created += 1;

        // Download cover thumbnail if available
        if let Some(ref cover_href) = entry.cover_link {
            let cover_url = resolve_url(&current_url, cover_href);
            // We need the file's fingerprint to name the thumbnail.
            // Write the addDocument first, then download the cover using the stub's metadata.
            if let Ok(stub_md) = fs::metadata(&stub_path) {
                use std::os::unix::fs::MetadataExt;
                let fp = ((stub_md.len() as u64) << 32)
                    | (stub_md.mtime() as u64 & 0xFFFFFFFF);
                let thumb_dir = library_path.join(".thumbnail-previews");
                fs::create_dir_all(&thumb_dir).ok();
                let thumb_path = thumb_dir.join(format!("{}.png", fp));
                if !thumb_path.exists() {
                    // Download cover image
                    let mut req = client.get(&cover_url);
                    if !catalog.username.is_empty() {
                        req = req.basic_auth(&catalog.username, Some(&catalog.password));
                    }
                    if let Ok(mut resp) = req.send() {
                        if resp.status().is_success() {
                            if let Ok(mut file) = File::create(&thumb_path) {
                                resp.copy_to(&mut file).ok();
                            }
                        }
                    }
                }
            }
        }

        // Register in library with download URL encoded in identifier
        if let Ok(rel_path) = stub_path.strip_prefix(library_path) {
            let file_info = json!({
                "path": rel_path,
                "kind": "txt",
                "size": content.len(),
            });

            let info = json!({
                "title": entry.title,
                "author": entry.author,
                "identifier": format!("opds:{}|{}", ext, download_url),
                "file": file_info,
            });

            let event = json!({
                "type": "addDocument",
                "info": info,
            });
            println!("{}", event);
        }
    }

    // Follow pagination if available
    if let Some(next_url) = &feed.next_link {
        let next_url = resolve_url(&current_url, next_url);
        let next_catalog = CatalogConfig {
            url: next_url,
            ..catalog.clone()
        };
        match sync_catalog(client, &next_catalog, library_path, save_path) {
            Ok(n) => stubs_created += n,
            Err(e) => eprintln!("Pagination error: {:#}", e),
        }
    }

    Ok(stubs_created)
}

/// Strip HTML tags from a string.
fn strip_html(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => result.push(c),
            _ => {}
        }
    }
    result
}

/// Download mode: download a specific book to library root, remove its stub.
fn download_single(args: &[String]) -> Result<(), Error> {
    // Args: <library_path> <save_path> <url> <ext> <stub_rel_path>
    if args.len() < 5 {
        return Err(format_err!("download mode: need library_path save_path url ext stub_rel_path"));
    }

    let library_path = PathBuf::from(&args[0]);
    let save_path = PathBuf::from(&args[1]);
    let url = &args[2];
    let ext = &args[3];
    let stub_rel_path = PathBuf::from(&args[4]);

    // Load settings and find the catalog whose base URL matches the download URL
    let settings_file = save_path.join(SETTINGS_PATH);
    let settings = load_toml::<Settings, _>(&settings_file).unwrap_or_default();
    let catalog = settings.catalogs.iter()
        .find(|c| {
            if let Some(scheme_end) = c.url.find("://") {
                let after_scheme = &c.url[..scheme_end + 3];
                if let Some(host_end) = c.url[scheme_end + 3..].find('/') {
                    let base = &c.url[..scheme_end + 3 + host_end];
                    return url.starts_with(base);
                }
                return url.starts_with(after_scheme);
            }
            false
        })
        .cloned()
        .unwrap_or_default();

    let client = build_client()?;

    // Derive filename from the stub path
    let stub_stem = stub_rel_path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "book".to_string());
    let dest_filename = format!("{}.{}", stub_stem, ext);

    // Save to library root (not the OPDS subfolder) so it appears in "Books"
    let dest = library_path.join(&dest_filename);

    notify(&format!("Downloading {}...", stub_stem));

    let size = download_file(&client, url, &dest, &catalog)?;

    // Remove the stub file
    let stub_abs = library_path.join(&stub_rel_path);
    if stub_abs.exists() {
        fs::remove_file(&stub_abs).ok();
        let event = json!({
            "type": "removeDocument",
            "path": stub_rel_path.to_string_lossy(),
        });
        println!("{}", event);
    }

    // Register the real book in the main library (at root)
    let rel_path = PathBuf::from(&dest_filename);
    let file_info = json!({
        "path": rel_path,
        "kind": ext,
        "size": size,
    });

    let info = json!({
        "title": stub_stem,
        "file": file_info,
    });

    let event = json!({
        "type": "addDocument",
        "info": info,
    });
    println!("{}", event);

    notify("Download complete.");
    Ok(())
}

fn main() -> Result<(), Error> {
    rustls::crypto::ring::default_provider()
        .install_default()
        .expect("Failed to install rustls crypto provider");

    let args: Vec<String> = env::args().collect();

    // Download mode: opds_fetcher --download <library_path> <save_path> <url> <ext> <stub_rel_path>
    if args.len() > 1 && args[1] == "--download" {
        return download_single(&args[2..]);
    }

    // Normal catalog sync mode
    let mut args_iter = env::args().skip(1);
    let library_path = PathBuf::from(
        args_iter.next().ok_or_else(|| format_err!("missing argument: library path"))?
    );
    let save_path = PathBuf::from(
        args_iter.next().ok_or_else(|| format_err!("missing argument: save path"))?
    );
    let wifi = args_iter.next()
        .ok_or_else(|| format_err!("missing argument: wifi status"))
        .and_then(|v| v.parse::<bool>().map_err(Into::into))?;
    let online = args_iter.next()
        .ok_or_else(|| format_err!("missing argument: online status"))
        .and_then(|v| v.parse::<bool>().map_err(Into::into))?;

    let settings_in_save = save_path.join(SETTINGS_PATH);
    let settings_file = if settings_in_save.exists() {
        settings_in_save.clone()
    } else {
        PathBuf::from(SETTINGS_PATH)
    };
    let settings = load_toml::<Settings, _>(&settings_file)
        .with_context(|| format!("can't load settings from {}", settings_file.display()))?;

    if settings.catalogs.is_empty() {
        notify(&format!("OPDS: Add [[catalogs]] to {}", settings_in_save.display()));
        return Ok(());
    }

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

    let client = build_client()?;

    let mut total_stubs = 0;

    for catalog in &settings.catalogs {
        let label = if catalog.name.is_empty() { &catalog.url } else { &catalog.name };
        notify(&format!("Browsing: {}", label));

        match sync_catalog(&client, catalog, &library_path, &save_path) {
            Ok(count) => {
                total_stubs += count;
            }
            Err(e) => {
                notify(&format!("Error: {}", e));
            }
        }
    }

    if total_stubs > 0 {
        notify(&format!("Found {} new book{}.",
            total_stubs,
            if total_stubs != 1 { "s" } else { "" }
        ));
    } else {
        notify("Catalog is up to date.");
    }

    if !wifi {
        let event = json!({ "type": "setWifi", "enable": false });
        println!("{}", event);
    }

    Ok(())
}
