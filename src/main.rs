//!   geyser-installer <platform> <port> <floodgate>

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

const RED: &str = "\x1b[0;31m";
const GREEN: &str = "\x1b[0;32m";
const YELLOW: &str = "\x1b[1;33m";
const BLUE: &str = "\x1b[0;34m";
const NC: &str = "\x1b[0m";

const UA: &str = "geyser-installer (Minecraft server setup tool)";

const GEYSER_BASE: &str =
    "https://download.geysermc.org/v2/projects/geyser/versions/latest/builds/latest/downloads";
const FLOODGATE_BASE: &str =
    "https://download.geysermc.org/v2/projects/floodgate/versions/latest/builds/latest/downloads";

fn ts() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}
fn log_info(msg: &str) {
    println!("{}[{}] [INFO]{} {}", BLUE, ts(), NC, msg);
}
fn log_success(msg: &str) {
    println!("{}[{}] [SUCCESS]{} {}", GREEN, ts(), NC, msg);
}
fn log_warning(msg: &str) {
    println!("{}[{}] [WARNING]{} {}", YELLOW, ts(), NC, msg);
}
fn log_error(msg: &str) {
    eprintln!("{}[{}] [ERROR]{} {}", RED, ts(), NC, msg);
}

enum Flood {
    Geyser {
        artifact: &'static str,
        jar: &'static str,
    },
    Modrinth {
        loader: &'static str,
        jar: &'static str,
    },
    Unsupported,
}

struct PlatformSpec {
    name: &'static str,
    geyser_artifact: &'static str,
    install_dir: &'static str,
    geyser_jar: &'static str,
    config_dir: &'static str,
    floodgate: Flood,
}

fn resolve_platform(input: &str) -> Option<PlatformSpec> {
    match input.trim().to_ascii_lowercase().as_str() {
        // Paper / Spigot family
        "paper" | "spigot" | "bukkit" | "purpur" | "folia" => Some(PlatformSpec {
            name: "paper",
            geyser_artifact: "spigot",
            install_dir: "plugins",
            geyser_jar: "Geyser-Spigot.jar",
            config_dir: "plugins/Geyser-Spigot",
            floodgate: Flood::Geyser {
                artifact: "spigot",
                jar: "floodgate-spigot.jar",
            },
        }),
        // BungeeCord family. NOTE: Geyser's artifact is "bungeecord" but Floodgate's artifact on the same API is "bungee"
        "bungeecord" | "bungee" | "waterfall" => Some(PlatformSpec {
            name: "bungeecord",
            geyser_artifact: "bungeecord",
            install_dir: "plugins",
            geyser_jar: "Geyser-BungeeCord.jar",
            config_dir: "plugins/Geyser-BungeeCord",
            floodgate: Flood::Geyser {
                artifact: "bungee",
                jar: "floodgate-bungee.jar",
            },
        }),
        "velocity" => Some(PlatformSpec {
            name: "velocity",
            geyser_artifact: "velocity",
            install_dir: "plugins",
            geyser_jar: "Geyser-Velocity.jar",
            config_dir: "plugins/Geyser-Velocity",
            floodgate: Flood::Geyser {
                artifact: "velocity",
                jar: "floodgate-velocity.jar",
            },
        }),
        // Modded loaders: jar goes in mods/, config lives under config/
        // Floodgate is not on the Geyser API for these, so pull from Modrinth
        "fabric" => Some(PlatformSpec {
            name: "fabric",
            geyser_artifact: "fabric",
            install_dir: "mods",
            geyser_jar: "Geyser-Fabric.jar",
            config_dir: "config/Geyser-Fabric",
            floodgate: Flood::Modrinth {
                loader: "fabric",
                jar: "Floodgate-Fabric.jar",
            },
        }),
        "neoforge" | "neoforged" => Some(PlatformSpec {
            name: "neoforge",
            geyser_artifact: "neoforge",
            install_dir: "mods",
            geyser_jar: "Geyser-NeoForge.jar",
            config_dir: "config/Geyser-NeoForge",
            floodgate: Flood::Modrinth {
                loader: "neoforge",
                jar: "Floodgate-NeoForge.jar",
            },
        }),
        // ViaProxy: jar in plugins/, config at plugins/Geyser/. No Floodgate build.
        "viaproxy" => Some(PlatformSpec {
            name: "viaproxy",
            geyser_artifact: "viaproxy",
            install_dir: "plugins",
            geyser_jar: "Geyser-ViaProxy.jar",
            config_dir: "plugins/Geyser",
            floodgate: Flood::Unsupported,
        }),
        _ => None,
    }
}

