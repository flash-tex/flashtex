//! What installs a TeX Live package on this computer: TeX Live's own
//! `tlmgr`, or the package manager of the Linux distribution whose TeX Live
//! it is.

use super::table::Package;
use super::Lack;
use flashtex_display_list::json::Json;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
enum With {
    /// By its path, unless the shell finds it; with `sudo` or not.
    Tlmgr {
        tlmgr: String,
        sudo: bool,
        root: PathBuf,
    },
    Apt {
        dpkg: PathBuf,
    },
    /// Fedora's `dnf` or openSUSE's `zypper`: both know a package by a
    /// TeX file it has.
    Rpm(&'static str),
    Pacman,
    Nix,
    /// There is no TeX Live, or none whose installer is known.
    Bundle,
    Unknown,
}

#[derive(Debug)]
pub struct Way {
    with: With,
    /// Where the TeX Live's programs are.
    pub bin: Option<PathBuf>,
}

impl Way {
    /// `hello`: the host's, whose `texmf.texlive` says which TeX Live it
    /// uses, as `/usr/bin (PATH)` or
    /// `/Library/TeX/texbin (PATH) -> /usr/local/texlive/2026/bin/x`.
    pub fn of(hello: &Json) -> Way {
        let texmf = hello.get("texmf");
        let said = texmf.and_then(|t| t.str_field("texlive"));
        let Some(said) = said else {
            let with = match texmf {
                Some(_) => With::Bundle,
                None => With::Unknown,
            };
            return Way { with, bin: None };
        };
        let (found, real) = match said.split_once(" -> ") {
            Some((f, r)) => (f, Some(r)),
            None => (said, None),
        };
        let bin = found.rsplit_once(" (").map_or(found, |(b, _)| b);
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        Way {
            with: With::of(Path::new(bin), Path::new(real.unwrap_or(bin)), &release),
            bin: Some(bin.into()),
        }
    }

    /// The command that installs what has these files, if there is one.
    pub fn install(&self, lacks: &[Lack]) -> Option<Vec<String>> {
        let mut names: Vec<String> = Vec::new();
        let mut command: Vec<String> = Vec::new();
        for l in lacks {
            let Some(p) = &l.package else { continue };
            let name = match &self.with {
                With::Tlmgr { root, .. } => {
                    if has(root, p) {
                        continue;
                    }
                    p.name.to_string()
                }
                With::Apt { dpkg } => match p.debian {
                    Some(d) if !installed(dpkg, d) => d.to_string(),
                    _ => continue,
                },
                With::Rpm(_) => format!("tex({})", l.file),
                With::Pacman => format!("texlive-{}", p.collection),
                With::Nix | With::Bundle | With::Unknown => return None,
            };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if names.is_empty() {
            return None;
        }
        let start: &[&str] = match &self.with {
            With::Tlmgr { tlmgr, sudo, .. } => {
                command.extend(sudo.then(|| "sudo".into()));
                &[tlmgr.as_str(), "install"]
            }
            With::Apt { .. } => &["sudo", "apt", "install"],
            With::Rpm(manager) => &["sudo", manager, "install"],
            With::Pacman => &["sudo", "pacman", "-S"],
            With::Nix | With::Bundle | With::Unknown => return None,
        };
        command.extend(start.iter().map(|w| w.to_string()));
        command.extend(names);
        Some(command)
    }

    /// What to do about this package where no command is known to install it.
    pub fn advice(&self, p: &Package) -> Option<String> {
        let name = p.name;
        Some(match &self.with {
            With::Tlmgr { tlmgr, sudo, .. } => format!(
                "{name} is installed, but has no such file: {}{tlmgr} update {name}",
                if *sudo { "sudo " } else { "" }
            ),
            With::Apt { .. } => match p.debian {
                Some(d) => {
                    format!("{d} is installed, but this one is too old for it, or it was removed")
                }
                None => format!("no package of this Linux has {name}"),
            },
            With::Nix => format!("add {name} to the TeX Live of your Nix configuration"),
            With::Bundle => {
                format!("the TeX bundle has no {name}: it needs TeX Live, https://tug.org/texlive")
            }
            With::Rpm(_) | With::Pacman | With::Unknown => return None,
        })
    }
}

impl With {
    /// `bin`: the TeX Live's programs, as found; `real`: that folder itself.
    fn of(bin: &Path, real: &Path, release: &str) -> With {
        let exe = |d: &Path| d.join(if cfg!(windows) { "tlmgr.bat" } else { "tlmgr" });
        let root = real.parent().and_then(Path::parent);
        let packages = root.map(|r| r.join("tlpkg/texlive.tlpdb"));
        if let Some(root) = root.filter(|_| packages.as_ref().is_some_and(|p| p.is_file())) {
            // (opened to add to it, and nothing is added)
            let mine = packages.is_some_and(|p| OpenOptions::new().append(true).open(p).is_ok());
            let at = if exe(bin).exists() { bin } else { real };
            return With::Tlmgr {
                // (`sudo` has a PATH of its own)
                tlmgr: match mine && on_path(bin) {
                    true => "tlmgr".into(),
                    false => exe(at).display().to_string(),
                },
                sudo: !mine && cfg!(unix),
                root: root.into(),
            };
        }
        let ids: Vec<&str> = (release.lines())
            .filter_map(|l| l.strip_prefix("ID=").or_else(|| l.strip_prefix("ID_LIKE=")))
            .flat_map(|v| v.trim_matches('"').split(' '))
            .collect();
        let is = |names: &[&str]| ids.iter().any(|i| names.contains(i));
        if is(&["debian", "ubuntu"]) {
            With::Apt {
                dpkg: "/var/lib/dpkg/info".into(),
            }
        } else if is(&["fedora", "rhel"]) {
            With::Rpm("dnf")
        } else if is(&["suse", "opensuse", "opensuse-tumbleweed", "opensuse-leap"]) {
            With::Rpm("zypper")
        } else if is(&["arch"]) {
            With::Pacman
        } else if is(&["nixos"]) || real.starts_with("/nix") {
            With::Nix
        } else {
            With::Unknown
        }
    }
}

fn on_path(bin: &Path) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d == bin))
}

