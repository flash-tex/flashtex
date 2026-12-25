//! The font directories of a Linux machine's fontconfig configuration: the
//! `<dir>` elements of `/etc/fonts/fonts.conf` and the files it includes.
//!
//! Fonts are not only in `/usr/share/fonts`: Debian and Ubuntu add TeX's
//! Latin Modern and TeX Gyre from `/usr/share/texmf`, TeX Live's own
//! instructions for XeTeX add its tree, and NixOS has every font in a
//! directory of its own. Only the configuration is read here, not
//! fontconfig's library or its caches.

use std::path::{Path, PathBuf};

/// Where the configuration is, and what it is relative to.
pub struct Places {
    /// `$FONTCONFIG_FILE`, else `fonts.conf` in `$FONTCONFIG_PATH` or
    /// `/etc/fonts`.
    pub file: PathBuf,
    pub home: Option<PathBuf>,
    /// `$XDG_DATA_HOME`, else `~/.local/share`.
    pub data: Option<PathBuf>,
    /// `$XDG_CONFIG_HOME`, else `~/.config`.
    pub config: Option<PathBuf>,
}

impl Places {
    pub fn of_env() -> Places {
        let var = |k: &str| {
            let v = std::env::var_os(k).map(PathBuf::from);
            v.filter(|p| !p.as_os_str().is_empty())
        };
        let etc = var("FONTCONFIG_PATH").unwrap_or_else(|| "/etc/fonts".into());
        let home = var("HOME");
        let below = |k: &str, dir: &str| var(k).or_else(|| Some(home.as_ref()?.join(dir)));
        Places {
            file: etc.join(var("FONTCONFIG_FILE").unwrap_or_else(|| "fonts.conf".into())),
            data: below("XDG_DATA_HOME", ".local/share"),
            config: below("XDG_CONFIG_HOME", ".config"),
            home,
        }
    }
}

/// The directories, in the order the configuration names them.
pub fn dirs(places: &Places) -> Vec<PathBuf> {
    let (mut dirs, mut read) = (Vec::new(), Vec::new());
    file(places, &places.file, &mut read, &mut dirs);
    dirs
}

fn file(places: &Places, path: &Path, read: &mut Vec<PathBuf>, dirs: &mut Vec<PathBuf>) {
    // (a file that includes itself, or more files than there are)
    if read.len() >= 1000 || read.iter().any(|p| p == path) {
        return;
    }
    read.push(path.to_path_buf());
    let Ok(text) = std::fs::read(path) else {
        return;
    };
    let text = without_comments(&String::from_utf8_lossy(&text));
    let mut rest = text.as_str();
    while let Some((element, attributes, content, after)) = next(rest) {
        rest = after;
        let xdg = match element {
            "dir" => &places.data,
            _ => &places.config,
        };
        let Some(named) = place(places, path, xdg, attributes, content) else {
            continue;
        };
        if element == "dir" {
            if !dirs.contains(&named) {
                dirs.push(named);
            }
        } else if named.is_dir() {
            let entries = std::fs::read_dir(&named).into_iter().flatten().flatten();
            let mut files: Vec<PathBuf> = entries.map(|e| e.path()).collect();
            // (`[0-9]*.conf`, as fontconfig takes them)
            files.retain(|f| {
                let name = f.file_name().unwrap_or_default().to_string_lossy();
                name.starts_with(|c: char| c.is_ascii_digit()) && name.ends_with(".conf")
            });
            files.sort();
            for f in files {
                file(places, &f, read, dirs);
            }
        } else {
            file(places, &named, read, dirs);
        }
    }
}

/// What an element of the file `from` names: `~`, its `prefix`, or a path
/// from the file's own directory.
fn place(
    places: &Places,
    from: &Path,
    xdg: &Option<PathBuf>,
    attributes: &str,
    content: &str,
) -> Option<PathBuf> {
    let content = content.trim();
    if content.is_empty() {
        return None;
    }
    let content = content
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    if attributes.contains("\"xdg\"") || attributes.contains("'xdg'") {
        return Some(xdg.as_ref()?.join(content));
    }
    if let Some(below) = content.strip_prefix('~') {
        return Some(places.home.as_ref()?.join(below.trim_start_matches('/')));
    }
    Some(from.parent().unwrap_or(Path::new("/")).join(content))
}

fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, comment)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = comment.split_once("-->").map_or("", |(_, after)| after);
    }
    out + rest
}

/// The next `<dir>` or `<include>` of `text`: its name, attributes and
/// content, and what follows it.
fn next(text: &str) -> Option<(&'static str, &str, &str, &str)> {
    let mut from = 0;
    loop {
        let at = from + text[from..].find('<')? + 1;
        from = at;
        let tag = &text[at..];
        for (element, close) in [("dir", "</dir>"), ("include", "</include>")] {
            let Some(after) = tag.strip_prefix(element) else {
                continue;
            };
            if !after.starts_with(|c: char| c == '>' || c.is_ascii_whitespace()) {
                continue;
            }
            let (attributes, body) = after.split_once('>')?;
            if attributes.ends_with('/') {
                continue;
            }
            let (content, after) = body.split_once(close)?;
            return Some((element, attributes, content, after));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_directories_a_configuration_names() {
        let d = std::env::temp_dir().join(format!("flashtex-fontconfig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (name, text) in [
            (
                "etc/fonts.conf",
                "<?xml version=\"1.0\"?>\n<fontconfig>\n\t<dir>/usr/share/fonts</dir>\n\
                 \t<dir prefix=\"xdg\">fonts</dir><!-- old:\n <dir>/no</dir> -->\n\
                 <dir>~/.fonts</dir><reset-dirs/><directory>/no</directory>\n\
                 <include ignore_missing=\"yes\">conf.d</include>\n\
                 <include ignore_missing=\"yes\">missing.conf</include></fontconfig>",
            ),
            (
                "etc/conf.d/65-lmodern.conf",
                "<fontconfig><dir>/usr/share/texmf/lm</dir><dir>/a &amp; b</dir>\
                 <selectfont><rejectfont/></selectfont></fontconfig>",
            ),
            (
                "etc/conf.d/50-user.conf",
                "<include prefix=\"xdg\">fontconfig/fonts.conf</include>\
                 <include>50-user.conf</include>",
            ),
            ("etc/conf.d/README", "<dir>/no</dir>"),
            (
                "home/.config/fontconfig/fonts.conf",
                "<dir>~/mine</dir><dir>/cut",
            ),
        ] {
            let f = d.join(name);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        let home = d.join("home");
        let places = Places {
            file: d.join("etc/fonts.conf"),
            data: Some(home.join(".local/share")),
            config: Some(home.join(".config")),
            home: Some(home.clone()),
        };
        let want = [
            "/usr/share/fonts".into(),
            home.join(".local/share/fonts"),
            home.join(".fonts"),
            home.join("mine"),
            "/usr/share/texmf/lm".into(),
            "/a & b".into(),
        ];
        assert_eq!(dirs(&places), want);
        let nowhere = Places {
            file: d.join("none"),
            home: None,
            data: None,
            config: None,
        };
        assert!(dirs(&nowhere).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