fn parse_floodgate(input: &str) -> Option<bool> {
    match input.trim().to_ascii_lowercase().as_str() {
        "true" | "t" | "yes" | "y" | "1" | "on" => Some(true),
        "false" | "f" | "no" | "n" | "0" | "off" => Some(false),
        _ => None,
    }
}

fn usage() -> String {
    "Usage: <platform> <port> <floodgate>\n  \
     platform : bungeecord | fabric | neoforge | paper | velocity | viaproxy\n  \
     port     : Bedrock UDP port (1-65535)\n  \
     floodgate: true | false"
        .to_string()
}

fn parse_args(tokens: &[String]) -> Result<(PlatformSpec, u16, bool), String> {
    if tokens.len() != 3 {
        return Err(format!(
            "Expected exactly 3 arguments, got {}.\n{}",
            tokens.len(),
            usage()
        ));
    }
    let spec = resolve_platform(&tokens[0])
        .ok_or_else(|| format!("Unknown platform '{}'.\n{}", tokens[0], usage()))?;
    let port: u16 = tokens[1]
        .parse()
        .map_err(|_| format!("Invalid port '{}': must be a number 1-65535.", tokens[1]))?;
    if port == 0 {
        return Err("Invalid port '0': must be 1-65535.".to_string());
    }
    let floodgate = parse_floodgate(&tokens[2])
        .ok_or_else(|| format!("Invalid floodgate value '{}': use true or false.", tokens[2]))?;
    Ok((spec, port, floodgate))
}

fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent(UA)
        .tls_config(tls)
        .build()
        .into()
}