/// Whether TeX Live's own installer has put this package there.
fn has(root: &Path, p: &Package) -> bool {
    (root.join("tlpkg/tlpobj"))
        .join(format!("{}.tlpobj", p.name))
        .exists()
}

fn installed(dpkg: &Path, package: &str) -> bool {
    dpkg.join(format!("{package}.list")).exists()
}

/// A command as a shell takes it.
pub fn shown(command: &[String]) -> String {
    let word = |w: &String| {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_./+:=@,\\".contains(c);
        match w.chars().all(plain) {
            true => w.clone(),
            false => format!("'{w}'"),
        }
    };
    command.iter().map(word).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lacks(files: &[&str]) -> Vec<Lack> {
        files.iter().map(|f| Lack::of(f)).collect()
    }

    #[test]
    fn each_linux_has_its_own() {
        let bin = Path::new("/usr/bin");
        let l = lacks(&["siunitx.sty", "mine.sty", "tikz.sty", "mhchem.sty"]);
        for (release, command) in [
            (
                "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n",
                "sudo apt install texlive-science texlive-pictures",
            ),
            (
                "ID=\"linuxmint\"\nID_LIKE=\"ubuntu debian\"\n",
                "sudo apt install texlive-science texlive-pictures",
            ),
            (
                "ID=fedora\n",
                "sudo dnf install 'tex(siunitx.sty)' 'tex(tikz.sty)' 'tex(mhchem.sty)'",
            ),
            (
                "ID=\"opensuse-leap\"\nID_LIKE=\"suse opensuse\"\n",
                "sudo zypper install 'tex(siunitx.sty)' 'tex(tikz.sty)' 'tex(mhchem.sty)'",
            ),
            (
                "ID=arch\n",
                "sudo pacman -S texlive-mathscience texlive-pictures",
            ),
        ] {
            let mut with = With::of(bin, bin, release);
            if let With::Apt { dpkg } = &mut with {
                *dpkg = "/none".into();
            }
            let way = Way { with, bin: None };
            assert_eq!(shown(&way.install(&l).unwrap()), command);
            assert_eq!(way.install(&lacks(&["mine.sty"])), None);
        }
        let nix = Way {
            with: With::of(bin, bin, "ID=nixos\n"),
            bin: None,
        };
        assert_eq!(nix.install(&l), None);
        let p = l[0].package.as_ref().unwrap();
        assert!(nix.advice(p).unwrap().contains("add siunitx to"));
    }

    #[test]
    fn a_tex_live_of_its_own_has_tlmgr() {
        let d = std::env::temp_dir().join(format!("flashtex-way-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let bin = d.join("bin/x");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(d.join("tlpkg/tlpobj")).unwrap();
        std::fs::write(d.join("tlpkg/texlive.tlpdb"), "").unwrap();
        std::fs::write(d.join("tlpkg/tlpobj/pgf.tlpobj"), "").unwrap();
        let hello = format!(
            r#"{{"texmf":{{"texlive":"{0} (PATH)"}}}}"#,
            bin.display().to_string().replace('\\', "\\\\")
        );
        let way = Way::of(&Json::parse(&hello).unwrap());
        assert_eq!(way.bin.as_ref(), Some(&bin));
        let c = way.install(&lacks(&["siunitx.sty", "tikz.sty"])).unwrap();
        assert!(c[0].contains("tlmgr"), "{c:?}");
        assert_eq!(&c[1..], ["install", "siunitx"]);
        // One that is there and has not the file is old.
        let l = lacks(&["tikz.sty"]);
        assert_eq!(way.install(&l), None);
        let said = way.advice(l[0].package.as_ref().unwrap()).unwrap();
        assert!(said.ends_with("update pgf"), "{said}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
