//! Lecture des fonds du Workshop et pilotage du script `wallpaper-engine`.
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Debug)]
pub struct Wallpaper {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub tag: String,
    pub preview: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Monitor {
    pub name: String,
    pub focused: bool,
    x: i64,
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME non défini"))
}
fn conf_dir() -> PathBuf {
    home().join(".config/wallpaper-engine")
}
fn conf_path() -> PathBuf {
    conf_dir().join("screens.conf")
}
fn broken_path() -> PathBuf {
    conf_dir().join("broken.txt")
}
pub fn colors_path() -> PathBuf {
    home().join(".local/state/quickshell/user/generated/colors.json")
}

pub fn wallpapers() -> Vec<Wallpaper> {
    let root = home().join(".local/share/Steam/steamapps/workshop/content/431960");
    let mut list: Vec<Wallpaper> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            let json: Value =
                serde_json::from_slice(&fs::read(dir.join("project.json")).ok()?).ok()?;
            let text = |key: &str| json[key].as_str().unwrap_or_default().trim().to_string();
            let id = entry.file_name().into_string().ok()?;
            let title = text("title");
            Some(Wallpaper {
                title: if title.is_empty() { id.clone() } else { title },
                kind: text("type").to_lowercase(),
                tag: json["tags"][0].as_str().unwrap_or_default().to_string(),
                preview: dir.join(text("preview")),
                id,
            })
        })
        .collect();
    list.sort_by_key(|w| w.title.to_lowercase());
    list
}

pub fn monitors() -> Vec<Monitor> {
    let json: Value = Command::new("hyprctl")
        .args(["monitors", "-j"])
        .output()
        .ok()
        .and_then(|o| serde_json::from_slice(&o.stdout).ok())
        .unwrap_or_default();
    let mut list: Vec<Monitor> = json
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some(Monitor {
                name: m["name"].as_str()?.to_string(),
                focused: m["focused"].as_bool().unwrap_or(false),
                x: m["x"].as_i64().unwrap_or(0),
            })
        })
        .collect();
    list.sort_by_key(|m| m.x);
    list
}

fn parse(conf: &str) -> Vec<(String, String)> {
    conf.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(s, id)| (s.trim().to_string(), id.trim().to_string()))
        .collect()
}

/// Remplace ou ajoute les écrans visés, sans toucher aux autres lignes.
fn with_assignment(conf: &str, screens: &[String], id: &str) -> String {
    let mut lines: Vec<String> = conf
        .lines()
        .filter(|l| {
            l.starts_with('#')
                || !l
                    .split_once('=')
                    .is_some_and(|(s, _)| screens.iter().any(|x| x == s.trim()))
        })
        .map(String::from)
        .collect();
    lines.extend(screens.iter().map(|s| format!("{s}={id}")));
    lines.join("\n") + "\n"
}

pub fn assignments() -> Vec<(String, String)> {
    parse(&fs::read_to_string(conf_path()).unwrap_or_default())
}

pub fn broken() -> HashSet<String> {
    fs::read_to_string(broken_path())
        .unwrap_or_default()
        .lines()
        .map(String::from)
        .collect()
}

fn mark_broken(id: &str, is_broken: bool) {
    let mut set = broken();
    let changed = if is_broken {
        set.insert(id.to_string())
    } else {
        set.remove(id)
    };
    if changed {
        let mut ids: Vec<_> = set.into_iter().collect();
        ids.sort();
        let _ = fs::write(broken_path(), ids.join("\n") + "\n");
    }
}

pub fn is_running() -> bool {
    Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", "wallpaper-engine"])
        .status()
        .is_ok_and(|s| s.success())
}

fn script(action: &str) -> Result<(), String> {
    let out = Command::new(home().join(".local/bin/wallpaper-engine"))
        .arg(action)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("script wallpaper-engine introuvable : {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn set_running(on: bool) -> Result<(), String> {
    script(if on { "on" } else { "off" })
}

/// Le moteur écrit thumb.png après 60 images : c'est la preuve que le fond s'affiche.
fn wait_until_rendered(since: SystemTime) -> bool {
    let thumb = conf_dir().join("thumb.png");
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        sleep(Duration::from_millis(150));
        if !is_running() {
            return false;
        }
        if fs::metadata(&thumb)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t > since)
        {
            return true;
        }
    }
    // Aucune image (rendu en pause, par exemple), mais le moteur est toujours vivant.
    is_running()
}

/// Applique un fond et revient à la configuration précédente si le moteur plante.
pub fn apply(screens: &[String], id: &str) -> Result<(), String> {
    let was_running = is_running();
    fs::create_dir_all(conf_dir()).map_err(|e| e.to_string())?;
    let previous = fs::read_to_string(conf_path()).unwrap_or_default();
    fs::write(conf_path(), with_assignment(&previous, screens, id)).map_err(|e| e.to_string())?;
    let since = SystemTime::now();
    let result = script("on");
    if result.is_ok() && wait_until_rendered(since) {
        mark_broken(id, false);
        return Ok(());
    }
    if result.is_ok() {
        mark_broken(id, true);
    }
    fs::write(conf_path(), previous).map_err(|e| e.to_string())?;
    set_running(was_running)?;
    result?;
    Err("fond incompatible, retour au précédent".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assignment_keeps_other_screens_and_comments() {
        let conf = "# note\nDP-4=1\nDP-3=2\nHDMI-A-1=3\n";
        let new = with_assignment(conf, &["DP-3".into()], "9");
        assert_eq!(new, "# note\nDP-4=1\nHDMI-A-1=3\nDP-3=9\n");
    }

    #[test]
    fn assignment_on_all_screens_and_empty_conf() {
        let all = ["A".to_string(), "B".to_string()];
        assert_eq!(with_assignment("A=1\nB=2\n", &all, "7"), "A=7\nB=7\n");
        assert_eq!(with_assignment("", &all, "7"), "A=7\nB=7\n");
    }

    #[test]
    fn parse_ignores_comments() {
        assert_eq!(
            parse("# écran=ID\nDP-4=12\n\n"),
            vec![("DP-4".to_string(), "12".to_string())]
        );
    }
}