fn main() {
    if let Err(e) = run() {
        log_error(&e);
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    log_info("Starting GeyserMC installer");
    let net = agent();

    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut first: Option<Vec<String>> = if argv.is_empty() { None } else { Some(argv) };

    if first.is_none() {
        log_info("Enter: <platform> <port> <floodgate>  (or type 'stop' to quit):");
    }

    loop {
        let tokens = match first.take() {
            Some(t) => t,
            None => match prompt_for_command()? {
                Some(t) => t,
                None => continue,
            },
        };

        if tokens.len() == 1 && tokens[0].eq_ignore_ascii_case("stop") {
            log_info("Stop command received, exiting.");
            return Ok(());
        }

        match parse_args(&tokens) {
            Ok((spec, port, floodgate)) => match install(&net, &spec, port, floodgate) {
                Ok(()) => log_success(
                    "Installation complete. Type 'stop' to quit.",
                ),
                Err(e) => {
                    log_error(&e);
                    log_info("Enter another command, or type 'stop' to quit.");
                }
            },
            Err(e) => {
                log_error(&e);
                log_info("Enter another command, or type 'stop' to quit.");
            }
        }
    }
}

fn prompt_for_command() -> Result<Option<Vec<String>>, String> {
    io::stdout().flush().ok();
    let mut line = String::new();
    let n = io::stdin()
        .read_line(&mut line)
        .map_err(|e| format!("Failed to read input: {e}"))?;
    if n == 0 {
        log_info("Input stream closed, exiting.");
        std::process::exit(0);
    }
    let tokens: Vec<String> = line.split_whitespace().map(|s| s.to_string()).collect();
    if tokens.is_empty() {
        return Ok(None);
    }
    Ok(Some(tokens))
}

fn install(net: &ureq::Agent, spec: &PlatformSpec, port: u16, floodgate: bool) -> Result<(), String> {
    log_info(&format!(
        "Platform: {} | Bedrock port: {} | Floodgate: {}",
        spec.name, port, floodgate
    ));

    let install_dir = Path::new(spec.install_dir);
    fs::create_dir_all(install_dir)
        .map_err(|e| format!("Failed to create {} folder: {e}", spec.install_dir))?;

    let geyser_url = format!("{GEYSER_BASE}/{}", spec.geyser_artifact);
    let geyser_dest = install_dir.join(spec.geyser_jar);
    log_info(&format!(
        "Downloading Geyser ({}) -> {}",
        spec.geyser_artifact,
        geyser_dest.display()
    ));
    download_jar(net, &geyser_url, &geyser_dest, &[])?;

    if floodgate {
        match &spec.floodgate {
            Flood::Geyser { artifact, jar } => {
                let url = format!("{FLOODGATE_BASE}/{artifact}");
                let dest = install_dir.join(jar);
                log_info(&format!(
                    "Downloading Floodgate ({artifact}) -> {}",
                    dest.display()
                ));
                download_jar(net, &url, &dest, &[])?;
            }
            Flood::Modrinth { loader, jar } => {
                log_info(&format!(
                    "Floodgate is not on the Geyser API for {loader}; fetching latest from Modrinth."
                ));
                let (url, remote_name) = modrinth_latest(net, loader)?;
                let dest = install_dir.join(jar);
                log_info(&format!("Downloading Floodgate ({remote_name}) -> {}", dest.display()));
                download_jar(net, &url, &dest, &[("User-Agent", UA)])?;
            }
            Flood::Unsupported => {
                log_warning(
                    "No Floodgate build exists for ViaProxy — skipping the Floodgate download.",
                );
                log_warning(
                    "auth-type will still be set to 'floodgate' as requested. You must supply \
                     the Floodgate key (key.pem) and configure it manually.",
                );
            }
        }
    }

    write_config(spec.config_dir, port, floodgate)?;

    Ok(())
}

fn download_jar(
    net: &ureq::Agent,
    url: &str,
    dest: &Path,
    headers: &[(&str, &str)],
) -> Result<(), String> {
    let mut req = net.get(url);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(c)) => {
            return Err(format!("Download failed for {url} (HTTP {c})."))
        }
        Err(e) => return Err(format!("Download failed for {url}: {e}")),
    };

    let mut part = dest.to_path_buf();
    let part_name = format!(
        "{}.part",
        dest.file_name().and_then(|s| s.to_str()).unwrap_or("download")
    );
    part.set_file_name(part_name);

    let bytes = {
        let mut out = File::create(&part).map_err(|e| format!("Failed to create {}: {e}", part.display()))?;
        let mut reader = resp.into_body().into_reader();
        let n = io::copy(&mut reader, &mut out)
            .map_err(|e| format!("Failed while writing {}: {e}", part.display()))?;
        out.flush().ok();
        n
    };

    let mut magic = [0u8; 2];
    {
        let mut f = File::open(&part).map_err(|e| format!("Failed to reopen {}: {e}", part.display()))?;
        let read = f.read(&mut magic).map_err(|e| format!("Failed to read {}: {e}", part.display()))?;
        if read < 2 || &magic != b"PK" {
            let _ = fs::remove_file(&part);
            return Err(format!(
                "Downloaded file from {url} is not a valid jar (got {bytes} bytes, bad magic)."
            ));
        }
    }

    fs::rename(&part, dest)
        .map_err(|e| format!("Failed to move {} into place: {e}", part.display()))?;
    log_success(&format!(
        "Downloaded {} ({:.2} MiB)",
        dest.display(),
        bytes as f64 / (1024.0 * 1024.0)
    ));
    Ok(())
}

#[derive(Deserialize)]
struct MrVersion {
    #[serde(default)]
    version_number: String,
    #[serde(default)]
    date_published: String,
    #[serde(default)]
    files: Vec<MrFile>,
}

#[derive(Deserialize)]
struct MrFile {
    url: String,
    filename: String,
    #[serde(default)]
    primary: bool,
}

fn modrinth_latest(net: &ureq::Agent, loader: &str) -> Result<(String, String), String> {
    // loaders=["<loader>"] url-encoded.
    let url = format!(
        "https://api.modrinth.com/v2/project/floodgate/version?loaders=%5B%22{loader}%22%5D"
    );
    let resp = net
        .get(&url)
        .header("User-Agent", UA)
        .call()
        .map_err(|e| format!("Modrinth request failed: {e}"))?;
    let body = resp
        .into_body()
        .read_to_string()
        .map_err(|e| format!("Failed to read Modrinth response: {e}"))?;
    let versions: Vec<MrVersion> =
        serde_json::from_str(&body).map_err(|e| format!("Failed to parse Modrinth response: {e}"))?;

    let best = versions
        .iter()
        .max_by(|a, b| a.date_published.cmp(&b.date_published))
        .ok_or_else(|| format!("No Floodgate versions found on Modrinth for loader '{loader}'."))?;

    let file = best
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| best.files.first())
        .ok_or_else(|| {
            format!(
                "Floodgate version {} has no downloadable files.",
                best.version_number
            )
        })?;

    Ok((file.url.clone(), file.filename.clone()))
}

fn write_config(config_dir: &str, port: u16, floodgate: bool) -> Result<(), String> {
    let auth = if floodgate { "floodgate" } else { "online" };
    let dir = Path::new(config_dir);
    fs::create_dir_all(dir)
        .map_err(|e| format!("Failed to create config folder {}: {e}", dir.display()))?;
    let path = dir.join("config.yml");

    if !path.exists() {
        let body = format!("bedrock:\n  port: {port}\njava:\n  auth-type: {auth}\n");
        fs::write(&path, body)
            .map_err(|e| format!("Failed to write config {}: {e}", path.display()))?;
        log_success(&format!(
            "Wrote minimal Geyser config {} (port {port}, auth-type {auth}).",
            path.display()
        ));
        log_info("Geyser will expand this into a fully-commented config on first start.");
    } else {
        let content = fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read existing config {}: {e}", path.display()))?;
        let content = set_yaml_scalar(&content, "bedrock", "port", &port.to_string());
        let content = set_yaml_scalar(&content, "java", "auth-type", auth);
        fs::write(&path, content)
            .map_err(|e| format!("Failed to update config {}: {e}", path.display()))?;
        log_success(&format!(
            "Updated existing Geyser config {} (port {port}, auth-type {auth}).",
            path.display()
        ));
    }
    Ok(())
}

fn set_yaml_scalar(content: &str, parent: &str, child: &str, value: &str) -> String {
    let lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
    let parent_prefix = format!("{parent}:");
    let child_key = format!("{child}:");
    let had_trailing_newline = content.ends_with('\n');

    let mut parent_idx: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with(&parent_prefix) {
            let rest = &line[parent_prefix.len()..];
            if rest.is_empty()
                || rest.starts_with(' ')
                || rest.starts_with('\t')
                || rest.starts_with('#')
            {
                parent_idx = Some(i);
                break;
            }
        }
    }

    let mut out = lines;

    match parent_idx {
        Some(pidx) => {
            let mut child_idx: Option<usize> = None;
            for i in (pidx + 1)..out.len() {
                let trimmed = out[i].trim_start();
                let indent = out[i].len() - trimmed.len();
                if trimmed.is_empty() {
                    continue;
                }
                if indent == 0 {
                    break;
                }
                if trimmed.starts_with(&child_key) {
                    child_idx = Some(i);
                    break;
                }
            }

            match child_idx {
                Some(cidx) => {
                    let line = out[cidx].clone();
                    let trimmed = line.trim_start();
                    let indent_ws = &line[..line.len() - trimmed.len()];
                    let after_colon = &trimmed[child_key.len()..];
                    let comment = match after_colon.find('#') {
                        Some(h) => format!("  {}", after_colon[h..].trim_end()),
                        None => String::new(),
                    };
                    out[cidx] = format!("{indent_ws}{child}: {value}{comment}");
                }
                None => {
                    out.insert(pidx + 1, format!("  {child}: {value}"));
                }
            }
        }
        None => {
            out.push(format!("{parent}:"));
            out.push(format!("  {child}: {value}"));
        }
    }

    let mut result = out.join("\n");
    if had_trailing_newline {
        result.push('\n');
    }
    result
}
